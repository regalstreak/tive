//! Runs plugins and owns what they show.
//!
//! A program starts when someone looks at a view of it or calls it, and is started again
//! when its files change. Its views stay: they are told anew what they showed, and what the
//! program asked to be kept. All of it is behind one lock, which is never held while waiting.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use notify::Watcher as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::patch;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use super::{kit, manifest, own, parts};
use crate::config::{private_folder, write_private};
use crate::hub::{Hub, Msg};
use crate::log;
use manifest::Manifest;

/// The number under which plugins talk to the hub, as if they were an app.
const SELF: u64 = u64::MAX - 7;
/// Between two pictures of a view, as nobody sees more.
const FRAME: Duration = Duration::from_millis(33);
/// Of one line that a program says.
const LONGEST: u64 = 16 << 20;
const CALL: Duration = Duration::from_secs(300);
const ROWS: Duration = Duration::from_secs(30);
/// Without anyone who looks, a program ends after this.
const IDLE: Duration = Duration::from_secs(90);
const SETTLES: Duration = Duration::from_millis(250);
const MOST_LOG: usize = 400;
const MOST_VIEWS: usize = 60;
const PROTOCOL: u64 = 1;

type Answer = Result<Value, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Place {
    /// Part of Tive.
    Own,
    /// Of the user, for every project.
    User,
    Project(PathBuf),
}

struct Program {
    say: UnboundedSender<String>,
    /// Tells its words from those of one before it.
    run: u64,
    end: Option<oneshot::Sender<()>>,
    since: Instant,
}

struct Plugin {
    place: Place,
    folder: Option<PathBuf>,
    /// Or why it cannot be read.
    manifest: Result<Manifest, String>,
    print: u64,
    program: Option<Program>,
    /// Why it ended when nobody wanted that.
    problem: Option<String>,
    log: VecDeque<String>,
    complained: BTreeSet<String>,
    used: Instant,
    /// Calls that are not answered yet.
    calls: usize,
}

struct Looker {
    wide: bool,
}

/// What can be seen of a plugin, in one project.
struct View {
    plugin: String,
    name: String,
    params: Value,
    folder: String,
    /// The chat it was opened from.
    by: Option<String>,
    /// Its agent did that.
    is_told: bool,
    title: String,
    icon: String,
    state: String,
    note: String,
    kept: Value,
    tree: Value,
    seq: u64,
    /// What it shows next, once a moment has passed.
    next: Option<Value>,
    is_resting: bool,
    /// The run of the program that knows of it.
    opened: Option<u64>,
    lookers: HashMap<u64, Looker>,
    used: Instant,
}

/// A view as it is remembered over a restart.
#[derive(Serialize, Deserialize)]
struct Kept {
    id: String,
    plugin: String,
    name: String,
    params: Value,
    folder: String,
    by: Option<String>,
    title: String,
    icon: String,
    #[serde(default)]
    kept: Value,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Plugins the user let run, by id, and where they were then: another in its place asks again.
    allowed: BTreeMap<String, PathBuf>,
    off: BTreeSet<String>,
    /// By ending. `tive` is what the apps show by themselves.
    openers: BTreeMap<String, String>,
}

struct Waits {
    plugin: String,
    run: u64,
    answer: oneshot::Sender<Answer>,
}

#[derive(Default)]
struct State {
    plugins: BTreeMap<String, Plugin>,
    views: BTreeMap<String, View>,
    /// Closed a moment ago, the last one at the end.
    closed: Vec<(Instant, String, View)>,
    settings: Settings,
    projects: BTreeSet<PathBuf>,
    waiting: HashMap<u64, Waits>,
    /// Questions of plugins to the hub.
    asked: HashMap<String, oneshot::Sender<Value>>,
    last: u64,
    is_saving: bool,
    watcher: Option<notify::RecommendedWatcher>,
    watched: HashSet<PathBuf>,
}

pub struct Shared {
    /// `~/.tivecode`
    home: PathBuf,
    hub: Hub,
    state: Mutex<State>,
}

/// Cheap to clone; all of them are the same.
#[derive(Clone)]
pub struct Plugins(Arc<Shared>);

/// Something an app or `tive` wants of plugins.
pub struct Ask {
    pub conn: u64,
    pub folder: Option<String>,
    /// Whether anything of that project may run.
    pub is_trusted: bool,
    pub by: Option<String>,
    pub command: Value,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn wanted<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str().filter(|text| !text.is_empty())
}

impl View {
    /// Whether someone looks at it, and whether all who do have room for two things side by side.
    fn seen(&self) -> (bool, bool) {
        (!self.lookers.is_empty(), self.lookers.values().all(|looker| looker.wide))
    }

    fn wire(&self, id: &str, plugin: Option<&Plugin>) -> Value {
        let problem = plugin.and_then(|plugin| plugin.problem.as_ref());
        json!({"id": id, "plugin": self.plugin, "name": self.name, "title": self.title, "icon": self.icon,
            "state": if problem.is_some() { "failed" } else { &self.state }, "note": self.note,
            "folder": self.folder, "by": self.by, "agent": self.is_told, "problem": problem})
    }
}

impl Plugin {
    fn note(&mut self, line: String) {
        if self.log.len() == MOST_LOG {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn stop(&mut self) {
        if let Some(program) = &mut self.program {
            program.end.take().map(|end| end.send(()).ok());
        }
        self.program = None;
    }
}

impl State {
    fn is_allowed(&self, id: &str, plugin: &Plugin) -> bool {
        plugin.place == Place::Own || self.settings.allowed.get(id) == plugin.folder.as_ref()
    }

    fn standing(&self, id: &str, plugin: &Plugin) -> &'static str {
        match &plugin.manifest {
            _ if self.settings.off.contains(id) => "off",
            Err(_) => "broken",
            Ok(_) if !self.is_allowed(id, plugin) => "new",
            Ok(_) => "on",
        }
    }

    fn wire(&self) -> Value {
        let plugins = self.plugins.iter().map(|(id, plugin)| {
            let mut wire =
                plugin.manifest.as_ref().map(Manifest::wire).unwrap_or_else(|_| json!({"name": id, "icon": "puzzle"}));
            wire["id"] = id.as_str().into();
            wire["state"] = self.standing(id, plugin).into();
            wire["problem"] = json!(plugin.manifest.as_ref().err().or(plugin.problem.as_ref()));
            wire["folder"] = json!(plugin.folder);
            wire["place"] = match &plugin.place {
                Place::Own => "tive".into(),
                Place::User => "user".into(),
                Place::Project(_) => "project".into(),
            };
            if let Place::Project(project) = &plugin.place {
                wire["project"] = json!(project);
            }
            wire
        });
        json!({"type": "plugins", "plugins": plugins.collect::<Vec<_>>(), "openers": self.openers()})
    }

    /// Who shows which files, where it is not the app itself.
    fn openers(&self) -> BTreeMap<String, String> {
        let mut openers = BTreeMap::new();
        // The user's own come before ours, and what they chose before all.
        let mut all: Vec<_> = self.plugins.iter().filter(|(id, plugin)| self.standing(id, plugin) == "on").collect();
        all.sort_by_key(|(_, plugin)| plugin.place != Place::Own);
        for (id, plugin) in all {
            for kind in plugin.manifest.iter().flat_map(|manifest| &manifest.opens) {
                openers.insert(kind.clone(), id.clone());
            }
        }
        for (kind, chosen) in &self.settings.openers {
            if chosen == "tive" {
                openers.remove(kind);
            } else if self.plugins.get(chosen).is_some_and(|plugin| self.standing(chosen, plugin) == "on") {
                openers.insert(kind.clone(), chosen.clone());
            }
        }
        openers
    }

    fn views_wire(&self) -> Value {
        let views = self.views.iter().map(|(id, view)| view.wire(id, self.plugins.get(&view.plugin)));
        json!({"type": "views", "views": views.collect::<Vec<_>>()})
    }

    /// Tells the program who looks at a view, if that is not what it was.
    fn say_seen(&mut self, id: &str, before: (bool, bool)) {
        let Some(view) = self.views.get(id).filter(|view| view.seen() != before) else { return };
        let ((visible, wide), plugin, opened) = (view.seen(), view.plugin.clone(), view.opened);
        let program = self.plugins.get(&plugin).and_then(|plugin| plugin.program.as_ref());
        if program.is_some_and(|program| Some(program.run) == opened) {
            let about = json!({"view": id, "visible": visible, "wide": wide});
            self.say(&plugin, &json!({"jsonrpc": "2.0", "method": "visible", "params": about}));
        }
    }

    /// The views of a plugin that someone looks at.
    fn seen(&self, plugin: &str) -> Vec<String> {
        let views = self.views.iter().filter(|(_, view)| view.plugin == plugin && !view.lookers.is_empty());
        views.map(|(id, _)| id.clone()).collect()
    }

    /// By its id, or by its name where only one is called that.
    fn find(&self, wanted: &str, folder: Option<&str>) -> Result<String, String> {
        if self.plugins.contains_key(wanted) {
            return Ok(wanted.to_owned());
        }
        let fits = |id: &str, plugin: &Plugin| {
            let is_here = match &plugin.place {
                Place::Project(project) => folder.is_some_and(|folder| Path::new(folder) == project),
                _ => true,
            };
            let name = plugin.manifest.as_ref().map_or("", |manifest| &manifest.name);
            is_here && (id.split('@').next() == Some(wanted) || name.eq_ignore_ascii_case(wanted))
        };
        let mut found = self.plugins.iter().filter(|(id, plugin)| fits(id, plugin)).map(|(id, _)| id);
        let first = found.next().ok_or_else(|| format!("there is no plugin “{wanted}”; see: tive plugin list"))?;
        Ok(first.clone())
    }

    fn say(&mut self, plugin: &str, frame: &Value) -> bool {
        let program = self.plugins.get(plugin).and_then(|plugin| plugin.program.as_ref());
        program.is_some_and(|program| program.say.send(frame.to_string()).is_ok())
    }
}

/// Lines of a program, each no longer than is sane.
async fn lines(from: impl AsyncRead + Unpin, mut heard: impl FnMut(String)) {
    let mut from = BufReader::new(from);
    loop {
        let mut line = Vec::new();
        match (&mut from).take(LONGEST).read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) if line.last() != Some(&b'\n') && line.len() as u64 >= LONGEST => {
                heard("(a line that is too long)".into());
                // The rest of it is of no use.
                let mut rest = Vec::new();
                while (&mut from).take(1 << 16).read_until(b'\n', &mut rest).await.is_ok_and(|read| read > 0) {
                    if rest.last() == Some(&b'\n') {
                        break;
                    }
                    rest.clear();
                }
            }
            Ok(_) => heard(String::from_utf8_lossy(&line).trim_end().to_owned()),
        }
    }
}

impl Plugins {
    pub fn load(home: &Path, hub: Hub) -> Self {
        let read = |name: &str| std::fs::read(home.join(name)).ok();
        let settings = read("plugins.json").and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let kept: Vec<Kept> = read("views.json").and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let views = kept.into_iter().map(|kept| {
            let view = View {
                plugin: kept.plugin,
                name: kept.name,
                params: kept.params,
                folder: kept.folder,
                by: kept.by,
                is_told: false,
                title: kept.title,
                icon: kept.icon,
                state: "open".into(),
                note: String::new(),
                kept: kept.kept,
                tree: Value::Null,
                seq: 0,
                next: None,
                is_resting: false,
                opened: None,
                lookers: HashMap::new(),
                used: Instant::now(),
            };
            (kept.id, view)
        });
        let state = State { views: views.collect(), settings, ..State::default() };
        let plugins = Self(Arc::new(Shared { home: home.to_owned(), hub: hub.clone(), state: Mutex::new(state) }));
        if let Err(error) = kit::write(&plugins.kit()) {
            log!("could not write the kits for plugins: {error}");
        }
        private_folder(&plugins.folder()).ok();
        plugins.watch();
        plugins.scan();
        // As if it were an app: what plugins ask of Tive goes the way of all else.
        let (sender, mut frames) = unbounded_channel::<crate::connection::Frame>();
        hub.send(Msg::Connected { id: SELF, sender, local: true });
        let hearing = plugins.clone();
        tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                if frame.contains("\"plugin-")
                    && let Ok(frame) = serde_json::from_str::<Value>(&frame)
                {
                    let id = wanted(&frame, "id").or(wanted(&frame, "localId")).unwrap_or_default().to_owned();
                    if let Some(answer) = hearing.lock().asked.remove(&id) {
                        answer.send(frame).ok();
                    }
                }
            }
        });
        let sweeping = plugins.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                sweeping.sweep();
            }
        });
        plugins
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Those of the user.
    pub fn folder(&self) -> PathBuf {
        self.0.home.join("plugins")
    }

    fn kit(&self) -> PathBuf {
        self.0.home.join("kit")
    }

    fn data(&self, id: &str) -> PathBuf {
        self.0.home.join("plugin-data").join(id.replace(['/', '\\', ':'], "_"))
    }

    fn tell(&self, conn: u64, frame: Value) {
        self.0.hub.send(Msg::Reply { conn, frame });
    }

    fn tell_all(&self, frame: Value) {
        self.0.hub.send(Msg::Tell(frame));
    }

    pub fn wire(&self) -> Value {
        self.lock().wire()
    }

    pub fn views(&self) -> Value {
        self.lock().views_wire()
    }

    pub fn has(&self, view: &str) -> bool {
        self.lock().views.contains_key(view)
    }

    pub fn disconnected(&self, conn: u64) {
        let ids: Vec<_> = {
            let state = self.lock();
            state.views.iter().filter(|(_, view)| view.lookers.contains_key(&conn)).map(|(id, _)| id.clone()).collect()
        };
        ids.iter().for_each(|id| self.leave(id, conn));
    }

    // --- which there are ---

    fn watch(&self) {
        let (send, mut changed) = unbounded_channel();
        let heard = move |event: notify::Result<notify::Event>| {
            if event.is_ok_and(|event| !event.kind.is_access()) {
                send.send(()).ok();
            }
        };
        let Ok(mut watcher) = notify::recommended_watcher(heard) else { return };
        watcher.watch(&self.folder(), notify::RecursiveMode::Recursive).ok();
        self.lock().watcher = Some(watcher);
        let plugins = self.clone();
        tokio::spawn(async move {
            while changed.recv().await.is_some() {
                // An editor or an agent writes several files at once.
                while tokio::time::timeout(SETTLES, changed.recv()).await.is_ok_and(|more| more.is_some()) {}
                plugins.scan();
            }
        });
    }

    /// Looks for the plugins of a project as well from now on.
    fn know_project(&self, folder: &str) {
        let folder = Path::new(folder);
        let plugins = folder.join(".tive/plugins");
        if !plugins.is_dir() || !self.lock().projects.insert(folder.to_owned()) {
            return;
        }
        let mut state = self.lock();
        if state.watched.insert(plugins.clone())
            && let Some(watcher) = &mut state.watcher
        {
            watcher.watch(&plugins, notify::RecursiveMode::Recursive).ok();
        }
        drop(state);
        self.scan();
    }

    /// Reads what is there, and starts again what has changed.
    fn scan(&self) {
        let projects: Vec<_> = self.lock().projects.iter().cloned().collect();
        let mut found: Vec<(String, Place, Option<PathBuf>, Result<Manifest, String>, u64)> = Vec::new();
        for (id, text) in own::ALL {
            found.push(((*id).into(), Place::Own, None, Manifest::parse(text, id).map_err(|why| why.to_string()), 0));
        }
        let places = std::iter::once((self.folder(), Place::User));
        let places =
            places.chain(projects.into_iter().map(|project| (project.join(".tive/plugins"), Place::Project(project))));
        for (folder, place) in places {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
                // Half of one, while it is being written, is none.
                if !manifest::is_id(&name) || !path.join("plugin.json").is_file() {
                    continue;
                }
                let id = match &place {
                    Place::Project(project) => format!("{name}@{}", project.display()),
                    _ => name,
                };
                let manifest = Manifest::read(&path).map_err(|why| format!("{why:#}"));
                let print = manifest::fingerprint(&path);
                found.push((id, place.clone(), Some(path), manifest, print));
            }
        }
        let mut state = self.lock();
        let mut changed = Vec::new();
        let ids: BTreeSet<_> = found.iter().map(|(id, ..)| id.clone()).collect();
        let gone: Vec<_> = state.plugins.keys().filter(|id| !ids.contains(*id)).cloned().collect();
        for id in &gone {
            if let Some(mut plugin) = state.plugins.remove(id) {
                plugin.stop();
            }
        }
        for (id, place, folder, manifest, print) in found {
            // Ours are what they are, whatever else has that name.
            if let Some(plugin) = state.plugins.get_mut(&id) {
                if plugin.print == print || (plugin.place == Place::Own) {
                    continue;
                }
                (plugin.manifest, plugin.print, plugin.folder) = (manifest, print, folder);
                plugin.problem = None;
                plugin.complained.clear();
                plugin.stop();
                plugin.note("— changed, started again —".into());
                changed.push(id);
                continue;
            }
            let plugin = Plugin {
                place,
                folder,
                manifest,
                print,
                program: None,
                problem: None,
                log: VecDeque::new(),
                complained: BTreeSet::new(),
                used: Instant::now(),
                calls: 0,
            };
            changed.push(id.clone());
            state.plugins.insert(id, plugin);
        }
        let is_new = !changed.is_empty() || !gone.is_empty();
        let (wire, views) = (state.wire(), state.views_wire());
        // Those that someone looks at go on right away.
        let seen: Vec<_> = changed.iter().flat_map(|id| state.seen(id)).collect();
        drop(state);
        if is_new {
            self.tell_all(wire);
            self.tell_all(views);
        }
        for view in seen {
            self.wake(&view);
        }
    }

    fn save_settings(&self) {
        let body = serde_json::to_vec_pretty(&self.lock().settings).unwrap_or_default();
        if let Err(error) = write_private(&self.0.home.join("plugins.json"), &body) {
            log!("could not save the settings of plugins: {error}");
        }
    }

    /// Soon, as a plugin can keep something new with every key.
    fn save_views(&self) {
        if std::mem::replace(&mut self.lock().is_saving, true) {
            return;
        }
        let plugins = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            plugins.write_views();
        });
    }

    pub fn write_views(&self) {
        let mut state = self.lock();
        state.is_saving = false;
        let kept = state.views.iter().map(|(id, view)| Kept {
            id: id.clone(),
            plugin: view.plugin.clone(),
            name: view.name.clone(),
            params: view.params.clone(),
            folder: view.folder.clone(),
            by: view.by.clone(),
            title: view.title.clone(),
            icon: view.icon.clone(),
            kept: view.kept.clone(),
        });
        let body = serde_json::to_vec(&kept.collect::<Vec<_>>()).unwrap_or_default();
        drop(state);
        if let Err(error) = write_private(&self.0.home.join("views.json"), &body) {
            log!("could not save the views of plugins: {error}");
        }
    }

    // --- programs ---

    /// Starts the program of a plugin, unless it runs. Says why if it cannot.
    fn ensure(&self, id: &str) -> Result<u64, String> {
        let mut state = self.lock();
        let run = state.last + 1;
        let plugin = state.plugins.get(id).ok_or("the plugin is not there any more")?;
        let standing = state.standing(id, plugin);
        let manifest = plugin.manifest.clone()?;
        match standing {
            "off" => return Err("the plugin is switched off".into()),
            "new" => return Err("the user has not allowed this plugin yet".into()),
            _ => {}
        }
        if let Some(program) = &plugin.program {
            return Ok(program.run);
        }
        let started = self.start(id, plugin, &manifest, run);
        state.last = run;
        let Some(plugin) = state.plugins.get_mut(id) else { return Err("the plugin is not there any more".into()) };
        plugin.used = Instant::now();
        match started {
            Ok(program) => {
                plugin.problem = None;
                program.say.send(hello(id, &self.data(id)).to_string()).ok();
                plugin.program = Some(program);
                Ok(run)
            }
            Err(why) => {
                plugin.note(why.clone());
                plugin.problem = Some(why.clone());
                let views = state.views_wire();
                drop(state);
                self.tell_all(views);
                Err(why)
            }
        }
    }

    fn start(&self, id: &str, plugin: &Plugin, manifest: &Manifest, run: u64) -> Result<Program, String> {
        let data = self.data(id);
        private_folder(&data).map_err(|why| why.to_string())?;
        let mut command = match (&plugin.folder, &manifest.run) {
            (Some(folder), Some(how)) => {
                let start = manifest::start(how, folder, &self.kit()).map_err(|why| format!("{why:#}"))?;
                let mut command = tokio::process::Command::new(start.program);
                command.args(start.arguments).envs(start.env).current_dir(folder);
                command
            }
            _ => {
                let mut command = tokio::process::Command::new(std::env::current_exe().map_err(|why| why.to_string())?);
                command.args(["plugin", "own", id]).current_dir(&data);
                command
            }
        };
        command
            .env("PATH", crate::cli::path(&self.0.home))
            .env("TIVE_HOME", &self.0.home)
            .env("TIVE_PLUGIN", id)
            .env("TIVE_DATA", &data)
            .env_remove("TIVE_CHAT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000);
        let mut child = command.spawn().map_err(|why| format!("could not start it: {why}"))?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("could not start it".into());
        };
        let (say, mut said) = unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = said.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() {
                    break;
                }
                stdin.flush().await.ok();
            }
        });
        let (end, ended) = oneshot::channel();
        let (plugins, id) = (self.clone(), id.to_owned());
        tokio::spawn(async move {
            let hears = {
                let (plugins, id) = (plugins.clone(), id.clone());
                tokio::spawn(async move { lines(stdout, |line| plugins.heard(&id, run, &line)).await })
            };
            let complains = {
                let (plugins, id) = (plugins.clone(), id.clone());
                tokio::spawn(async move { lines(stderr, |line| plugins.complain(&id, line)).await })
            };
            #[cfg(unix)]
            let group = child.id();
            let status = tokio::select! {
                status = child.wait() => status.ok(),
                // Also when whoever held the other end is gone.
                _ = ended => None,
            };
            // And whatever it started.
            #[cfg(unix)]
            if let Some(group) = group {
                // SAFETY: Only sends a signal, to a group of processes of our own.
                unsafe { libc::kill(-(group as i32), libc::SIGTERM) };
            }
            child.start_kill().ok();
            child.wait().await.ok();
            tokio::time::timeout(Duration::from_millis(500), async { tokio::join!(hears, complains) }).await.ok();
            if let Some(status) = status {
                plugins.exited(&id, run, status);
            }
        });
        Ok(Program { say, run, end: Some(end), since: Instant::now() })
    }

    fn complain(&self, id: &str, line: String) {
        if let Some(plugin) = self.lock().plugins.get_mut(id) {
            plugin.note(line);
        }
    }

    /// Something is wrong with what it said: once in its log is enough.
    fn object(&self, id: &str, why: String) {
        if let Some(plugin) = self.lock().plugins.get_mut(id)
            && plugin.complained.insert(why.clone())
        {
            plugin.note(format!("tive: {why}"));
        }
    }

    fn exited(&self, id: &str, run: u64, status: std::process::ExitStatus) {
        let mut state = self.lock();
        let Some(plugin) = state.plugins.get_mut(id).filter(|p| p.program.as_ref().is_some_and(|p| p.run == run))
        else {
            return;
        };
        let lasted = plugin.program.take().map(|program| program.since.elapsed()).unwrap_or_default();
        plugin.note(format!("— ended: {status} —"));
        let why = reason(plugin.log.iter().map(String::as_str));
        // One that ran for a while and fell over gets up again by itself.
        let goes_on = lasted > Duration::from_secs(20);
        if !goes_on {
            plugin.problem = Some(why);
        }
        state.waiting.retain(|_, waits| waits.plugin != id || waits.run != run);
        let seen = state.seen(id);
        let (wire, views) = (state.wire(), state.views_wire());
        drop(state);
        self.tell_all(wire);
        self.tell_all(views);
        if goes_on {
            seen.iter().for_each(|view| self.wake(view));
        }
    }

    /// Ends programs that nobody needs, and views nobody has looked at for long.
    fn sweep(&self) {
        let mut state = self.lock();
        let needed: HashSet<_> =
            state.views.values().filter(|view| !view.lookers.is_empty()).map(|view| view.plugin.clone()).collect();
        for (id, plugin) in &mut state.plugins {
            let goes_on = plugin.manifest.as_ref().is_ok_and(|manifest| manifest.background);
            if goes_on || needed.contains(id) || plugin.calls > 0 || plugin.used.elapsed() < IDLE {
                continue;
            }
            plugin.stop();
        }
    }

    /// A question to a program. It is started if need be.
    async fn question(&self, id: &str, method: &str, params: Value, patience: Duration) -> Answer {
        let run = self.ensure(id)?;
        let (send, answer) = oneshot::channel();
        let number = {
            let mut state = self.lock();
            state.last += 1;
            let number = state.last;
            state.waiting.insert(number, Waits { plugin: id.to_owned(), run, answer: send });
            if let Some(plugin) = state.plugins.get_mut(id) {
                (plugin.calls, plugin.used) = (plugin.calls + 1, Instant::now());
            }
            state.say(id, &json!({"jsonrpc": "2.0", "id": number, "method": method, "params": params}));
            number
        };
        let answer = tokio::time::timeout(patience, answer).await;
        let mut state = self.lock();
        state.waiting.remove(&number);
        if let Some(plugin) = state.plugins.get_mut(id) {
            (plugin.calls, plugin.used) = (plugin.calls.saturating_sub(1), Instant::now());
        }
        match answer {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err("the plugin ended before it answered".into()),
            Err(_) => Err("the plugin does not answer".into()),
        }
    }

    // --- what programs say ---

    fn heard(&self, id: &str, run: u64, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let Some(frame) = serde_json::from_str::<Value>(line).ok().filter(Value::is_object) else {
            // Most likely a `print` that someone looks for.
            return self.complain(id, line.to_owned());
        };
        let is_current = |state: &State| {
            let program = state.plugins.get(id).and_then(|plugin| plugin.program.as_ref());
            program.is_some_and(|program| program.run == run)
        };
        let Some(method) = wanted(&frame, "method") else {
            let number = frame["id"].as_u64().unwrap_or_default();
            let mut state = self.lock();
            if let Some(waits) = state.waiting.remove(&number).filter(|waits| waits.run == run) {
                let why = frame["error"]["message"].as_str().or(frame["error"].as_str());
                waits.answer.send(why.map_or_else(|| Ok(frame["result"].clone()), |why| Err(why.to_owned()))).ok();
            }
            return;
        };
        if !is_current(&self.lock()) {
            return;
        }
        let params = frame["params"].clone();
        match method {
            "show" => self.show(id, params),
            "log" => self.complain(id, text(&params, "text").to_owned()),
            _ => {
                let (plugins, id, method) = (self.clone(), id.to_owned(), method.to_owned());
                let number = frame["id"].clone();
                tokio::spawn(async move {
                    let answer = plugins.wish(&id, &method, params).await;
                    if number.is_null() {
                        if let Err(why) = answer {
                            plugins.object(&id, format!("{method}: {why}"));
                        }
                        return;
                    }
                    let mut frame = json!({"jsonrpc": "2.0", "id": number});
                    match answer {
                        Ok(result) => frame["result"] = result,
                        Err(why) => frame["error"] = json!({"code": -32000, "message": why}),
                    }
                    plugins.lock().say(&id, &frame);
                });
            }
        }
    }

    fn show(&self, id: &str, mut params: Value) {
        let mut tree = params["tree"].take();
        parts::settle(&mut tree, false);
        for why in parts::problems(&tree) {
            self.object(id, why);
        }
        let is_large = tree.to_string().len() > parts::LARGEST;
        if is_large {
            return self
                .object(id, "that is too much to show at once; give a long list a `count` and answer `rows`".into());
        }
        let name = text(&params, "view").to_owned();
        let mut state = self.lock();
        let Some(view) = state.views.get_mut(&name).filter(|view| view.plugin == id) else { return };
        let before = (view.title.clone(), view.icon.clone(), view.state.clone(), view.note.clone());
        for (key, field) in [("title", &mut view.title), ("icon", &mut view.icon), ("state", &mut view.state)] {
            if let Some(value) = params[key].as_str().filter(|value| !value.is_empty()) {
                *field = value.chars().take(200).collect();
            }
        }
        if params.get("note").is_some() {
            view.note = text(&params, "note").chars().take(200).collect();
        }
        let is_kept = params.get("kept").is_some_and(|kept| *kept != view.kept);
        if is_kept {
            view.kept = params["kept"].take();
        }
        let is_told = before == (view.title.clone(), view.icon.clone(), view.state.clone(), view.note.clone());
        let mut rests = false;
        if tree.is_object() {
            view.next = Some(tree);
            rests = std::mem::replace(&mut view.is_resting, true);
        }
        let views = (!is_told).then(|| state.views_wire());
        drop(state);
        if let Some(views) = views {
            self.tell_all(views);
        }
        if is_kept || !is_told {
            self.save_views();
        }
        if !rests {
            self.draw(&name);
        }
    }

    /// Tells those who look what is new, and then nothing for a moment.
    fn draw(&self, id: &str) {
        let mut state = self.lock();
        let Some(view) = state.views.get_mut(id) else { return };
        let Some(next) = view.next.take() else {
            view.is_resting = false;
            return;
        };
        let changes = patch::diff(&view.tree, &next);
        let is_first = view.tree.is_null();
        view.tree = next;
        if !changes.is_empty() {
            view.seq += 1;
            let frame = match is_first {
                true => json!({"type": "view_shown", "view": id, "seq": view.seq, "tree": view.tree}),
                false => json!({"type": "view_changed", "view": id, "seq": view.seq, "changes": changes}),
            };
            for conn in view.lookers.keys() {
                self.tell(*conn, frame.clone());
            }
        }
        drop(state);
        let (plugins, id) = (self.clone(), id.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(FRAME).await;
            plugins.draw(&id);
        });
    }

    /// What a plugin wants of Tive.
    async fn wish(&self, id: &str, method: &str, params: Value) -> Answer {
        let view = text(&params, "view").to_owned();
        let (folder, by, lookers) = {
            let state = self.lock();
            let view = state.views.get(&view).filter(|view| view.plugin == id);
            // Without a view, it is about where it was last used.
            let view =
                view.or_else(|| state.views.values().filter(|view| view.plugin == id).max_by_key(|view| view.used));
            view.map_or_else(Default::default, |view| {
                (view.folder.clone(), view.by.clone(), view.lookers.keys().copied().collect::<Vec<_>>())
            })
        };
        let to_lookers = |frame: Value| {
            lookers.iter().for_each(|conn| self.tell(*conn, frame.clone()));
            Ok(json!({"seen": !lookers.is_empty()}))
        };
        match method {
            // Little things that the app does for whoever looks.
            "toast" | "compose" | "link" | "copy" => {
                let mut frame = json!({"type": "view_says", "view": view, "do": method, "sid": by});
                for key in ["text", "url"] {
                    frame[key] = params[key].clone();
                }
                to_lookers(frame)
            }
            "open_file" => {
                let mut frame = self.open_file(&params, Some(&folder), by.as_deref(), Some(id)).await?;
                let answer = json!({"with": frame["with"]});
                (frame["type"], frame["from"]) = ("file_opened".into(), view.into());
                to_lookers(frame)?;
                Ok(answer)
            }
            "open_view" => {
                let plugin = wanted(&params, "plugin").unwrap_or(id);
                let made =
                    self.open(plugin, wanted(&params, "name"), params["params"].clone(), &folder, by.as_deref())?;
                to_lookers(json!({"type": "view_opened", "view": made, "from": view}))?;
                Ok(json!({"view": made}))
            }
            "close_view" => {
                self.close(&view);
                Ok(json!({}))
            }
            "call" => {
                let other = self.lock().find(text(&params, "plugin"), Some(&folder))?;
                self.call(&other, text(&params, "method"), params["params"].clone(), None, &folder).await
            }
            // An agent, with a task: a new chat, or one beside the chat this came from.
            "agent" => {
                let task = text(&params, "text");
                if task.trim().is_empty() {
                    return Err("say what it is to do".into());
                }
                let beside = by.filter(|_| params["new"] != true);
                if let Some(sid) = beside {
                    let made = self
                        .ask_hub(json!({"type": "start_beside", "sid": sid, "text": task, "name": params["name"],
                        "agent": params["agent"], "copy": params["copy"], "fresh": params["fresh"]}));
                    return made.await.map(|made| json!({"chat": made["block"]}));
                }
                let made = self.ask_hub(json!({"type": "new", "cwd": folder, "agent": params["agent"]})).await?;
                let sid = made["sid"].clone();
                self.0.hub.send(Msg::Command {
                    conn: SELF,
                    command: json!({"type": "prompt", "sid": sid, "text": task,
                    "localId": uuid::Uuid::new_v4().to_string()}),
                });
                Ok(json!({"chat": sid}))
            }
            // A command in a terminal that the user can watch.
            "run" => {
                let made = self.ask_hub(
                    json!({"type": "terminal_new", "cwd": folder, "run": params["command"], "name": params["name"]}),
                );
                made.await.map(|made| json!({"terminal": made["terminal"]}))
            }
            "trash" => {
                let path = crate::media::place(text(&params, "path")).map_err(|why| why.to_string())?;
                tokio::task::spawn_blocking(move || own::trash(&path)).await.map_err(|why| why.to_string())??;
                Ok(json!({}))
            }
            _ => Err(format!("Tive has no “{method}”")),
        }
    }

    /// Asks the hub as an app would, and waits for the answer.
    async fn ask_hub(&self, mut command: Value) -> Answer {
        let id = format!("plugin-{}", uuid::Uuid::new_v4().simple());
        (command["id"], command["localId"]) = (id.clone().into(), id.clone().into());
        let (send, answer) = oneshot::channel();
        self.lock().asked.insert(id.clone(), send);
        self.0.hub.send(Msg::Command { conn: SELF, command });
        let answer = tokio::time::timeout(Duration::from_secs(30), answer).await;
        self.lock().asked.remove(&id);
        let answer = answer.ok().and_then(Result::ok).ok_or("Tive does not answer")?;
        match wanted(&answer, "message").filter(|_| answer["type"] == "error") {
            Some(why) => Err(why.to_owned()),
            None => Ok(answer),
        }
    }

    // --- views ---

    /// Opens a view, or shows something else in the one that is there.
    fn open(
        &self,
        wanted: &str,
        name: Option<&str>,
        params: Value,
        folder: &str,
        by: Option<&str>,
    ) -> Result<String, String> {
        let mut state = self.lock();
        let plugin = state.find(wanted, Some(folder))?;
        let manifest = state.plugins.get(&plugin).ok_or("the plugin is not there any more")?.manifest.clone()?;
        let kind = manifest
            .view(name)
            .ok_or_else(|| format!("{} has no view “{}”", manifest.name, name.unwrap_or_default()))?;
        let there = state
            .views
            .iter()
            .filter(|(_, view)| view.plugin == plugin && view.name == kind.name && view.folder == folder);
        let there = there.filter(|(_, view)| kind.single || view.params == params).map(|(id, _)| id.clone()).next();
        if let Some(id) = there {
            if let Some(view) = state.views.get_mut(&id) {
                view.used = Instant::now();
                if view.params != params {
                    (view.params, view.kept, view.opened) = (params, Value::Null, None);
                }
            }
            drop(state);
            self.wake(&id);
            self.save_views();
            return Ok(id);
        }
        if state.views.len() >= MOST_VIEWS {
            let oldest =
                state.views.iter().filter(|(_, view)| view.lookers.is_empty()).min_by_key(|(_, view)| view.used);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                state.views.remove(&oldest);
            }
        }
        // They sort by when they were opened, which is the order of their tabs.
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let id = format!("v-{:012x}{}", since.as_millis(), &uuid::Uuid::new_v4().simple().to_string()[..4]);
        let view = View {
            plugin,
            name: kind.name.clone(),
            params: if params.is_null() { json!({}) } else { params },
            folder: folder.to_owned(),
            by: by.map(str::to_owned),
            is_told: false,
            title: kind.title.clone(),
            icon: kind.icon.clone(),
            state: "open".into(),
            note: String::new(),
            kept: Value::Null,
            tree: Value::Null,
            seq: 0,
            next: None,
            is_resting: false,
            opened: None,
            lookers: HashMap::new(),
            used: Instant::now(),
        };
        state.views.insert(id.clone(), view);
        let views = state.views_wire();
        drop(state);
        self.tell_all(views);
        self.save_views();
        // So that it is there by the time someone looks.
        self.wake(&id);
        Ok(id)
    }

    /// Makes sure that the program runs and knows of this view.
    fn wake(&self, id: &str) {
        let Some(plugin) = self.lock().views.get(id).map(|view| view.plugin.clone()) else { return };
        let Ok(run) = self.ensure(&plugin) else { return };
        let mut state = self.lock();
        let Some(view) = state.views.get_mut(id).filter(|view| view.opened != Some(run)) else { return };
        view.opened = Some(run);
        let (visible, wide) = view.seen();
        let frame = json!({"jsonrpc": "2.0", "method": "open", "params": {"view": id, "name": view.name,
            "params": view.params, "project": view.folder, "chat": view.by, "kept": view.kept,
            "wide": wide, "visible": visible}});
        state.say(&plugin, &frame);
    }

    fn look(&self, id: &str, conn: u64, wide: bool) -> Result<(), String> {
        let mut state = self.lock();
        let view = state.views.get_mut(id).ok_or("it was closed")?;
        let before = view.seen();
        view.lookers.insert(conn, Looker { wide });
        view.used = Instant::now();
        let shown = json!({"type": "view_shown", "view": id, "seq": view.seq, "tree": view.tree});
        state.say_seen(id, before);
        drop(state);
        self.tell(conn, shown);
        self.wake(id);
        Ok(())
    }

    fn leave(&self, id: &str, conn: u64) {
        let mut state = self.lock();
        let Some(view) = state.views.get_mut(id) else { return };
        view.used = Instant::now();
        let before = view.seen();
        view.lookers.remove(&conn);
        let plugin = view.plugin.clone();
        state.say_seen(id, before);
        if let Some(plugin) = state.plugins.get_mut(&plugin) {
            plugin.used = Instant::now();
        }
    }

    fn close(&self, id: &str) -> bool {
        let mut state = self.lock();
        let Some(mut view) = state.views.remove(id) else { return false };
        state.say(&view.plugin, &json!({"jsonrpc": "2.0", "method": "close", "params": {"view": id}}));
        // As after a restart: the program hears of it anew if it comes back.
        view.lookers.clear();
        (view.opened, view.next) = (None, None);
        state.closed.retain(|(at, ..)| at.elapsed() < crate::shells::UNDO);
        state.closed.push((Instant::now(), id.to_owned(), view));
        let views = state.views_wire();
        drop(state);
        self.tell_all(views);
        self.save_views();
        true
    }

    /// Brings one back that was closed within the last minute.
    pub fn reopen(&self, id: &str) -> bool {
        let mut state = self.lock();
        state.closed.retain(|(at, ..)| at.elapsed() < crate::shells::UNDO);
        let Some(at) = state.closed.iter().position(|(_, closed, _)| closed == id) else { return false };
        let (_, id, mut view) = state.closed.remove(at);
        view.used = Instant::now();
        state.views.insert(id, view);
        let views = state.views_wire();
        drop(state);
        self.tell_all(views);
        self.save_views();
        true
    }

    /// The last one of a project that can come back, and its name.
    pub fn last_closed(&self, folder: &Path) -> Option<(String, String)> {
        let state = self.lock();
        let mut fresh = state.closed.iter().rev().filter(|(at, ..)| at.elapsed() < crate::shells::UNDO);
        let last = fresh.find(|(.., view)| Path::new(&view.folder) == folder);
        last.map(|(_, id, view)| (id.clone(), view.title.clone()))
    }

    /// What it shows, in words.
    pub fn outline(&self, id: &str) -> Option<String> {
        let state = self.lock();
        let view = state.views.get(id)?;
        let problem = state.plugins.get(&view.plugin).and_then(|plugin| plugin.problem.clone());
        Some(match problem {
            Some(why) => format!("{} does not run:\n{why}", view.title),
            None if view.tree.is_null() => format!("{} shows nothing yet", view.title),
            None => {
                let about = [&view.state, &view.note].into_iter().filter(|text| !text.is_empty() && *text != "open");
                let about = about.fold(view.title.clone(), |all, text| format!("{all} · {text}"));
                format!("{about}\n{}", parts::outline(view.next.as_ref().unwrap_or(&view.tree)))
            }
        })
    }

    async fn call(&self, id: &str, method: &str, params: Value, view: Option<&str>, folder: &str) -> Answer {
        let known = {
            let state = self.lock();
            let manifest = state.plugins.get(id).ok_or("the plugin is not there any more")?.manifest.clone()?;
            manifest.methods.iter().any(|known| known.name == method).then_some(()).ok_or_else(|| {
                let names: Vec<_> = manifest.methods.iter().map(|method| &*method.name).collect();
                match names.is_empty() {
                    true => format!("{} has no methods", manifest.name),
                    false => format!(
                        "{} has no method “{method}” in its plugin.json; it has: {}",
                        manifest.name,
                        names.join(", ")
                    ),
                }
            })
        };
        known?;
        // The view last used in this project, unless one is named.
        let view = {
            let state = self.lock();
            let mine = state.views.iter().filter(|(_, view)| view.plugin == id);
            let named =
                view.filter(|view| state.views.get(*view).is_some_and(|view| view.plugin == id)).map(str::to_owned);
            named.or_else(|| {
                mine.filter(|(_, view)| view.folder == folder)
                    .max_by_key(|(_, view)| view.used)
                    .map(|(id, _)| id.clone())
            })
        };
        if let Some(view) = &view {
            self.wake(view);
        }
        let params = if params.is_null() { json!({}) } else { params };
        let asked = json!({"method": method, "params": params, "view": view, "project": folder});
        self.question(id, "call", asked, CALL).await
    }

    /// Who shows a file: the app itself, a plugin, or the one that was asked for.
    async fn open_file(&self, asked: &Value, folder: Option<&str>, by: Option<&str>, except: Option<&str>) -> Answer {
        let path = text(asked, "path");
        let is_whole = Path::new(path).is_absolute() || path.starts_with("~");
        let place = if is_whole {
            path.to_owned()
        } else {
            Path::new(folder.unwrap_or_default()).join(path).to_string_lossy().into_owned()
        };
        let place = crate::media::place(&place).map_err(|why| why.to_string())?;
        let is_folder = place.is_dir();
        if !is_folder && !place.is_file() {
            return Err(format!("{} is not there", place.display()));
        }
        let name = place.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
        // `a.tar.gz` is a `tar.gz` first and a `gz` then.
        let endings = name.match_indices('.').map(|(at, _)| name[at + 1..].to_owned());
        let endings: Vec<_> = if is_folder { vec!["/".into()] } else { endings.collect() };
        let (chosen, others) = {
            let state = self.lock();
            let openers = state.openers();
            let chosen = endings.iter().find_map(|ending| openers.get(ending).cloned());
            let can = |id: &&String| {
                let plugin = &state.plugins[*id];
                let opens = plugin.manifest.iter().flat_map(|manifest| &manifest.opens);
                state.standing(id, plugin) == "on" && opens.into_iter().any(|kind| endings.contains(kind))
            };
            let others: Vec<_> = state.plugins.keys().filter(can).map(|id| {
                json!({"id": id, "name": state.plugins[id].manifest.as_ref().map_or("", |manifest| &manifest.name)})
            }).collect();
            (chosen, others)
        };
        // Asked for with nothing that would do, the viewer still says what is in a file.
        let with = match wanted(asked, "with") {
            Some("tive") => None,
            Some(with) => Some(self.lock().find(with, folder)?),
            None => chosen.filter(|id| Some(&**id) != except || is_folder),
        };
        let mut frame = json!({"path": place, "with": with.as_deref().unwrap_or("tive"), "choices": others});
        if let Some(with) = with {
            let name = {
                let state = self.lock();
                let manifest = state.plugins.get(&with).and_then(|plugin| plugin.manifest.as_ref().ok());
                // One made for files, if there is one.
                manifest.and_then(|manifest| manifest.view(Some("file")).map(|view| view.name.clone()))
            };
            frame["view"] =
                self.open(&with, name.as_deref(), json!({"path": place}), folder.unwrap_or_default(), by)?.into();
        }
        Ok(frame)
    }

    // --- what apps and `tive` want ---

    pub fn ask(&self, ask: Ask) {
        let plugins = self.clone();
        tokio::spawn(async move {
            let (conn, id, kind) = (ask.conn, ask.command["id"].clone(), ask.command["type"].clone());
            let sid = ask.command["sid"].clone();
            let mut frame = match plugins.serve(ask).await {
                Ok(Value::Null) => return,
                Ok(frame) => frame,
                Err(why) => json!({"type": "error", "cmd": kind, "message": why}),
            };
            (frame["id"], frame["sid"]) = (id, sid);
            plugins.tell(conn, frame);
        });
    }

    async fn serve(&self, ask: Ask) -> Answer {
        let Ask { conn, folder, is_trusted, by, command } = ask;
        if let Some(folder) = folder.as_deref().filter(|_| is_trusted) {
            self.know_project(folder);
        }
        let here = folder.clone().unwrap_or_default();
        // Whoever just wrote something means what it says now, and not when we hear of it.
        if matches!(
            text(&command, "type"),
            "plugins" | "plugin_call" | "plugin_set" | "plugin_log" | "view_open" | "open_file"
        ) {
            let plugins = self.clone();
            tokio::task::spawn_blocking(move || plugins.scan()).await.ok();
        }
        let of = |key: &str| text(&command, key).to_owned();
        let (view, wanted_plugin) = (of("view"), of("plugin"));
        match text(&command, "type") {
            "plugins" => Ok(self.wire()),
            "views" => Ok(self.views()),
            "plugin_set" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                self.set(&plugin, &command);
                Ok(self.wire())
            }
            "plugin_restart" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                self.restart(&plugin);
                Ok(json!({"type": "plugin_restarted"}))
            }
            "plugin_remove" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let place = self.lock().plugins.get(&plugin).and_then(|plugin| plugin.folder.clone());
                let place = place.ok_or("it is part of Tive, but can be switched off")?;
                tokio::task::spawn_blocking(move || own::trash(&place)).await.map_err(|why| why.to_string())??;
                self.lock().settings.allowed.remove(&plugin);
                self.save_settings();
                self.scan();
                Ok(self.wire())
            }
            "plugin_get" => {
                let made = kit::get(&self.folder(), &wanted_plugin).map_err(|why| why.to_string())?;
                // Whoever asks for one of ours has decided.
                self.lock().settings.allowed.insert(wanted_plugin.clone(), made);
                self.save_settings();
                self.scan();
                Ok(self.wire())
            }
            "plugin_new" => {
                let folder = match (command["project"] == true, &folder) {
                    (true, Some(folder)) if is_trusted => Path::new(folder).join(".tive/plugins"),
                    (true, _) => return Err("the project is not trusted yet".into()),
                    _ => self.folder(),
                };
                let made = kit::new(&folder, &of("name"), command["python"] == true, &self.kit())
                    .map_err(|why| why.to_string())?;
                self.know_project(&here);
                self.scan();
                Ok(json!({"type": "plugin_made", "folder": made}))
            }
            "plugin_log" => {
                let state = self.lock();
                let plugin = state.find(&wanted_plugin, folder.as_deref())?;
                let plugin = state.plugins.get(&plugin).ok_or("the plugin is not there any more")?;
                let mut lines: Vec<_> = plugin.manifest.as_ref().err().cloned().into_iter().collect();
                // Of earlier runs, only if all of it is wanted.
                let is_start = |line: &String| line.starts_with("— changed") && command["all"] != true;
                let start = plugin.log.iter().rposition(is_start).unwrap_or(0);
                lines.extend(plugin.log.iter().skip(start).cloned());
                Ok(json!({"type": "plugin_log", "text": lines.join("\n")}))
            }
            "plugin_gallery" => Ok(json!({"type": "plugin_gallery", "plugins": kit::gallery(&self.folder())})),
            "opener_set" => {
                let (kind, with) = (of("ext").trim_start_matches('.').to_lowercase(), of("plugin"));
                if with.is_empty() {
                    self.lock().settings.openers.remove(&kind);
                } else {
                    self.lock().settings.openers.insert(kind, with);
                }
                self.save_settings();
                let wire = self.wire();
                self.tell_all(wire);
                Ok(Value::Null)
            }
            "plugin_call" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let view = Some(&*view).filter(|view| !view.is_empty());
                let result = self.call(&plugin, &of("method"), command["params"].clone(), view, &here).await?;
                Ok(json!({"type": "plugin_answer", "plugin": plugin, "method": command["method"], "result": result}))
            }
            "view_open" => {
                let name = wanted(&command, "name");
                let made = self.open(&wanted_plugin, name, command["params"].clone(), &here, by.as_deref())?;
                // One that an agent opens is shown where the user is.
                if command["show"] == true {
                    if let Some(view) = self.lock().views.get_mut(&made) {
                        view.is_told = by.is_some();
                    }
                    self.tell_all(self.views());
                    self.tell_all(json!({"type": "view_opened", "view": made, "sid": by, "show": true}));
                }
                Ok(json!({"type": "view_opened", "view": made}))
            }
            "open_file" => {
                let mut frame = self.open_file(&command, folder.as_deref(), by.as_deref(), None).await?;
                frame["type"] = "file_opened".into();
                if command["show"] == true {
                    let mut told = frame.clone();
                    (told["sid"], told["show"]) = (json!(by), true.into());
                    self.tell_all(told);
                }
                Ok(frame)
            }
            "view_look" => self.look(&view, conn, command["wide"] == true).map(|()| Value::Null),
            "view_leave" => {
                self.leave(&view, conn);
                Ok(Value::Null)
            }
            "view_close" => {
                self.close(&view);
                Ok(Value::Null)
            }
            "view_reopen" => {
                self.reopen(&view).then_some(Value::Null).ok_or_else(|| "it was closed too long ago".into())
            }
            "view_text" => {
                let text = self.outline(&view).ok_or("it was closed")?;
                Ok(json!({"type": "view_text", "text": text}))
            }
            "view_event" => {
                let mut state = self.lock();
                let seen = state.views.get_mut(&view).ok_or("it was closed")?;
                seen.used = Instant::now();
                let plugin = seen.plugin.clone();
                let frame = json!({"jsonrpc": "2.0", "method": "event", "params": {"view": view,
                    "action": command["action"], "value": command["value"]}});
                if state.say(&plugin, &frame) {
                    return Ok(Value::Null);
                }
                drop(state);
                // It had ended meanwhile. What was done is not lost.
                self.wake(&view);
                self.lock().say(&plugin, &frame);
                Ok(Value::Null)
            }
            "view_rows" => {
                // What someone sees can be from before the program rested.
                self.wake(&view);
                let plugin = self.lock().views.get(&view).ok_or("it was closed")?.plugin.clone();
                let count = command["count"].as_u64().unwrap_or(100).min(1000);
                let asked = json!({"view": view, "list": command["list"], "from": command["from"], "count": count});
                let mut rows = self.question(&plugin, "rows", asked, ROWS).await?;
                if rows.is_array() {
                    rows = json!({"rows": rows});
                }
                (rows["type"], rows["view"]) = ("view_rows".into(), view.into());
                (rows["list"], rows["from"], rows["version"]) =
                    (command["list"].clone(), command["from"].clone(), command["version"].clone());
                Ok(rows)
            }
            other => Err(format!("plugins do not know “{other}”")),
        }
    }

    fn set(&self, id: &str, command: &Value) {
        let mut state = self.lock();
        let folder = state.plugins.get(id).and_then(|plugin| plugin.folder.clone());
        if let Some(allowed) = command["allowed"].as_bool() {
            match folder.filter(|_| allowed) {
                Some(folder) => drop(state.settings.allowed.insert(id.to_owned(), folder)),
                None => drop(state.settings.allowed.remove(id)),
            }
        }
        if let Some(on) = command["on"].as_bool() {
            if on {
                state.settings.off.remove(id)
            } else {
                state.settings.off.insert(id.to_owned())
            };
        }
        let is_on = state.plugins.get(id).is_some_and(|plugin| state.standing(id, plugin) == "on");
        if !is_on && let Some(plugin) = state.plugins.get_mut(id) {
            plugin.stop();
        }
        let seen = state.seen(id);
        let wire = state.wire();
        drop(state);
        self.save_settings();
        self.tell_all(wire);
        if is_on {
            seen.iter().for_each(|view| self.wake(view));
        }
    }

    fn restart(&self, id: &str) {
        let mut state = self.lock();
        if let Some(plugin) = state.plugins.get_mut(id) {
            plugin.stop();
            plugin.problem = None;
        }
        let views = state.seen(id);
        let wire = state.views_wire();
        drop(state);
        self.tell_all(wire);
        if views.is_empty() {
            self.ensure(id).ok();
        }
        views.iter().for_each(|view| self.wake(view));
    }

    /// Whether an agent has to ask before it calls this: not for what only looks.
    pub fn acts(&self, plugin: &str, method: &str, folder: Option<&str>) -> bool {
        let state = self.lock();
        let Ok(id) = state.find(plugin, folder) else { return false };
        let manifest = state.plugins.get(&id).and_then(|plugin| plugin.manifest.as_ref().ok());
        manifest.is_none_or(|manifest| !manifest.methods.iter().any(|known| known.name == method && known.reads))
    }
}

/// What it said last that means something to whoever wrote it: not how its language works inside.
fn reason<'a>(log: impl Iterator<Item = &'a str>) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut is_apart = false;
    for line in log {
        // Only what was said since it was last started.
        if line.starts_with("— changed") || line.starts_with("— ended") {
            if !line.starts_with("— ended") {
                lines.clear();
            }
            continue;
        }
        let bare = line.trim_start();
        // Where Node itself was at the time comes first, up to an empty line.
        is_apart = line.starts_with("node:internal/") || (is_apart && !bare.is_empty());
        if is_apart {
            continue;
        }
        let is_inside = bare.starts_with("at ") && (bare.contains("node:") || bare.contains("/kit/tive.mjs"));
        if !is_inside
            && !bare.starts_with("Node.js v")
            && !(bare.is_empty() && lines.last().is_none_or(|last| last.is_empty()))
        {
            lines.push(line);
        }
    }
    let from = lines.len().saturating_sub(16);
    let said = lines[from..].join("\n").trim_end().to_owned();
    if said.is_empty() { "It ended without a word".into() } else { said }
}

/// The first thing a program is told.
fn hello(id: &str, data: &Path) -> Value {
    json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocol": PROTOCOL, "plugin": id, "data": data,
        "tive": env!("CARGO_PKG_VERSION"), "system": std::env::consts::OS}})
}

#[cfg(test)]
mod tests {
    use super::reason;

    #[test]
    fn the_reason_is_what_was_written_wrong() {
        let log = "old\n— changed, started again —\nnode:internal/run_main:107\n    trigger(\n    ^\n\n/p/main.ts:3\nserve(;\n      ^\n\nSyntaxError: Expression expected\n    \
                   at compile (node:internal/x:1:2)\n    at main (/p/main.ts:9:1)\n  code: 'E'\n}\n\nNode.js v24.1.0\n— ended: exit status: 1 —";
        assert_eq!(
            reason(log.lines()),
            "/p/main.ts:3\nserve(;\n      ^\n\nSyntaxError: Expression expected\n    at main (/p/main.ts:9:1)\n  code: 'E'\n}"
        );
        assert_eq!(reason(["— ended: signal: 9 —"].into_iter()), "It ended without a word");
    }
}
