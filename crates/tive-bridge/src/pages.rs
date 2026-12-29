//! A browser that belongs to the bridge, as terminals do: pages go on without an
//! app, look the same on every device, and agents can use them. It is one that
//! is installed anyway and speaks the protocol of Chrome's developer tools,
//! started without a window and with a profile of its own.
//!
//! Whoever looks at a page gets pictures of it (`page_picture`) as it changes,
//! the next once the last has arrived (`page_got`), and sends back what a mouse,
//! a finger or a keyboard does (`page_input`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::hub::{Hub, Msg};

/// What the scripts for agents share; the Mac app has the same.
const TOOLS: &str = include_str!("../../tive-desktop/src/agents.js");
/// Keeps what a page says and loads, and points at things on it.
const WATCH: &str = include_str!("../../tive-desktop/src/watch.js");
const PICK: &str = include_str!("../../tive-desktop/src/pick.js");
/// How long a page may take to load before we say how far it is.
const PATIENCE: Duration = Duration::from_secs(15);
const STEP: Duration = Duration::from_millis(150);
const ANSWERS: Duration = Duration::from_secs(20);
/// How long the browser may take to close.
const ENDS: Duration = Duration::from_secs(5);
/// A page stands still while it waits for the user.
const ASKS: Duration = Duration::from_secs(60);
/// Pictures are not worth more than this on any screen.
const LARGEST: f64 = 2600.;

type Answer = Result<Value, String>;

/// Browsers that will do, best first.
fn programs() -> Vec<PathBuf> {
    if let Some(wanted) = std::env::var_os("TIVE_BROWSER") {
        return vec![wanted.into()];
    }
    #[cfg(target_os = "macos")]
    {
        let names = ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"];
        names.iter().map(|name| format!("/Applications/{name}.app/Contents/MacOS/{name}").into()).collect()
    }
    #[cfg(windows)]
    {
        let folders = ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"];
        let folders: Vec<_> = folders.iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
        let names = [
            r"Microsoft\Edge\Application\msedge.exe",
            r"Google\Chrome\Application\chrome.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ];
        names.iter().flat_map(|name| folders.iter().map(move |folder| folder.join(name))).collect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let names = [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "brave-browser",
        ];
        let folders: Vec<_> = std::env::split_paths(&path).collect();
        names.iter().flat_map(|name| folders.iter().map(move |folder| folder.join(name))).collect()
    }
}

/// The way to a running browser.
#[derive(Clone)]
struct Tools {
    out: UnboundedSender<String>,
    last: Arc<AtomicU64>,
    waiting: Arc<Mutex<HashMap<u64, oneshot::Sender<Answer>>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Tools {
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> u64 {
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let mut call = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            call["sessionId"] = session.into();
        }
        self.out.send(call.to_string()).ok();
        id
    }

    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let (send, answer) = oneshot::channel();
        let id = {
            // Known before it is asked, as the answer can be very quick.
            let mut waiting = locked(&self.waiting);
            let id = self.send(session, method, params);
            waiting.insert(id, send);
            id
        };
        match tokio::time::timeout(ANSWERS, answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err("the browser went away".into()),
            Err(_) => {
                locked(&self.waiting).remove(&id);
                Err("the browser does not answer".into())
            }
        }
    }

    /// Takes what the browser says; events go on to `events`.
    fn heard(&self, text: &str, events: &UnboundedSender<Value>) {
        let Ok(mut frame) = serde_json::from_str::<Value>(text) else { return };
        let Some(id) = frame["id"].as_u64() else {
            events.send(frame).ok();
            return;
        };
        if let Some(waits) = locked(&self.waiting).remove(&id) {
            let answer = match frame["error"]["message"].as_str() {
                Some(why) => Err(why.to_owned()),
                None => Ok(frame["result"].take()),
            };
            waits.send(answer).ok();
        }
    }
}

/// Starts it. The first that exists and comes up is taken.
async fn start(profile: &Path, events: UnboundedSender<Value>) -> Result<(Tools, tokio::process::Child), String> {
    crate::config::private_folder(profile).map_err(|error| error.to_string())?;
    let mut why = "Tive needs Chrome, Edge, Brave or Chromium for this, and found none".to_owned();
    for program in programs().into_iter().filter(|program| program.is_file()) {
        let mut command = tokio::process::Command::new(&program);
        command
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-sync", "--mute-audio"])
            .args(["--disable-background-networking", "--disable-component-update", "--password-store=basic"])
            // It must not be told to be automated, or many sites turn it away.
            .args(["--disable-blink-features=AutomationControlled", "--use-mock-keychain", "--hide-scrollbars"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        match connect(command, profile, events.clone()).await {
            Ok(running) => return Ok(running),
            Err(error) => why = format!("{} did not start: {error}", program.display()),
        }
    }
    Err(why)
}

/// By two pipes, which nobody else can reach.
#[cfg(unix)]
async fn connect(
    mut command: tokio::process::Command,
    _: &Path,
    events: UnboundedSender<Value>,
) -> Result<(Tools, tokio::process::Child), String> {
    use std::os::fd::{AsRawFd as _, OwnedFd};
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
    let failed = |error: std::io::Error| error.to_string();
    let (theirs_in, ours_out) = std::io::pipe().map_err(failed)?;
    let (ours_in, theirs_out) = std::io::pipe().map_err(failed)?;
    let (reads, writes) = (theirs_in.as_raw_fd(), theirs_out.as_raw_fd());
    command.arg("--remote-debugging-pipe").arg("about:blank");
    // SAFETY: Only calls that may be made between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // Out of the way first, as one could be the place of the other.
            let (reads, writes) = (libc::fcntl(reads, libc::F_DUPFD, 10), libc::fcntl(writes, libc::F_DUPFD, 10));
            if reads < 0 || writes < 0 || libc::dup2(reads, 3) < 0 || libc::dup2(writes, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(reads);
            libc::close(writes);
            Ok(())
        });
    }
    let child = command.spawn().map_err(failed)?;
    drop((theirs_in, theirs_out));
    let mut writer = tokio::net::unix::pipe::Sender::from_owned_fd(OwnedFd::from(ours_out)).map_err(failed)?;
    let reader = tokio::net::unix::pipe::Receiver::from_owned_fd(OwnedFd::from(ours_in)).map_err(failed)?;
    let (out, mut outgoing) = unbounded_channel::<String>();
    let tools = Tools { out, last: Arc::default(), waiting: Arc::default() };
    tokio::spawn(async move {
        while let Some(mut text) = outgoing.recv().await {
            text.push('\0');
            if writer.write_all(text.as_bytes()).await.is_err() {
                break;
            }
        }
    });
    let hears = tools.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        let mut part = Vec::new();
        while reader.read_until(0, &mut part).await.is_ok_and(|count| count > 0) {
            part.pop();
            hears.heard(&String::from_utf8_lossy(&part), &events);
            part.clear();
        }
        ended(&hears, &events);
    });
    tools.call(None, "Browser.getVersion", json!({})).await?;
    Ok((tools, child))
}

/// By a port of this machine, which it writes down in its profile.
#[cfg(not(unix))]
async fn connect(
    mut command: tokio::process::Command,
    profile: &Path,
    events: UnboundedSender<Value>,
) -> Result<(Tools, tokio::process::Child), String> {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    let place = profile.join("DevToolsActivePort");
    std::fs::remove_file(&place).ok();
    command.arg("--remote-debugging-port=0").arg("about:blank");
    let child = command.spawn().map_err(|error| error.to_string())?;
    let mut said = String::new();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        said = std::fs::read_to_string(&place).unwrap_or_default();
        if said.lines().count() >= 2 {
            break;
        }
    }
    let mut lines = said.lines();
    let (Some(port), Some(path)) = (lines.next(), lines.next()) else { return Err("it says no port".into()) };
    let stream = tokio::net::TcpStream::connect(format!("127.0.0.1:{port}")).await.map_err(|e| e.to_string())?;
    let url = format!("ws://127.0.0.1:{port}{path}");
    let (socket, _) = tokio_tungstenite::client_async(url, stream).await.map_err(|error| error.to_string())?;
    let (mut writer, mut reader) = socket.split();
    let (out, mut outgoing) = unbounded_channel::<String>();
    let tools = Tools { out, last: Arc::default(), waiting: Arc::default() };
    tokio::spawn(async move {
        while let Some(text) = outgoing.recv().await {
            if writer.send(Message::text(text)).await.is_err() {
                break;
            }
        }
    });
    let hears = tools.clone();
    tokio::spawn(async move {
        while let Some(Ok(message)) = reader.next().await {
            if let Ok(text) = message.to_text() {
                hears.heard(text, &events);
            }
        }
        ended(&hears, &events);
    });
    Ok((tools, child))
}

fn ended(tools: &Tools, events: &UnboundedSender<Value>) {
    locked(&tools.waiting).clear();
    events.send(json!({"method": "gone"})).ok();
}

struct Viewer {
    /// It can show what a page asks, and answer.
    answers: bool,
    /// It has not said that the last picture arrived.
    behind: bool,
}

struct Page {
    folder: String,
    /// The chat whose agent opened it.
    by: Option<String>,
    target: String,
    session: String,
    frame: String,
    address: String,
    title: String,
    loading: bool,
    problem: Option<String>,
    can: (bool, bool),
    viewers: HashMap<u64, Viewer>,
    /// The number of a picture that the browser waits to hear about.
    shown: Option<Value>,
    /// It waits for an answer of the user.
    is_asking: bool,
}

#[derive(Default)]
struct State {
    tools: Option<Tools>,
    /// Ends with it.
    child: Option<tokio::process::Child>,
    pages: HashMap<String, Page>,
    /// In the order they were opened.
    order: Vec<String>,
}

/// One browser with its pages.
#[derive(Clone)]
struct Profile {
    state: Arc<Mutex<State>>,
    /// Only one starts it.
    starting: Arc<tokio::sync::Mutex<()>>,
    profile: PathBuf,
    /// All there are, as they are told together.
    all: All,
    hub: Hub,
}

type All = Arc<Mutex<Vec<Profile>>>;

fn wire(all: &All) -> Value {
    // Not while the list is held, as each may be telling of itself.
    let all = locked(all).clone();
    json!({"type": "pages", "pages": all.iter().flat_map(Profile::pages).collect::<Vec<_>>()})
}

/// All pages. The first profile is for all projects; those that want sign-ins of
/// their own have one each, which is a browser of its own.
pub struct Pages {
    all: All,
    /// Which projects do.
    own: HashMap<String, PathBuf>,
    state_dir: PathBuf,
    hub: Hub,
}

impl Pages {
    pub fn new(state_dir: &Path, hub: Hub) -> Self {
        let all = All::default();
        locked(&all).push(Profile::new(state_dir.join("browser"), all.clone(), hub.clone()));
        let own = std::fs::read(state_dir.join("own-logins.json")).ok();
        let own = own.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { all, own, state_dir: state_dir.to_owned(), hub }
    }

    /// Those there are, for whoever lists them.
    pub fn wire(&self) -> Value {
        wire(&self.all)
    }

    pub fn has(&self, id: &str) -> bool {
        locked(&self.all).iter().any(|profile| profile.has(id))
    }

    /// Stops sending pictures to someone who is gone.
    pub fn disconnected(&self, conn: u64) {
        let all = locked(&self.all).clone();
        all.iter().for_each(|profile| profile.disconnected(conn));
    }

    pub fn ask(&self, ask: Ask) {
        let page = text_of(&ask.command, "page");
        let has_it = locked(&self.all).iter().find(|profile| profile.has(page)).cloned();
        has_it.unwrap_or_else(|| self.of(ask.folder.as_deref().unwrap_or_default())).ask(ask);
    }

    /// The profile that pages of a project get.
    fn of(&self, folder: &str) -> Profile {
        let mut all = locked(&self.all);
        let Some(place) = self.own.get(folder) else { return all[0].clone() };
        if let Some(known) = all.iter().find(|profile| profile.profile == *place) {
            return known.clone();
        }
        let new = Profile::new(place.clone(), self.all.clone(), self.hub.clone());
        all.push(new.clone());
        new
    }

    /// Gives a project sign-ins of its own, or those of all. Its pages close, as they belong to
    /// the others. What it had of its own is kept for the next time.
    pub fn set_own(&mut self, folder: &str, own: bool) {
        if self.own.contains_key(folder) == own {
            return;
        }
        let before = self.of(folder);
        let pages = before.pages();
        for page in pages.iter().filter(|page| text_of(page, "folder") == folder) {
            before.close(text_of(page, "id")).ok();
        }
        if own {
            use sha2::Digest as _;
            let name: String = sha2::Sha256::digest(folder).iter().take(12).map(|byte| format!("{byte:02x}")).collect();
            self.own.insert(folder.to_owned(), self.state_dir.join("browser-own").join(name));
        } else {
            self.own.remove(folder);
        }
        let known = serde_json::to_vec(&self.own).unwrap_or_default();
        if let Err(why) = crate::config::write_private(&self.state_dir.join("own-logins.json"), &known) {
            crate::log!("could not keep which projects have sign-ins of their own: {why}");
        }
    }
}

/// What an agent or an app asks for.
pub struct Ask {
    pub conn: u64,
    pub folder: Option<String>,
    pub by: Option<String>,
    pub command: Value,
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl Profile {
    fn new(profile: PathBuf, all: All, hub: Hub) -> Self {
        Self { state: Arc::default(), starting: Arc::default(), profile, all, hub }
    }

    fn pages(&self) -> Vec<Value> {
        let state = locked(&self.state);
        let pages = state.order.iter().filter_map(|id| Some((id, state.pages.get(id)?)));
        let pages = pages.map(|(id, page)| {
            json!({"id": id, "folder": page.folder, "by": page.by, "address": page.address, "title": page.title,
                "loading": page.loading, "problem": page.problem, "back": page.can.0, "forward": page.can.1})
        });
        pages.collect()
    }

    fn has(&self, id: &str) -> bool {
        locked(&self.state).pages.contains_key(id)
    }

    fn changed(&self) {
        self.hub.send(Msg::Tell(wire(&self.all)));
    }

    /// Stops sending pictures to someone who is gone.
    fn disconnected(&self, conn: u64) {
        let ids = locked(&self.state).order.clone();
        ids.iter().for_each(|id| self.leave(id, conn));
    }

    fn ask(&self, ask: Ask) {
        let id = text_of(&ask.command, "page");
        match text_of(&ask.command, "type") {
            // At once, as a press and a release must not change places.
            "page_input" => {
                if let Ok((tools, session)) = self.session(id) {
                    input(&tools, &session, &ask.command);
                }
                return;
            }
            "page_answer" => {
                if let Ok((_, session)) = self.session(id) {
                    self.answer(&session, ask.command["yes"] == true);
                }
                return;
            }
            "page_got" => return self.got(id, ask.conn),
            "page_leave" => return self.leave(id, ask.conn),
            _ => {}
        }
        let pages = self.clone();
        tokio::spawn(async move {
            let (conn, id, is_agent) = (ask.conn, ask.command["id"].clone(), ask.command["type"] == "browser");
            let kind = text_of(&ask.command, "type").to_owned();
            let answer = if is_agent { pages.act(ask).await } else { pages.serve(ask).await };
            let frame = match (answer, is_agent) {
                (Ok(answer), true) => json!({"type": "browser_answer", "id": id, "answer": answer}),
                (Err(why), true) => json!({"type": "browser_answer", "id": id, "error": why}),
                (Ok(answer), false) if answer.is_null() => return,
                (Ok(answer), false) => json!({"type": format!("{kind}ed"), "id": id, "page": answer}),
                (Err(why), false) => json!({"type": "error", "cmd": kind, "id": id, "message": why}),
            };
            pages.hub.send(Msg::Reply { conn, frame });
        });
    }

    async fn tools(&self) -> Result<Tools, String> {
        let _only = self.starting.lock().await;
        if let Some(tools) = locked(&self.state).tools.clone() {
            return Ok(tools);
        }
        let (events, heard) = unbounded_channel();
        let (tools, child) = start(&self.profile, events).await?;
        tools.call(None, "Target.setDiscoverTargets", json!({"discover": true})).await?;
        downloads(&tools, false);
        let mut state = locked(&self.state);
        (state.tools, state.child) = (Some(tools.clone()), Some(child));
        tokio::spawn(self.clone().listen(heard, tools.clone()));
        Ok(tools)
    }

    async fn listen(self, mut heard: UnboundedReceiver<Value>, tools: Tools) {
        while let Some(event) = heard.recv().await {
            let params = &event["params"];
            match text_of(&event, "method") {
                "gone" => {
                    let mut state = locked(&self.state);
                    // Another one may have been started since.
                    let is_it = state.tools.as_ref().is_some_and(|now| Arc::ptr_eq(&now.waiting, &tools.waiting));
                    if is_it {
                        *state = State::default();
                    }
                    drop(state);
                    if is_it {
                        self.changed();
                    }
                    return;
                }
                "Target.targetInfoChanged" => {
                    let info = &params["targetInfo"];
                    self.change(
                        |page| page.target == text_of(info, "targetId"),
                        |page| {
                            page.title = text_of(info, "title").to_owned();
                            if page.problem.is_none() {
                                page.address = text_of(info, "url").to_owned();
                            }
                        },
                    );
                }
                // One that a page opened stands beside it.
                "Target.targetCreated" => {
                    let info = &params["targetInfo"];
                    let opener = text_of(info, "openerId").to_owned();
                    let from = locked(&self.state)
                        .pages
                        .values()
                        .find(|page| page.target == opener)
                        .map(|page| (page.folder.clone(), page.by.clone()));
                    if let (Some((folder, by)), "page") = (from, text_of(info, "type")) {
                        let (pages, target) = (self.clone(), text_of(info, "targetId").to_owned());
                        tokio::spawn(async move { pages.adopt(target, folder, by).await });
                    }
                }
                "Browser.downloadWillBegin" => {
                    let name = text_of(params, "suggestedFilename").to_owned();
                    let frame = json!({"type": "toast", "text": format!("Saving {name} to Downloads")});
                    let viewers: Vec<_> =
                        locked(&self.state).pages.values().flat_map(|page| page.viewers.keys().copied()).collect();
                    viewers.into_iter().for_each(|conn| self.hub.send(Msg::Reply { conn, frame: frame.clone() }));
                }
                "Target.targetDestroyed" => self.forget(|page| page.target == text_of(params, "targetId")),
                method => self.page_event(text_of(&event, "sessionId"), method, params),
            }
        }
    }

    fn page_event(&self, session: &str, method: &str, params: &Value) {
        let is_it = |page: &Page| page.session == session;
        match method {
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                let is_whole = |page: &Page| is_it(page) && page.frame == text_of(params, "frameId");
                if method == "Page.frameStartedLoading" {
                    return self.change(is_whole, |page| page.loading = true);
                }
                if locked(&self.state).pages.values().any(is_whole) {
                    let (pages, session) = (self.clone(), session.to_owned());
                    tokio::spawn(async move { pages.arrived(&session).await });
                }
            }
            "Page.javascriptDialogOpening" => {
                let Some(tools) = locked(&self.state).tools.clone() else { return };
                let goes_on = matches!(text_of(params, "type"), "alert" | "beforeunload");
                // Whoever looks at it is asked, and nothing is a no as well.
                if text_of(params, "type") == "confirm" && self.asks(session, text_of(params, "message")) {
                    let (pages, session) = (self.clone(), session.to_owned());
                    tokio::spawn(async move {
                        tokio::time::sleep(ASKS).await;
                        pages.answer(&session, false);
                    });
                    return;
                }
                // Nobody may be there to ask: what only tells goes on, the rest is a no.
                tools.send(Some(session), "Page.handleJavaScriptDialog", json!({"accept": goes_on}));
                let said = format!("The page says: {}", text_of(params, "message"));
                self.each_viewer(session, |_| json!({"type": "toast", "text": said}));
            }
            "Page.screencastFrame" => self.picture(session, params),
            _ => {}
        }
    }

    fn each_viewer(&self, session: &str, frame: impl Fn(&str) -> Value) {
        let state = locked(&self.state);
        let Some((id, page)) = state.pages.iter().find(|(_, page)| page.session == session) else { return };
        for conn in page.viewers.keys() {
            self.hub.send(Msg::Reply { conn: *conn, frame: frame(id) });
        }
    }

    /// Hands a question of a page to those who look and can answer. False if there is nobody.
    fn asks(&self, session: &str, question: &str) -> bool {
        let mut state = locked(&self.state);
        let Some((id, page)) = state.pages.iter_mut().find(|(_, page)| page.session == session) else { return false };
        let who: Vec<_> = page.viewers.iter().filter(|(_, viewer)| viewer.answers).map(|(conn, _)| *conn).collect();
        page.is_asking = !who.is_empty();
        for conn in &who {
            let frame = json!({"type": "page_asks", "page": id, "text": question});
            self.hub.send(Msg::Reply { conn: *conn, frame });
        }
        !who.is_empty()
    }

    /// The first answer counts.
    fn answer(&self, session: &str, yes: bool) {
        let mut state = locked(&self.state);
        let tools = state.tools.clone();
        let page = state.pages.values_mut().find(|page| page.session == session);
        if page.is_some_and(|page| std::mem::take(&mut page.is_asking))
            && let Some(tools) = tools
        {
            tools.send(Some(session), "Page.handleJavaScriptDialog", json!({"accept": yes}));
        }
    }

    fn picture(&self, session: &str, params: &Value) {
        let about = &params["metadata"];
        self.each_viewer(session, |id| {
            json!({"type": "page_picture", "page": id, "data": params["data"], "width": about["deviceWidth"],
                "height": about["deviceHeight"]})
        });
        let mut state = locked(&self.state);
        let Some(page) = state.pages.values_mut().find(|page| page.session == session) else { return };
        page.viewers.values_mut().for_each(|viewer| viewer.behind = true);
        page.shown = Some(params["sessionId"].clone());
    }

    /// The next picture is made once all have the last one.
    fn got(&self, id: &str, conn: u64) {
        let mut state = locked(&self.state);
        let tools = state.tools.clone();
        let Some(page) = state.pages.get_mut(id) else { return };
        if let Some(viewer) = page.viewers.get_mut(&conn) {
            viewer.behind = false;
        }
        if page.viewers.values().all(|viewer| !viewer.behind)
            && let (Some(shown), Some(tools)) = (page.shown.take(), tools)
        {
            tools.send(Some(&page.session), "Page.screencastFrameAck", json!({"sessionId": shown}));
        }
    }

    fn change(&self, is_it: impl Fn(&Page) -> bool, change: impl Fn(&mut Page)) {
        let mut state = locked(&self.state);
        let Some(page) = state.pages.values_mut().find(|page| is_it(page)) else { return };
        change(page);
        drop(state);
        self.changed();
    }

    /// Lets the browser close by itself, or it would lose the sign-ins of the last half minute.
    fn end(&self, state: State) {
        let State { tools: Some(tools), child: Some(mut child), .. } = state else { return };
        // Nobody starts another one with the same profile meanwhile.
        let only = self.starting.clone().try_lock_owned();
        tokio::spawn(async move {
            tools.send(None, "Browser.close", json!({}));
            if tokio::time::timeout(ENDS, child.wait()).await.is_err() {
                child.kill().await.ok();
            }
            drop(only);
        });
    }

    fn forget(&self, is_it: impl Fn(&Page) -> bool) {
        let mut state = locked(&self.state);
        let Some(id) = state.pages.iter().find(|(_, page)| is_it(page)).map(|(id, _)| id.clone()) else { return };
        state.pages.remove(&id);
        state.order.retain(|one| *one != id);
        // It takes a lot of memory for nothing.
        if state.pages.is_empty() {
            self.end(std::mem::take(&mut *state));
        }
        drop(state);
        self.changed();
    }

    /// It has loaded: where that is, what it is called, and where one can go.
    async fn arrived(&self, session: &str) {
        let Some(tools) = locked(&self.state).tools.clone() else { return };
        let history = tools.call(Some(session), "Page.getNavigationHistory", json!({})).await.unwrap_or_default();
        let at = history["currentIndex"].as_u64().unwrap_or(0) as usize;
        let (here, count) = (&history["entries"][at], history["entries"].as_array().map_or(0, Vec::len));
        self.change(
            |page| page.session == session,
            |page| {
                page.loading = false;
                // The first is the empty page it started with.
                page.can = (at > 1, at + 1 < count);
                if page.problem.is_none() && here["url"].is_string() {
                    page.address = text_of(here, "url").to_owned();
                    page.title = text_of(here, "title").to_owned();
                }
            },
        );
    }

    /// Takes a page into the list.
    async fn adopt(&self, target: String, folder: String, by: Option<String>) -> Result<String, String> {
        let tools = locked(&self.state).tools.clone().ok_or("the browser went away")?;
        let attached = tools.call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true})).await?;
        let session = text_of(&attached, "sessionId").to_owned();
        tools.call(Some(&session), "Page.enable", json!({})).await?;
        let watches = json!({"source": WATCH, "runImmediately": true});
        tools.call(Some(&session), "Page.addScriptToEvaluateOnNewDocument", watches).await.ok();
        let tree = tools.call(Some(&session), "Page.getFrameTree", json!({})).await?;
        // Headless is in the name it gives itself, which some sites do not like.
        let about = tools.call(None, "Browser.getVersion", json!({})).await?;
        let name = text_of(&about, "userAgent").replace("Headless", "");
        tools.call(Some(&session), "Emulation.setUserAgentOverride", json!({"userAgent": name})).await.ok();
        // Pages nobody looks at go on as if someone did.
        tools.send(Some(&session), "Emulation.setFocusEmulationEnabled", json!({"enabled": true}));
        tools.send(Some(&session), "Emulation.setDeviceMetricsOverride", metrics(1180., 800., 1., false));
        let frame = &tree["frameTree"]["frame"];
        let page = Page {
            folder,
            by,
            target,
            session,
            frame: text_of(frame, "id").to_owned(),
            address: text_of(frame, "url").to_owned(),
            title: String::new(),
            loading: false,
            problem: None,
            can: (false, false),
            viewers: HashMap::new(),
            shown: None,
            is_asking: false,
        };
        let id = uuid::Uuid::new_v4().to_string();
        let mut state = locked(&self.state);
        state.order.push(id.clone());
        state.pages.insert(id.clone(), page);
        drop(state);
        self.changed();
        Ok(id)
    }

    async fn open(&self, folder: String, by: Option<String>) -> Result<String, String> {
        let tools = self.tools().await?;
        let made = tools.call(None, "Target.createTarget", json!({"url": "about:blank"})).await?;
        self.adopt(text_of(&made, "targetId").to_owned(), folder, by).await
    }

    fn session(&self, id: &str) -> Result<(Tools, String), String> {
        let state = locked(&self.state);
        let page = state.pages.get(id).ok_or("there is no such page")?;
        Ok((state.tools.clone().ok_or("the browser went away")?, page.session.clone()))
    }

    async fn go(&self, id: &str, address: &str) -> Result<(), String> {
        // Nothing but the web: files and its own pages are not for agents.
        let address = tive_proto::address::of(address).ok_or("that is not an address")?;
        let (tools, session) = self.session(id)?;
        let is_it = |page: &Page| page.session == session;
        self.change(is_it, |page| {
            (page.loading, page.problem) = (true, None);
            page.address = address.clone();
        });
        let went = tools.call(Some(&session), "Page.navigate", json!({"url": address})).await;
        let why = match &went {
            Ok(went) => went["errorText"].as_str().filter(|why| *why != "net::ERR_ABORTED").map(str::to_owned),
            Err(why) => Some(why.clone()),
        };
        let Some(why) = why.map(|why| in_words(&why)) else { return Ok(()) };
        self.change(is_it, |page| {
            page.loading = false;
            page.problem = Some(why.clone());
            page.address = address.clone();
        });
        Err(format!("the page did not load: {why}"))
    }

    fn leave(&self, id: &str, conn: u64) {
        let mut state = locked(&self.state);
        let tools = state.tools.clone();
        let Some(page) = state.pages.get_mut(id) else { return };
        if page.viewers.remove(&conn).is_none() {
            return;
        }
        if page.viewers.is_empty() {
            page.shown = None;
            if let Some(tools) = tools {
                tools.send(Some(&page.session), "Page.stopScreencast", json!({}));
                if state.pages.values().all(|page| page.viewers.is_empty()) {
                    downloads(&tools, false);
                }
            }
            return;
        }
        drop(state);
        // Others may have waited for it.
        self.got(id, conn);
    }

    /// What an app does with a page.
    async fn serve(&self, ask: Ask) -> Answer {
        let (command, conn) = (&ask.command, ask.conn);
        let id = text_of(command, "page");
        match text_of(command, "type") {
            "page_open" => {
                let folder = ask.folder.ok_or("no such project")?;
                let id = self.open(folder, ask.by).await?;
                if let Some(address) = command["address"].as_str() {
                    // Why it did not load is on the page itself.
                    self.go(&id, address).await.ok();
                }
                return Ok(id.into());
            }
            "page_view" => {
                let (tools, session) = self.session(id)?;
                let number = |key: &str, usual: f64| command[key].as_f64().filter(|n| n.is_finite()).unwrap_or(usual);
                let (width, height) =
                    (number("width", 1180.).clamp(200., 4000.), number("height", 800.).clamp(200., 4000.));
                let scale = number("scale", 1.).clamp(0.5, 3.);
                let phone = command["phone"] == true;
                tools
                    .call(Some(&session), "Emulation.setDeviceMetricsOverride", metrics(width, height, scale, phone))
                    .await?;
                tools.call(Some(&session), "Emulation.setTouchEmulationEnabled", json!({"enabled": phone})).await.ok();
                {
                    let mut state = locked(&self.state);
                    let page = state.pages.get_mut(id).ok_or("there is no such page")?;
                    page.viewers.insert(conn, Viewer { behind: false, answers: command["answers"] == true });
                    downloads(&tools, true);
                    page.shown = None;
                }
                let quality = number("quality", 80.).clamp(20., 100.) as u32;
                let cast = json!({"format": "jpeg", "quality": quality, "maxWidth": (width * scale).min(LARGEST) as u32,
                    "maxHeight": (height * scale).min(LARGEST) as u32});
                // Anew, or one that does not change would never be shown.
                tools.call(Some(&session), "Page.stopScreencast", json!({})).await.ok();
                tools.call(Some(&session), "Page.startScreencast", cast).await?;
            }
            "page_go" => match text_of(command, "to") {
                // Why it did not load is on the page itself.
                "" => drop(self.go(id, text_of(command, "address")).await),
                way => self.move_on(id, way).await?,
            },
            // Someone points at a thing with their own hand.
            "page_point" => {
                let what = text_of(command, "do");
                if !["pick", "picked", "unpick"].contains(&what) {
                    return Err("nobody knows how to point like that".into());
                }
                let said = self.script(id, &format!("(() => {{ {PICK}\nreturn {what}() ?? ''; }})()"), true).await.ok();
                let frame = json!({"type": "page_pointed", "page": id, "ask": command["ask"], "said": said});
                self.hub.send(Msg::Reply { conn, frame });
            }
            "page_close" => self.close(id)?,
            other => return Err(format!("nobody knows {other}")),
        }
        Ok(Value::Null)
    }

    fn close(&self, id: &str) -> Result<(), String> {
        let (tools, _) = self.session(id)?;
        let target = locked(&self.state).pages.get(id).map(|page| page.target.clone()).unwrap_or_default();
        tools.send(None, "Target.closeTarget", json!({"targetId": target}));
        Ok(())
    }

    async fn move_on(&self, id: &str, way: &str) -> Result<(), String> {
        let (tools, session) = self.session(id)?;
        match way {
            "reload" => drop(tools.call(Some(&session), "Page.reload", json!({})).await?),
            "stop" => drop(tools.call(Some(&session), "Page.stopLoading", json!({})).await?),
            _ => {
                let history = tools.call(Some(&session), "Page.getNavigationHistory", json!({})).await?;
                let at = history["currentIndex"].as_u64().unwrap_or(0) as usize;
                let to = if way == "back" { at.checked_sub(1).filter(|to| *to > 0) } else { Some(at + 1) };
                let entry = to.map(|to| &history["entries"][to]["id"]).filter(|entry| entry.is_number());
                let entry = entry.ok_or("there is nothing that way")?;
                tools.call(Some(&session), "Page.navigateToHistoryEntry", json!({"entryId": entry})).await?;
            }
        }
        Ok(())
    }

    // --- agents ---

    /// Pages of a project, by the number that agents know them by.
    fn listed(&self, folder: &str) -> Vec<(String, Value)> {
        let state = locked(&self.state);
        let here = state.order.iter().filter_map(|id| Some((id, state.pages.get(id)?)));
        let here = here.filter(|(_, page)| page.folder == folder).enumerate();
        here.map(|(ix, (id, page))| {
            (id.clone(), json!({"tab": ix + 1, "address": page.address, "title": page.title, "loading": page.loading}))
        })
        .collect()
    }

    /// Runs one of our scripts, `apart` from the page unless it is to use what
    /// the page made.
    async fn run(&self, id: &str, script: &str, apart: bool) -> Result<String, String> {
        let script = format!(
            "(() => {{ {TOOLS}\ntry {{ return String({script} ?? ''); }} catch (e) {{ return 'failed: ' + e; }} }})()"
        );
        self.script(id, &script, apart).await
    }

    async fn script(&self, id: &str, script: &str, apart: bool) -> Result<String, String> {
        let (tools, session) = self.session(id)?;
        let mut evaluate = json!({"expression": script, "returnByValue": true, "userGesture": true});
        if apart {
            let frame = locked(&self.state).pages.get(id).map(|page| page.frame.clone());
            let world = json!({"frameId": frame, "worldName": "tive"});
            let world = tools.call(Some(&session), "Page.createIsolatedWorld", world).await?;
            evaluate["contextId"] = world["executionContextId"].clone();
        }
        let said = tools.call(Some(&session), "Runtime.evaluate", evaluate).await?;
        said["result"]["value"].as_str().map(str::to_owned).ok_or_else(|| "the page did not answer".into())
    }

    /// Where a page got to, once it has loaded.
    async fn settled(&self, folder: &str, id: &str) -> Answer {
        let started = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(STEP * 2).await;
            let Some((_, about)) = self.listed(folder).into_iter().find(|(one, _)| one == id) else {
                return Ok(json!({"closed": true}));
            };
            if about["loading"] != true || started.elapsed() > PATIENCE {
                return Ok(about);
            }
        }
    }

    async fn act(&self, ask: Ask) -> Answer {
        let folder = ask.folder.ok_or("no such project")?;
        let command = &ask.command;
        let text = |key: &str| text_of(command, key);
        let pages = self.listed(&folder);
        let action = text("action");
        if action == "tabs" {
            return Ok(pages.into_iter().map(|(_, about)| about).collect());
        }
        let wanted = command["tab"].as_u64().map(|tab| tab as usize);
        let page = match wanted {
            Some(tab) => pages.get(tab.wrapping_sub(1)),
            None => pages.last(),
        };
        let page = page.map(|(id, _)| id.clone());
        if action == "open" {
            // Before there is a tab for it.
            tive_proto::address::of(text("address")).ok_or("that is not an address")?;
            let id = match (wanted, page) {
                (Some(_), Some(id)) => id,
                (Some(_), None) => return Err("there is no such tab".into()),
                (None, _) => self.open(folder.clone(), ask.by).await?,
            };
            self.go(&id, text("address")).await?;
            return self.settled(&folder, &id).await;
        }
        let id = page.ok_or("there is no such page; open one with: tive browser open <address>")?;
        match action {
            "read" => {
                let page = self.run(&id, &format!("read({})", json!(text("find"))), true).await?;
                serde_json::from_str(&page).map_err(|_| page)
            }
            "click" | "type" | "key" | "scroll" => {
                let script = match action {
                    "click" => format!("click({})", command["ref"].as_u64().unwrap_or(0)),
                    "type" => {
                        let number = command["ref"].as_u64().unwrap_or(0);
                        format!("type({number}, {}, {})", json!(text("text")), command["enter"] == true)
                    }
                    "key" => format!("key({})", json!(text("key"))),
                    _ => format!("scroll({})", json!(text("to"))),
                };
                let said = self.run(&id, &script, true).await?;
                if !said.is_empty() {
                    return Err(said);
                }
                self.settled(&folder, &id).await
            }
            "eval" => self
                .run(&id, &format!("evaluate({})", json!(text("script"))), false)
                .await
                .map(|said| json!({"result": said})),
            "console" | "network" => {
                let said =
                    self.run(&id, &format!("told({}, {})", json!(action), command["failed"] == true), false).await?;
                let all: Value = serde_json::from_str(&said).map_err(|_| said)?;
                Ok(json!({"all": all}))
            }
            "size" => {
                let (tools, session) = self.session(&id)?;
                let (width, height, phone) = match command["size"].as_array().map(Vec::as_slice) {
                    Some([width, height]) => {
                        let side = |n: &Value| n.as_f64().unwrap_or(0.).clamp(200., 4000.);
                        (side(width), side(height), command["phone"] == true)
                    }
                    _ => (1180., 800., false),
                };
                let set = metrics(width, height, if phone { 2. } else { 1. }, phone);
                tools.call(Some(&session), "Emulation.setDeviceMetricsOverride", set).await?;
                tools.call(Some(&session), "Emulation.setTouchEmulationEnabled", json!({"enabled": phone})).await.ok();
                self.settled(&folder, &id).await
            }
            "picture" => {
                let (tools, session) = self.session(&id)?;
                let taken = tools.call(Some(&session), "Page.captureScreenshot", json!({"format": "png"})).await?;
                Ok(json!({"png": taken["data"]}))
            }
            "back" | "reload" => {
                self.move_on(&id, action).await?;
                self.settled(&folder, &id).await
            }
            "close" => self.close(&id).map(|()| json!({})),
            _ => Err(format!("the browser cannot {action}")),
        }
    }
}

/// Files are only saved while somebody looks, as a page may start that by itself.
fn downloads(tools: &Tools, allowed: bool) {
    let to = std::env::home_dir().unwrap_or_default().join("Downloads");
    let behavior = if allowed { "allow" } else { "deny" };
    let params = json!({"behavior": behavior, "downloadPath": to, "eventsEnabled": true});
    tools.send(None, "Browser.setDownloadBehavior", params);
}

/// What went wrong, for people.
fn in_words(why: &str) -> String {
    let known = [
        ("CONNECTION_REFUSED", "Nothing answers there. Is the server running?"),
        ("NAME_NOT_RESOLVED", "There is no such address"),
        ("INTERNET_DISCONNECTED", "This computer is not online"),
        ("TIMED_OUT", "It took too long to answer"),
        ("CERT_", "Its certificate is not valid, so it may not be what it says"),
        ("UNSAFE_PORT", "Browsers do not open that port"),
        ("CONNECTION_RESET", "It hung up without an answer"),
        ("EMPTY_RESPONSE", "It answered with nothing"),
    ];
    let known = known.iter().find(|(code, _)| why.contains(code));
    known.map_or_else(|| why.to_owned(), |(_, words)| (*words).to_owned())
}

fn metrics(width: f64, height: f64, scale: f64, phone: bool) -> Value {
    json!({"width": width as u32, "height": height as u32, "deviceScaleFactor": scale, "mobile": phone})
}

/// What a hand does, as the browser wants to hear it.
fn input(tools: &Tools, session: &str, command: &Value) {
    let send = |method: &str, params: Value| {
        tools.send(Some(session), method, params);
    };
    let (x, y) = (command["x"].as_f64().unwrap_or(0.), command["y"].as_f64().unwrap_or(0.));
    let held = command["held"].as_u64().unwrap_or(0);
    match text_of(command, "do") {
        "move" => send(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": x, "y": y, "modifiers": held,
            "button": if command["pressed"] == true { "left" } else { "none" },
            "buttons": u8::from(command["pressed"] == true)}),
        ),
        way @ ("down" | "up") => {
            let button = Some(text_of(command, "button")).filter(|name| !name.is_empty()).unwrap_or("left");
            let kind = if way == "down" { "mousePressed" } else { "mouseReleased" };
            send(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": button, "modifiers": held,
                "clickCount": command["count"].as_u64().unwrap_or(1)}),
            );
        }
        "scroll" => send(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseWheel", "x": x, "y": y, "modifiers": held,
            "deltaX": command["dx"].as_f64().unwrap_or(0.), "deltaY": command["dy"].as_f64().unwrap_or(0.)}),
        ),
        // Letters as they were made by whatever keyboard there is.
        "text" => send("Input.insertText", json!({"text": text_of(command, "text")})),
        "key" => {
            let name = text_of(command, "key");
            let Some((key, code, number)) = named_key(name) else { return };
            let text = if key == "Enter" { "\r" } else { "" };
            let mut press = json!({"type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": code,
                "windowsVirtualKeyCode": number, "modifiers": held});
            if !text.is_empty() {
                press["text"] = text.into();
            }
            // A page without a menu of a system has nobody else to do these.
            let edit = match name {
                "a" => Some("selectAll"),
                "z" if held & 8 != 0 => Some("redo"),
                "z" => Some("undo"),
                _ => None,
            };
            if let Some(edit) = edit {
                press["commands"] = json!([edit]);
            }
            send("Input.dispatchKeyEvent", press);
            send(
                "Input.dispatchKeyEvent",
                json!({"type": "keyUp", "key": key, "code": code,
                "windowsVirtualKeyCode": number, "modifiers": held}),
            );
        }
        _ => {}
    }
}

/// Its name to pages, where it is on the keyboard, and its number.
fn named_key(name: &str) -> Option<(String, String, u32)> {
    let known = |key: &str, number: u32| Some((key.to_owned(), key.to_owned(), number));
    match name {
        "enter" => known("Enter", 13),
        "tab" => known("Tab", 9),
        "escape" => known("Escape", 27),
        "backspace" => known("Backspace", 8),
        "delete" => known("Delete", 46),
        "left" => known("ArrowLeft", 37),
        "up" => known("ArrowUp", 38),
        "right" => known("ArrowRight", 39),
        "down" => known("ArrowDown", 40),
        "home" => known("Home", 36),
        "end" => known("End", 35),
        "pageup" => known("PageUp", 33),
        "pagedown" => known("PageDown", 34),
        _ => {
            let letter = name.chars().next().filter(|c| c.is_ascii_alphanumeric() && name.len() == 1)?;
            let upper = letter.to_ascii_uppercase();
            let code = if letter.is_ascii_digit() { format!("Digit{letter}") } else { format!("Key{upper}") };
            Some((name.to_owned(), code, upper as u32))
        }
    }
}
