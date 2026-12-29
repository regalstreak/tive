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

use super::gallery::{self, Address, Entry};
use super::health::{self, Health};
use super::shared::{How, Shelf};
use super::{kit, manifest, may, own, parts, shared};
use crate::config::{private_folder, write_private};
use crate::hub::{Hub, Msg};
use crate::log;
use manifest::Manifest;

/// The number under which plugins talk to the hub, as if they were an app.
/// Who shows a file, if it is neither Tive nor a plugin: a web page, or the program of the computer.
const ELSEWHERE: [&str; 2] = ["browser", "system"];
pub const SELF: u64 = u64::MAX - 7;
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
    pid: Option<u32>,
    say: UnboundedSender<String>,
    /// Tells its words from those of one before it.
    run: u64,
    end: Option<oneshot::Sender<()>>,
    since: Instant,
    /// The projects whose shared values it was told.
    knows: HashSet<String>,
    /// The projects of which it hears what happens to blocks.
    follows: HashSet<String>,
    /// The projects whose files it can reach, if it is held to that.
    reaches: Option<HashSet<String>>,
    /// How often it shared something, so that it can tell what is older than its own.
    shares: u64,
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
    health: Health,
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
    /// Only made for a picture of it, and in no list.
    is_posing: bool,
    /// The one that poses with it, for which it was opened.
    poses_for: Option<String>,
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
    /// What they agreed to then, where a plugin said what it may do.
    granted: BTreeMap<String, Vec<String>>,
    off: BTreeSet<String>,
    /// By ending. `tive` is what the apps show by themselves.
    openers: BTreeMap<String, String>,
    /// Addresses of lists of blocks that the user wants to choose from.
    lists: Vec<String>,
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
    /// What views have in common, by plugin and project.
    shelves: HashMap<(String, String), Shelf>,
    /// Closed a moment ago, the last one at the end.
    closed: Vec<(Instant, String, View)>,
    settings: Settings,
    projects: BTreeSet<PathBuf>,
    /// What those lists had when they were last read, and what there is something newer of.
    listed: Vec<Entry>,
    newer: BTreeSet<String>,
    looked: Option<Instant>,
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
    /// One at a time, or one that began earlier brings back what was there before.
    scans: Mutex<()>,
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

/// So long what others have is not asked for again by itself.
const LOOK_AGAIN: Duration = Duration::from_secs(3600);
const LARGEST_LIST: usize = 4 << 20;

/// Work with files and other programs, away from what answers everybody.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await.map_err(|why| why.to_string())?;
    done.map_err(|why| format!("{why:#}"))
}

/// A list of blocks that somebody keeps on the web.
async fn read_list(address: &str) -> Result<Vec<Entry>, String> {
    if !address.starts_with("https://") {
        return Err("a list has an address that starts with https://".into());
    }
    let http = crate::speech::http().map_err(|why| why.to_string())?;
    let read = async {
        let mut answer = http.get(address).send().await?.error_for_status()?;
        let mut body = Vec::new();
        while let Some(piece) = answer.chunk().await? {
            anyhow::ensure!(body.len() + piece.len() <= LARGEST_LIST, "it is too large");
            body.extend_from_slice(&piece);
        }
        anyhow::Ok(serde_json::from_slice::<Value>(&body)?)
    };
    let read = tokio::time::timeout(Duration::from_secs(20), read).await.map_err(|_| "it does not answer")?;
    let list = read.map_err(|why| format!("it is no list of blocks: {why:#}"))?;
    if !list["blocks"].is_array() {
        return Err("it is no list of blocks".into());
    }
    Ok(gallery::entries(&list))
}

const WAITS: &str = "the user has not allowed it yet, and nothing of it runs before. It waits for them, in Tive: tell them so, and wait. Only they can allow it";
const IN_TERMINAL: &str = "it is a program in a terminal, and has no view to look at";

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn wanted<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str().filter(|text| !text.is_empty())
}

impl View {
    fn new(plugin: String, name: String, params: Value, folder: &str, by: Option<&str>) -> Self {
        Self {
            plugin,
            name,
            params,
            folder: folder.to_owned(),
            by: by.map(str::to_owned),
            is_told: false,
            title: String::new(),
            icon: String::new(),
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
            is_posing: false,
            poses_for: None,
        }
    }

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
        plugin.place == Place::Own || (self.was_allowed(id, plugin) && self.covers(id, plugin))
    }

    fn was_allowed(&self, id: &str, plugin: &Plugin) -> bool {
        plugin.folder.is_some() && self.settings.allowed.get(id) == plugin.folder.as_ref()
    }

    /// It does not want more now than what the user agreed to.
    fn covers(&self, id: &str, plugin: &Plugin) -> bool {
        let granted = self.settings.granted.get(id).map(Vec::as_slice);
        plugin.manifest.as_ref().is_ok_and(|manifest| may::covers(granted, manifest.wants()))
    }

    fn may(&self, id: &str) -> Option<&[String]> {
        self.plugins.get(id)?.manifest.as_ref().ok()?.wants()
    }

    /// The user agreed: to `shown`, if the app says what that was.
    fn allow(&mut self, id: &str, folder: PathBuf, shown: Option<Vec<String>>) {
        let granted = shown.or_else(|| self.may(id).map(<[_]>::to_vec));
        self.settings.allowed.insert(id.to_owned(), folder);
        match granted {
            Some(granted) => drop(self.settings.granted.insert(id.to_owned(), granted)),
            None => drop(self.settings.granted.remove(id)),
        }
    }

    /// The projects in which a plugin is open, and `folder`.
    fn projects_of(&self, id: &str, folder: &str) -> HashSet<String> {
        let open = self.views.values().filter(|view| view.plugin == id).map(|view| view.folder.clone());
        open.chain([folder.to_owned()]).filter(|folder| Path::new(folder).is_absolute()).collect()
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
            // It was changed, and wants more than before.
            if self.was_allowed(id, plugin) && !self.covers(id, plugin) && plugin.manifest.is_ok() {
                wire["asks"] = format!("It wants more than before. {}", text(&wire, "asks")).into();
            }
            wire["problem"] = json!(plugin.manifest.as_ref().err().or(plugin.problem.as_ref()));
            wire["folder"] = json!(plugin.folder);
            if let Some(place) = plugin.folder.as_deref().filter(|_| plugin.place == Place::User) {
                let source = gallery::source(place);
                let is_ours = source.as_ref().is_none_or(|source| source.address.from == gallery::OURS);
                wire["from"] = json!(source.map(|source| source.address.says()).filter(|_| !is_ours));
                wire["newer"] = (self.newer.contains(id) || (is_ours && kit::is_old(place, id))).into();
                wire["before"] = place.parent().is_some_and(|all| gallery::has_before(all, id)).into();
            }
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
            } else if ELSEWHERE.contains(&&**chosen)
                || self.plugins.get(chosen).is_some_and(|plugin| self.standing(chosen, plugin) == "on")
            {
                openers.insert(kind.clone(), chosen.clone());
            }
        }
        openers
    }

    fn views_wire(&self) -> Value {
        let views = self.views.iter().filter(|(_, view)| !view.is_posing);
        let views = views.map(|(id, view)| view.wire(id, self.plugins.get(&view.plugin)));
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
        let first = found.next().ok_or_else(|| format!("there is no plugin “{wanted}”; see: tive block kinds"))?;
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
            let mut view = View::new(kept.plugin, kept.name, kept.params, &kept.folder, kept.by.as_deref());
            (view.title, view.icon, view.kept) = (kept.title, kept.icon, kept.kept);
            (kept.id, view)
        });
        let state = State { views: views.collect(), settings, ..State::default() };
        let plugins = Self(Arc::new(Shared {
            home: home.to_owned(),
            hub: hub.clone(),
            state: Mutex::new(state),
            scans: Mutex::default(),
        }));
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
                if frame.contains("\"type\":\"event\"")
                    && let Ok(event) = serde_json::from_str::<Value>(&frame)
                    && event["type"] == "event"
                {
                    hearing.happened(&event);
                    continue;
                }
                if frame.contains("\"plugin-")
                    && let Ok(frame) = serde_json::from_str::<Value>(&frame)
                {
                    // By the other name, a message is confirmed as well that was only part of what was asked.
                    let is_answer = matches!(text(&frame, "type"), "created" | "error");
                    let local = wanted(&frame, "localId").filter(|_| is_answer);
                    let id = wanted(&frame, "id").or(local).unwrap_or_default().to_owned();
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
                sweeping.weigh().await;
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
        let _one = self.0.scans.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
                plugin.health = Health::default();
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
                health: Health::default(),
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
        let shelves: Vec<_> = self.lock().shelves.keys().cloned().collect();
        shelves.iter().for_each(|(id, project)| self.write_shelf(id, project));
        let mut state = self.lock();
        state.is_saving = false;
        let kept = state.views.iter().filter(|(_, view)| !view.is_posing).map(|(id, view)| Kept {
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

    /// Starts the program of a plugin, unless it runs. Says why if it cannot. One that is held to
    /// the files of its projects starts again where it is used in another, as it cannot be given more.
    fn ensure(&self, id: &str, folder: &str) -> Result<u64, String> {
        let mut state = self.lock();
        let run = state.last + 1;
        let projects = state.projects_of(id, folder);
        if let Some(plugin) = state.plugins.get_mut(id) {
            let program = plugin.program.as_ref().and_then(|program| program.reaches.as_ref());
            if program.is_some_and(|reaches| !projects.is_subset(reaches)) {
                plugin.stop();
            }
        }
        let plugin = state.plugins.get(id).ok_or("the plugin is not there any more")?;
        let standing = state.standing(id, plugin);
        let manifest = plugin.manifest.clone()?;
        match standing {
            "off" => return Err("the plugin is switched off".into()),
            "new" => return Err(WAITS.into()),
            _ => {}
        }
        if let Some(program) = &plugin.program {
            return Ok(program.run);
        }
        if manifest.terminal.is_some() {
            return Err(IN_TERMINAL.into());
        }
        let started = self.start(id, plugin, &manifest, run, projects);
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

    fn start(
        &self,
        id: &str,
        plugin: &Plugin,
        manifest: &Manifest,
        run: u64,
        projects: HashSet<String>,
    ) -> Result<Program, String> {
        let data = self.data(id);
        private_folder(&data).map_err(|why| why.to_string())?;
        let mut reaches = None;
        let mut command = 'made: {
            match (&plugin.folder, &manifest.run) {
                (Some(folder), Some(how)) => {
                    let start = manifest::start(how, folder, &self.kit()).map_err(|why| format!("{why:#}"))?;
                    let Some(may) = manifest.wants() else {
                        let mut command = tokio::process::Command::new(start.program);
                        command.args(start.arguments).envs(start.env).current_dir(folder);
                        break 'made command;
                    };
                    let (temporary, folders) =
                        (data.join("tmp"), projects.iter().map(PathBuf::from).collect::<Vec<_>>());
                    private_folder(&temporary).map_err(|why| why.to_string())?;
                    let places = may::Places {
                        home: &self.0.home,
                        own: folder,
                        kit: &self.kit(),
                        data: &data,
                        projects: &folders,
                    };
                    let (start, env) = may::hold(start, may, &places);
                    reaches = may.iter().any(|one| one == "project").then_some(projects);
                    let mut command = tokio::process::Command::new(start.program);
                    command.env_clear().envs(env).env("TMPDIR", temporary);
                    command.args(start.arguments).envs(start.env).current_dir(folder);
                    command
                }
                _ => {
                    let mut command =
                        tokio::process::Command::new(std::env::current_exe().map_err(|why| why.to_string())?);
                    command.args(["plugin", "own", id]).current_dir(&data);
                    command
                }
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
        let pid = child.id();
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
        Ok(Program {
            pid,
            say,
            run,
            end: Some(end),
            since: Instant::now(),
            knows: HashSet::new(),
            follows: HashSet::new(),
            reaches,
            shares: 0,
        })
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

    /// Sees how much memory programs take, and ends one that takes far too much.
    async fn weigh(&self) {
        let running = || {
            let state = self.lock();
            let programs =
                state.plugins.iter().filter_map(|(id, plugin)| Some((id.clone(), plugin.program.as_ref()?.pid?)));
            programs.collect::<Vec<_>>()
        };
        let running = running();
        let pids: Vec<_> = running.iter().map(|(_, pid)| *pid).collect();
        let sizes = tokio::task::spawn_blocking(move || health::memory(&pids)).await.unwrap_or_default();
        let mut has_ended = false;
        for (id, pid) in running {
            let Some((_, size)) = sizes.iter().find(|(one, _)| *one == pid) else { continue };
            let mut state = self.lock();
            let Some(plugin) = state.plugins.get_mut(&id) else { continue };
            plugin.health.memory = *size;
            if *size > health::MOST_MEMORY {
                plugin.stop();
                let why = format!("It took {} MB of memory, and was ended", size >> 20);
                plugin.note(format!("tive: {why}"));
                plugin.problem = Some(why);
                has_ended = true;
            }
        }
        if has_ended {
            let views = self.views();
            self.tell_all(views);
        }
    }

    /// How plugins do, for `tive block health` and `check`.
    async fn health(&self, wanted: Option<&str>, folder: Option<&str>) -> Answer {
        self.weigh().await;
        let state = self.lock();
        let one = wanted.map(|wanted| state.find(wanted, folder)).transpose()?;
        let mut all = Vec::new();
        for (id, plugin) in state.plugins.iter().filter(|(id, _)| one.as_ref().is_none_or(|one| one == *id)) {
            let mut wire = plugin.health.wire();
            wire["id"] = id.as_str().into();
            wire["runs"] = plugin.program.as_ref().map(|program| program.since.elapsed().as_secs()).into();
            wire["state"] = state.standing(id, plugin).into();
            let broken = plugin.manifest.as_ref().err().or(plugin.problem.as_ref()).cloned();
            let wrong = broken.into_iter().chain(plugin.complained.iter().cloned()).chain(plugin.health.complaints());
            wire["wrong"] = wrong.collect::<Vec<_>>().into();
            all.push(wire);
        }
        Ok(json!({"type": "plugin_health", "plugins": all}))
    }

    /// Opens each view of a plugin where nobody sees it, wide and narrow, and says what is wrong.
    async fn check(&self, plugin: &str, params: &Value, folder: &str) -> Answer {
        let id = self.lock().find(plugin, Some(folder))?;
        let manifest = self.lock().plugins.get(&id).ok_or("the plugin is not there any more")?.manifest.clone()?;
        if let Some(line) = manifest.line(None) {
            let mut health = self.health(Some(&id), Some(folder)).await?["plugins"][0].take();
            let told = match manifest.lacks() {
                Some(why) => json!({"view": "terminal", "wrong": why}),
                None => json!({"view": "terminal", "shows": format!("runs {}", line?)}),
            };
            health["views"] = json!([told]);
            return Ok(json!({"type": "plugin_check", "health": health}));
        }
        let (mut views, mut unseen) = (Vec::new(), BTreeSet::new());
        // One that others open needs to be told what it is to show.
        let kinds = manifest.views.iter().filter(|kind| !kind.hidden || !params.is_null());
        for (kind, wide) in kinds.flat_map(|kind| [(kind, true), (kind, false)]) {
            let start = Instant::now();
            let view =
                self.pose(&id, &kind.name, if params.is_null() { json!({}) } else { params.clone() }, folder, wide);
            let shown = match self.ensure(&id, "") {
                Err(why) => Err(why),
                Ok(_) => {
                    self.wake(&view);
                    loop {
                        tokio::time::sleep(Duration::from_millis(30)).await;
                        let state = self.lock();
                        let Some(one) = state.views.get(&view) else { break Err("it closed itself".to_owned()) };
                        if !one.tree.is_null() {
                            break Ok(one.tree.clone());
                        }
                        if let Some(why) = state.plugins.get(&id).and_then(|plugin| plugin.problem.clone()) {
                            break Err(why);
                        }
                        if start.elapsed() > Duration::from_secs(10) {
                            break Err("it showed nothing within 10 s".to_owned());
                        }
                    }
                }
            };
            self.unpose(&view);
            let mut told = json!({"view": kind.name, "wide": wide, "after": start.elapsed().as_millis() as u64});
            match shown {
                Ok(tree) => {
                    told["shows"] = parts::outline(&tree).into();
                    unseen.extend(parts::vanishing(&tree));
                }
                Err(why) => told["wrong"] = why.into(),
            }
            views.push(told);
        }
        let mut health = self.health(Some(&id), Some(folder)).await?["plugins"][0].take();
        for method in manifest.methods.iter().filter(|method| method.description.trim().is_empty()) {
            let why = format!("the method “{}” has no description, so no agent knows what it is for", method.name);
            health["wrong"].as_array_mut().into_iter().for_each(|wrong| wrong.push(why.clone().into()));
        }
        health["wrong"].as_array_mut().into_iter().for_each(|wrong| wrong.extend(unseen.iter().map(|why| json!(why))));
        health["views"] = views.into();
        Ok(json!({"type": "plugin_check", "health": health}))
    }

    /// A question to a program. It is started if need be.
    async fn question(&self, id: &str, method: &str, params: Value, patience: Duration) -> Answer {
        let run = self.ensure(id, "")?;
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
            // In the order in which they were said.
            "share" | "undo" | "redo" => {
                let answer = self.shares(id, method, &params);
                let mut said = json!({"jsonrpc": "2.0", "id": frame["id"]});
                match answer {
                    Ok(result) => said["result"] = result,
                    Err(why) if frame["id"].is_null() => self.object(id, format!("{method}: {why}")),
                    Err(why) => said["error"] = json!({"code": -32000, "message": why}),
                }
                if !frame["id"].is_null() {
                    self.lock().say(id, &said);
                }
            }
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
        let size = tree.to_string().len();
        if let Some(plugin) = self.lock().plugins.get_mut(id).filter(|_| tree.is_object()) {
            let since = plugin.program.as_ref().map(|program| program.since);
            plugin.health.drew(size, since);
        }
        if size > parts::LARGEST {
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
        let is_held = {
            let state = self.lock();
            if let Some(why) = may::refuses(state.may(id), method, &params, id) {
                return Err(why);
            }
            state.may(id).is_some()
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
            // Whatever `tive api` can do, about the same project.
            "tive" => {
                let name = text(&params, "method");
                if crate::cli::api::method(name).is_none() && name != "layout_op" {
                    return Err(format!("there is no method “{name}”; see: tive api"));
                }
                let mut command = params["params"].clone();
                if !command.is_object() {
                    command = json!({});
                }
                if is_held || command["cwd"].is_null() {
                    command["cwd"] = folder.into();
                }
                command["type"] = name.into();
                let mut answer = self.ask_hub(command).await?;
                if let Some(answer) = answer.as_object_mut() {
                    ["type", "id", "localId"].iter().for_each(|key| drop(answer.remove(*key)));
                }
                Ok(answer)
            }
            "follow" => {
                let is_first = {
                    let mut state = self.lock();
                    let is_first = !state
                        .plugins
                        .values()
                        .filter_map(|one| one.program.as_ref())
                        .any(|one| !one.follows.is_empty());
                    let program = state.plugins.get_mut(id).and_then(|plugin| plugin.program.as_mut());
                    program.into_iter().for_each(|program| {
                        program.follows.insert(folder.clone());
                    });
                    is_first
                };
                if is_first {
                    self.ask_hub(json!({"type": "events_follow", "what": {"all": true}})).await?;
                }
                Ok(json!({}))
            }
            "open_view" => {
                let plugin = wanted(&params, "plugin").unwrap_or(id);
                if self.lock().views.get(&view).is_some_and(|view| view.is_posing) {
                    let made = self.pose_for(&view, plugin, wanted(&params, "name"), params["params"].clone())?;
                    return Ok(json!({"view": made}));
                }
                let name = wanted(&params, "name");
                let made = self.open_any(plugin, name, params["params"].clone(), &folder, by.as_deref()).await?;
                // One that is to lie in another is not shown by itself.
                if params["show"] != false {
                    let at = wanted(&params, "show").unwrap_or("beside");
                    if !["beside", "float", "tab", "window"].contains(&at) {
                        return Err(format!("a view cannot be shown at “{at}”: beside, float, tab or window"));
                    }
                    let mut frame = json!({"type": "view_opened", "view": made["view"], "terminal": made["terminal"]});
                    {
                        let state = self.lock();
                        let plugin = state.views.get(text(&made, "view")).map(|view| view.plugin.clone());
                        if plugin.is_some_and(|plugin| self.waits(&state, &plugin)) {
                            frame["waits"] = WAITS.into();
                        }
                    }
                    (frame["from"], frame["at"]) = (view.into(), at.into());
                    to_lookers(frame)?;
                }
                Ok(made)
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
                let reaches = {
                    let state = self.lock();
                    let projects: Vec<_> = state.projects_of(id, &folder).into_iter().map(PathBuf::from).collect();
                    may::reaches(state.may(id), &path, &projects)
                };
                if !reaches {
                    return Err("it may not change that file: see “may” in tive block guide".into());
                }
                tokio::task::spawn_blocking(move || own::trash(&path)).await.map_err(|why| why.to_string())??;
                Ok(json!({}))
            }
            _ => Err(format!("Tive has no “{method}”")),
        }
    }

    /// Something happened to a block: told to those who asked for it, about their projects.
    fn happened(&self, event: &Value) {
        let mut state = self.lock();
        let folder = text(&event["block"], "folder").to_owned();
        let programs = state.plugins.iter().filter_map(|(id, plugin)| Some((id, plugin.program.as_ref()?)));
        let hears = programs.filter(|(_, program)| program.follows.contains(&folder)).map(|(id, _)| id.clone());
        for id in hears.collect::<Vec<_>>() {
            let about = json!({"event": event["event"], "block": event["block"], "at": event["at"], "project": folder});
            state.say(&id, &json!({"jsonrpc": "2.0", "method": "happened", "params": about}));
        }
    }

    // --- what views have in common ---

    /// A program shares something, or takes that back.
    fn shares(&self, id: &str, method: &str, params: &Value) -> Answer {
        let project = {
            let mut state = self.lock();
            let program = state.plugins.get_mut(id).and_then(|plugin| plugin.program.as_mut());
            program.into_iter().for_each(|program| program.shares += 1);
            let of_view = state.views.get(text(params, "view")).filter(|view| view.plugin == id);
            of_view.map(|view| view.folder.clone()).or_else(|| wanted(params, "project").map(str::to_owned))
        };
        let project = project.ok_or("say for which view or project")?;
        if method != "share" {
            return self.undo(id, &project, method == "redo").map(|_| json!({}));
        }
        let how = How {
            live: params["live"] == true,
            undo: params["undo"] != false,
            step: wanted(params, "step").map(str::to_owned),
        };
        self.share(id, &project, &params["set"], &how, true).map(|_| json!({}))
    }

    fn shelf<R>(&self, id: &str, project: &str, work: impl FnOnce(&mut Shelf) -> R) -> R {
        let mut state = self.lock();
        let shelf = state.shelves.entry((id.to_owned(), project.to_owned()));
        work(shelf.or_insert_with(|| Shelf::load(&self.data(id), project)))
    }

    /// New values by name. `own` if the program itself did that, which then knows of it.
    fn share(&self, id: &str, project: &str, set: &Value, how: &How, own: bool) -> Answer {
        let set = set.as_object().ok_or("`set` has to be an object with a value for each name")?;
        let told = self.shelf(id, project, |shelf| shelf.set(set, how))?;
        self.shared(id, project, &told, own, !how.live);
        Ok(Value::Object(told))
    }

    fn undo(&self, id: &str, project: &str, again: bool) -> Answer {
        let told = self.shelf(id, project, |shelf| shelf.undo(again))?;
        self.shared(id, project, &told, false, true);
        Ok(Value::Object(told))
    }

    /// Tells the program what is new, if it runs, and writes it down soon.
    fn shared(&self, id: &str, project: &str, told: &serde_json::Map<String, Value>, own: bool, keeps: bool) {
        if told.is_empty() {
            return;
        }
        if !own {
            let mut state = self.lock();
            let program = state.plugins.get(id).and_then(|plugin| plugin.program.as_ref());
            if let Some(heard) = program.filter(|program| program.knows.contains(project)).map(|one| one.shares) {
                let about = json!({"project": project, "set": told, "heard": heard});
                state.say(id, &json!({"jsonrpc": "2.0", "method": "shared", "params": about}));
            }
        }
        if !keeps || self.shelf(id, project, |shelf| std::mem::replace(&mut shelf.is_saving, true)) {
            return;
        }
        let (plugins, id, project) = (self.clone(), id.to_owned(), project.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            plugins.write_shelf(&id, &project);
        });
    }

    fn write_shelf(&self, id: &str, project: &str) {
        let body = self.shelf(id, project, |shelf| std::mem::take(&mut shelf.is_saving).then(|| shelf.body()));
        let Some(body) = body else { return };
        if let Err(error) = write_private(&shared::place(&self.data(id), project), &body) {
            log!("could not save what {id} shares: {error}");
        }
    }

    /// Before a program hears of a project for the first time: what is shared there.
    fn introduce(&self, id: &str, project: &str) {
        let all = self.shelf(id, project, |shelf| shelf.all());
        let mut state = self.lock();
        let Some(program) = state.plugins.get_mut(id).and_then(|plugin| plugin.program.as_mut()) else { return };
        if program.knows.insert(project.to_owned()) && !all.is_empty() {
            let about = json!({"project": project, "set": all, "heard": program.shares});
            state.say(id, &json!({"jsonrpc": "2.0", "method": "shared", "params": about}));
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

    /// Opens what a plugin has to show: a view, or its program in a terminal. Says which, by `view` or `terminal`.
    async fn open_any(
        &self,
        wanted: &str,
        name: Option<&str>,
        params: Value,
        folder: &str,
        by: Option<&str>,
    ) -> Answer {
        let (id, manifest) = {
            let state = self.lock();
            let id = state.find(wanted, Some(folder))?;
            let plugin = state.plugins.get(&id).ok_or("the plugin is not there any more")?;
            let manifest = plugin.manifest.clone()?;
            // A view waits until it may run. A command must not even start.
            if manifest.terminal.is_some() {
                match state.standing(&id, plugin) {
                    "on" => {}
                    "off" => return Err("the plugin is switched off".into()),
                    _ => return Err(WAITS.into()),
                }
            }
            (id, manifest)
        };
        let Some(line) = manifest.line(params["path"].as_str()) else {
            return self.open(&id, name, params, folder, by).map(|view| json!({"view": view}));
        };
        if let Some(why) = manifest.lacks() {
            return Err(why);
        }
        let kind = json!({"id": id, "icon": manifest.icon});
        let title = params["path"].as_str().and_then(|path| Path::new(path).file_name());
        let title = title.map_or_else(|| manifest.name.clone(), |name| name.to_string_lossy().into_owned());
        let command = json!({"type": "terminal_new", "cwd": folder, "run": line?, "name": title, "again": by.is_none(), "kind": kind});
        Ok(json!({"terminal": self.ask_hub(command).await?["terminal"]}))
    }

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
            .filter(|(_, view)| view.plugin == plugin && view.name == kind.name && view.folder == folder)
            .filter(|(_, view)| !view.is_posing);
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
        let params = if params.is_null() { json!({}) } else { params };
        let mut view = View::new(plugin, kind.name.clone(), params, folder, by);
        (view.title, view.icon) = (kind.title.clone(), kind.icon.clone());
        state.views.insert(id.clone(), view);
        let views = state.views_wire();
        drop(state);
        self.tell_all(views);
        self.save_views();
        // So that it is there by the time someone looks.
        self.wake(&id);
        Ok(id)
    }

    /// A view that is in no list, as if someone looked at it.
    fn pose(&self, plugin: &str, name: &str, params: Value, folder: &str, wide: bool) -> String {
        let id = format!("pose-{}", uuid::Uuid::new_v4().simple());
        let mut view = View::new(plugin.to_owned(), name.to_owned(), params, folder, None);
        view.is_posing = true;
        view.lookers.insert(SELF, Looker { wide });
        self.lock().views.insert(id.clone(), view);
        id
    }

    /// What one that poses opens is not there for anyone else either, and goes with it.
    fn pose_for(&self, id: &str, plugin: &str, name: Option<&str>, params: Value) -> Result<String, String> {
        let (plugin, name, folder, wide, first) = {
            let state = self.lock();
            let by = state.views.get(id).ok_or("it was closed")?;
            let first = by.poses_for.clone().unwrap_or_else(|| id.to_owned());
            if state.views.values().filter(|view| view.poses_for.as_ref() == Some(&first)).count() >= 20 {
                return Err("that are too many views at once".into());
            }
            let plugin = state.find(plugin, Some(&by.folder))?;
            let manifest = state.plugins[&plugin].manifest.clone()?;
            let kind = manifest.view(name).ok_or("it has no such view")?;
            (plugin, kind.name.clone(), by.folder.clone(), by.seen().1, first)
        };
        let params = if params.is_null() { json!({}) } else { params };
        let made = self.pose(&plugin, &name, params, &folder, wide);
        self.lock().views.get_mut(&made).into_iter().for_each(|view| view.poses_for = Some(first.clone()));
        self.wake(&made);
        Ok(made)
    }

    fn unpose(&self, id: &str) {
        let mut state = self.lock();
        let with =
            |(one, view): (&String, &View)| (one == id || view.poses_for.as_deref() == Some(id)).then(|| one.clone());
        for one in state.views.iter().filter_map(with).collect::<Vec<_>>() {
            let Some(view) = state.views.remove(&one) else { continue };
            state.say(&view.plugin, &json!({"jsonrpc": "2.0", "method": "close", "params": {"view": one}}));
        }
    }

    /// A picture of a view, or of what it would be if it was opened like this. An app draws it, from a
    /// view of its own, so that nothing changes for whoever looks at the one that is there.
    async fn picture(&self, command: &Value, folder: &str, by: Option<&str>) -> Answer {
        let host = command["host"].as_u64().ok_or("only the app on the computer can draw it, and it is not open")?;
        let id = {
            let mut state = self.lock();
            let given = wanted(command, "view").and_then(|id| state.views.get(id));
            let (plugin, name, params, kept) = match given {
                Some(view) => (view.plugin.clone(), view.name.clone(), view.params.clone(), view.kept.clone()),
                None => {
                    let plugin = state.find(text(command, "plugin"), Some(folder))?;
                    let manifest = state.plugins[&plugin].manifest.clone()?;
                    let kind = manifest.view(wanted(command, "name")).ok_or("it has no such view")?;
                    let params = command["params"].clone();
                    (plugin, kind.name.clone(), if params.is_null() { json!({}) } else { params }, Value::Null)
                }
            };
            let id = format!("pose-{}", uuid::Uuid::new_v4().simple());
            let mut view = View::new(plugin, name, params, folder, by);
            (view.kept, view.is_posing) = (kept, true);
            view.lookers.insert(SELF, Looker { wide: command["wide"] == true });
            state.views.insert(id.clone(), view);
            id
        };
        let plugin = self.lock().views[&id].plugin.clone();
        let made = match self.ensure(&plugin, "") {
            Err(why) => Err(why),
            Ok(_) => {
                self.wake(&id);
                let (send, answer) = oneshot::channel();
                self.lock().asked.insert(id.clone(), send);
                self.tell(
                    host,
                    json!({"type": "picture_ask", "ask": id, "view": id, "wide": command["wide"] == true,
                    "dark": command["dark"] == true, "width": command["width"], "height": command["height"]}),
                );
                let answer = tokio::time::timeout(Duration::from_secs(25), answer).await;
                answer.ok().and_then(Result::ok).ok_or_else(|| "the app did not draw it".to_owned())
            }
        };
        self.lock().asked.remove(&id);
        self.unpose(&id);
        let made = made?;
        match wanted(&made, "problem") {
            Some(why) => Err(why.to_owned()),
            None => Ok(json!({"type": "plugin_picture", "data": made["data"]})),
        }
    }

    /// Makes sure that the program runs and knows of this view.
    fn wake(&self, id: &str) {
        let about = self.lock().views.get(id).map(|view| (view.plugin.clone(), view.folder.clone()));
        let Some((plugin, folder)) = about else { return };
        let Ok(run) = self.ensure(&plugin, &folder) else { return };
        self.introduce(&plugin, &folder);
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
        state.closed.retain(|(at, ..)| at.elapsed() < crate::shells::undo_time());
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
        state.closed.retain(|(at, ..)| at.elapsed() < crate::shells::undo_time());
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
        let mut fresh = state.closed.iter().rev().filter(|(at, ..)| at.elapsed() < crate::shells::undo_time());
        let last = fresh.find(|(.., view)| Path::new(&view.folder) == folder);
        last.map(|(_, id, view)| (id.clone(), view.title.clone()))
    }

    /// Whether the user has yet to allow it.
    fn waits(&self, state: &State, id: &str) -> bool {
        state.plugins.get(id).is_some_and(|plugin| state.standing(id, plugin) == "new")
    }

    /// What it shows, in words.
    pub fn outline(&self, id: &str) -> Option<String> {
        let state = self.lock();
        let view = state.views.get(id)?;
        let problem = state.plugins.get(&view.plugin).and_then(|plugin| plugin.problem.clone());
        Some(match problem {
            Some(why) => format!("{} does not run:\n{why}", view.title),
            None if self.waits(&state, &view.plugin) => format!("{} shows nothing: {WAITS}", view.title),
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
            let mine = state.views.iter().filter(|(_, view)| view.plugin == id && !view.is_posing);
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
        self.ensure(id, folder)?;
        self.introduce(id, folder);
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
            Some(with @ ("choose" | "browser" | "system")) => Some(with.to_owned()),
            Some(with) => Some(self.lock().find(with, folder)?),
            None => chosen.filter(|id| Some(&**id) != except || is_folder),
        };
        // Another program is started by the user alone: in the app, or by a click in our own Files.
        let is_told = asked["show"] == true || except.is_some_and(|plugin| plugin != "files");
        let may = !is_told && !is_folder && !tive_core::kind::is_run(&name);
        let with = with.filter(|with| with != "system" || may);
        let mut frame = json!({"path": place, "with": with.as_deref().unwrap_or("tive"), "choices": others});
        if let Some(with) = with.filter(|with| with != "choose" && !ELSEWHERE.contains(&&**with)) {
            let name = {
                let state = self.lock();
                let manifest = state.plugins.get(&with).and_then(|plugin| plugin.manifest.as_ref().ok());
                // One made for files, if there is one.
                manifest.and_then(|manifest| manifest.view(Some("file")).map(|view| view.name.clone()))
            };
            let here = folder.unwrap_or_default();
            let made = self.open_any(&with, name.as_deref(), json!({"path": place}), here, by).await?;
            (frame["view"], frame["terminal"]) = (made["view"].clone(), made["terminal"].clone());
        }
        Ok(frame)
    }

    // --- blocks of others ---

    /// What there is to get: ours, and what is in the lists of the user.
    fn gallery(&self) -> Value {
        let folder = self.folder();
        let mut all = kit::all(&folder);
        let state = self.lock();
        let ours: BTreeSet<_> = all.iter().map(|one| text(one, "id").to_owned()).collect();
        all.extend(state.listed.iter().filter(|one| !ours.contains(&one.id)).map(|one| {
            json!({"id": one.id, "name": one.name, "description": one.description, "icon": one.icon, "by": one.by,
                "version": one.version, "from": one.address.says(), "there": folder.join(&one.id).exists()})
        }));
        json!({"type": "plugin_gallery", "plugins": all, "lists": state.settings.lists})
    }

    /// Reads the lists, and asks where blocks came from whether there is something newer.
    async fn look_around(&self) {
        let (lists, got): (Vec<_>, Vec<_>) = {
            let mut state = self.lock();
            state.looked = Some(Instant::now());
            let folder = |(id, plugin): (&String, &Plugin)| {
                let place = plugin.folder.clone().filter(|_| plugin.place == Place::User)?;
                Some((id.clone(), place))
            };
            (state.settings.lists.clone(), state.plugins.iter().filter_map(folder).collect())
        };
        let mut listed: Vec<Entry> = Vec::new();
        for list in &lists {
            match read_list(list).await {
                Ok(all) => listed.extend(all),
                Err(why) => eprintln!("[plugins] {list}: {why}"),
            }
        }
        // Who comes first has the name.
        let mut seen = BTreeSet::new();
        listed.retain(|one| seen.insert(one.id.clone()));
        let pinned: HashMap<_, _> = listed.iter().map(|one| (one.id.clone(), one.clone())).collect();
        let asked = got.into_iter().filter_map(|(id, place)| {
            let source = gallery::source(&place).filter(|source| source.address.is_git())?;
            let list = pinned.get(&id).filter(|one| one.address.from == source.address.from).cloned();
            Some(tokio::task::spawn_blocking(move || {
                let newest = match list {
                    Some(list) => list.commit,
                    None => source.address.newest().ok()?,
                };
                (!newest.eq_ignore_ascii_case(&source.commit)).then_some(id)
            }))
        });
        let mut newer = BTreeSet::new();
        for one in asked.collect::<Vec<_>>() {
            newer.extend(one.await.ok().flatten());
        }
        let is_news = {
            let mut state = self.lock();
            if !listed.is_empty() || lists.is_empty() {
                state.listed = listed;
            }
            std::mem::replace(&mut state.newer, newer) != state.newer
        };
        if is_news {
            self.tell_all(self.wire());
        }
    }

    /// Something new lies among the blocks. Whatever was allowed under that name was another one.
    async fn arrived(&self, id: &str, is_allowed: bool) {
        {
            let mut state = self.lock();
            state.settings.allowed.remove(id);
            state.settings.granted.remove(id);
        }
        let plugins = self.clone();
        tokio::task::spawn_blocking(move || plugins.scan()).await.ok();
        if is_allowed {
            // A user who asks for one of ours has decided.
            let place = self.folder().join(id);
            self.lock().allow(id, place, None);
        }
        self.save_settings();
        self.tell_all(self.wire());
    }

    /// Other files are in its place now. One that is held to what the user agreed to goes on, as it can do
    /// no more than before; one that can do everything has to be allowed again.
    async fn replaced(&self, id: &str, is_ours: bool) {
        let plugins = self.clone();
        tokio::task::spawn_blocking(move || plugins.scan()).await.ok();
        {
            let mut state = self.lock();
            let is_held = may::is_held() && state.may(id).is_some();
            if !is_ours && !is_held {
                state.settings.allowed.remove(id);
                state.settings.granted.remove(id);
                state.plugins.get_mut(id).into_iter().for_each(Plugin::stop);
            }
        }
        self.save_settings();
        self.tell_all(self.wire());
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
            "plugins"
                | "plugin_call"
                | "plugin_set"
                | "plugin_log"
                | "view_open"
                | "open_file"
                | "plugin_shared"
                | "plugin_picture"
                | "plugin_check"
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
                self.lock().settings.granted.remove(&plugin);
                self.save_settings();
                self.scan();
                Ok(self.wire())
            }
            "plugin_get" => {
                let (id, blocks) = (wanted_plugin.clone(), self.folder());
                let entry = self.lock().listed.iter().find(|one| one.id == id).cloned();
                // An agent may get it, but only the user allows it, in the app.
                let is_allowed = kit::fresh(&id).is_some() && command["asks"] != true;
                let got = blocking(move || {
                    let got = match (kit::fresh(&id), entry) {
                        (Some(got), _) => got?,
                        (None, Some(entry)) => gallery::get(&entry.address, Some(&entry.commit))?,
                        _ => anyhow::bail!("there is no such block to get"),
                    };
                    gallery::install(&got, &blocks, Some(&id)).map(|id| (id, got.manifest.clone()))
                });
                let (id, _) = got.await?;
                self.arrived(&id, is_allowed).await;
                Ok(self.wire())
            }
            // From an address. It lies there until the user has read what it may do.
            "plugin_add" => {
                let (from, path, name, blocks) = (of("from"), of("path"), of("as"), self.folder());
                let got = blocking(move || {
                    let mut address = Address::parse(&from)?;
                    if !path.is_empty() {
                        address.path = path;
                    }
                    let got = gallery::get(&address, None)?;
                    let id = gallery::install(&got, &blocks, Some(&*name).filter(|name| !name.is_empty()))?;
                    Ok((id, got.manifest.clone()))
                });
                let (id, manifest) = got.await?;
                self.arrived(&id, false).await;
                Ok(json!({"type": "plugin_added", "plugin": id, "name": manifest.name, "asks": manifest.asks()}))
            }
            "plugin_update" => {
                let id = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let (blocks, anyway, name) = (self.folder(), command["anyway"] == true, id.clone());
                let entry = self.lock().listed.iter().find(|one| one.id == id).cloned();
                let done = blocking(move || {
                    let place = blocks.join(&name);
                    let source = gallery::source(&place);
                    let is_ours = source.as_ref().is_none_or(|source| source.address.from == gallery::OURS);
                    let got = match (kit::fresh(&name).filter(|_| is_ours), &source) {
                        (Some(got), _) => got?,
                        (None, Some(source)) => {
                            // Got from a list, it stays with what the list has looked at.
                            let entry = entry.filter(|entry| entry.address.from == source.address.from);
                            gallery::get(&source.address, entry.as_ref().map(|entry| &*entry.commit))?
                        }
                        (None, None) => anyhow::bail!("it was made here, so there is nothing newer of it"),
                    };
                    let mine = source.as_ref().map(|source| gallery::changed(&place, source));
                    if !anyway {
                        match mine.as_deref() {
                            Some([]) => {}
                            Some(files) => anyhow::bail!("{} was changed here, and would be lost", files.join(", ")),
                            None => anyhow::bail!("it may have been changed here, and that would be lost"),
                        }
                    }
                    if source.is_some_and(|source| source.files == got.source.files) {
                        // Something else was changed there. It is not to be asked about again.
                        gallery::write_source(&place, &got.source)?;
                        return Ok((false, is_ours));
                    }
                    gallery::replace(&got, &blocks, &name).map(|()| (true, is_ours))
                });
                let (is_new, is_ours) = done.await?;
                self.lock().newer.remove(&id);
                if is_new {
                    self.replaced(&id, is_ours).await;
                }
                Ok(json!({"type": "plugin_updated", "plugin": id, "new": is_new}))
            }
            "plugin_back" => {
                let id = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let (blocks, name) = (self.folder(), id.clone());
                blocking(move || gallery::go_back(&blocks, &name)).await?;
                self.replaced(&id, false).await;
                Ok(json!({"type": "plugin_updated", "plugin": id, "new": true}))
            }
            "plugin_pack" => {
                let id = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let place = self.lock().plugins.get(&id).and_then(|plugin| plugin.folder.clone());
                let place = place.ok_or("it is part of Tive, so everybody has it")?;
                let to = match wanted(&command, "to") {
                    Some(to) => crate::media::place(to).map_err(|why| why.to_string())?,
                    None => std::env::home_dir().ok_or("there is no home folder")?.join("Downloads"),
                };
                let name = id.split('@').next().unwrap_or(&id).to_owned();
                let file = blocking(move || gallery::pack(&place, &name, &to)).await?;
                Ok(json!({"type": "plugin_packed", "plugin": id, "path": file}))
            }
            "plugin_list" => {
                let (add, remove) = (of("add"), of("remove"));
                if !add.is_empty() {
                    let list = read_list(&add).await?;
                    let mut state = self.lock();
                    if !state.settings.lists.contains(&add) {
                        state.settings.lists.push(add);
                    }
                    let known: BTreeSet<_> = state.listed.iter().map(|one| one.id.clone()).collect();
                    state.listed.extend(list.into_iter().filter(|one| !known.contains(&one.id)));
                }
                if !remove.is_empty() {
                    self.lock().settings.lists.retain(|list| *list != remove);
                    self.look_around().await;
                }
                self.save_settings();
                Ok(self.gallery())
            }
            "plugin_new" => {
                let folder = match (command["project"] == true, &folder) {
                    (true, Some(folder)) if is_trusted => Path::new(folder).join(".tive/plugins"),
                    (true, _) => return Err("the project is not trusted yet".into()),
                    _ => self.folder(),
                };
                let made = match wanted(&command, "terminal") {
                    Some(line) => kit::new_terminal(&folder, &of("name"), line, &of("icon")),
                    None => kit::new(&folder, &of("name"), command["python"] == true, &self.kit()),
                };
                let made = made.map_err(|why| why.to_string())?;
                self.know_project(&here);
                self.scan();
                Ok(
                    json!({"type": "plugin_made", "folder": made, "plugin": made.file_name().map(|id| id.to_string_lossy())}),
                )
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
            "plugin_gallery" => {
                let is_due = self.lock().looked.is_none_or(|looked| looked.elapsed() > LOOK_AGAIN);
                if command["now"] == true {
                    self.look_around().await;
                } else if command["look"] == true && is_due {
                    // That takes as long as the network does. What is known is shown meanwhile.
                    let plugins = self.clone();
                    tokio::spawn(async move {
                        plugins.look_around().await;
                        plugins.tell(conn, plugins.gallery());
                    });
                }
                Ok(self.gallery())
            }
            "plugin_shared" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let (values, steps) = self.shelf(&plugin, &here, |shelf| (shelf.all(), shelf.steps()));
                let values = match wanted(&command, "name") {
                    Some(name) => json!({name: values.get(name)}),
                    None => Value::Object(values),
                };
                Ok(json!({"type": "plugin_shared", "values": values, "undo": steps.0, "redo": steps.1}))
            }
            "plugin_share" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let how = How { live: command["live"] == true, undo: true, step: None };
                let set = self.share(&plugin, &here, &command["set"], &how, false)?;
                Ok(json!({"type": "plugin_shared", "values": set}))
            }
            "plugin_health" => self.health(wanted(&command, "plugin"), folder.as_deref()).await,
            "plugin_check" => self.check(&wanted_plugin, &command["params"], &here).await,
            "plugin_picture" => self.picture(&command, &here, by.as_deref()).await,
            "picture_answer" => {
                if let Some(asked) = self.lock().asked.remove(text(&command, "ask")) {
                    asked.send(command).ok();
                }
                Ok(Value::Null)
            }
            "plugin_undo" => {
                let plugin = self.lock().find(&wanted_plugin, folder.as_deref())?;
                let set = self.undo(&plugin, &here, command["redo"] == true)?;
                Ok(json!({"type": "plugin_shared", "values": set}))
            }
            // The user, in the view they look at.
            "view_undo" => {
                let of_view = self.lock().views.get(&view).map(|view| (view.plugin.clone(), view.folder.clone()));
                let (plugin, project) = of_view.ok_or("it was closed")?;
                self.undo(&plugin, &project, command["redo"] == true).map(|_| Value::Null)
            }
            "opener_set" => {
                let (kind, with) = (of("ext").trim_start_matches('.').to_lowercase(), of("plugin"));
                if with == "system" && tive_core::kind::is_run(&format!("a.{kind}")) {
                    return Err(format!("a .{kind} is run when it is opened, so it is never done by itself"));
                }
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
                let made = self.open_any(&wanted_plugin, name, command["params"].clone(), &here, by.as_deref()).await?;
                let mut frame = json!({"type": "view_opened", "view": made["view"], "terminal": made["terminal"]});
                {
                    let state = self.lock();
                    let plugin = state.views.get(text(&made, "view")).map(|view| view.plugin.clone());
                    if plugin.is_some_and(|plugin| self.waits(&state, &plugin)) {
                        frame["waits"] = WAITS.into();
                    }
                }
                // One that an agent opens is shown where the user is.
                if command["show"] == true {
                    if let Some(view) = self.lock().views.get_mut(text(&made, "view")) {
                        view.is_told = by.is_some();
                    }
                    self.tell_all(self.views());
                    (frame["sid"], frame["show"]) = (json!(by), true.into());
                    self.tell_all(frame.clone());
                }
                Ok(frame)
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
                state.plugins.get_mut(&plugin).into_iter().for_each(|plugin| plugin.health.used());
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
                Some(folder) => {
                    let shown = serde_json::from_value(command["may"].clone()).unwrap_or_default();
                    state.allow(id, folder, shown);
                }
                None => {
                    state.settings.allowed.remove(id);
                    state.settings.granted.remove(id);
                }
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
            self.ensure(id, "").ok();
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
