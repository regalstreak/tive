//! Whatever runs, seen as one kind of thing: a chat or a terminal, each with an
//! id, a state, and the chat that started it. Apps show those of the open chat
//! as cards; `tive` lists, reads, tells and ends them. An agent that works
//! beside another is a chat that belongs to a chat, and nothing more.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tive_proto::NOTICE;

use super::{Marks, Place, Role, Session, State, brief, retell, string, text_of};
use crate::translate::{self, Access};

/// Agents may start agents, but one that does nothing else must end somewhere.
const DEEPEST: usize = 3;
/// Of one project, to someone who is in none.
const MOST_CHATS: usize = 60;

/// A chat that another one started.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Child {
    pub by: String,
    /// What the one that started it called it. An agent may keep no names itself.
    #[serde(default)]
    pub name: Option<String>,
    /// Its card was put away. The chat stays.
    #[serde(default)]
    pub closed: bool,
    /// The chat that started it wants to know once it is done.
    #[serde(default)]
    pub tells: bool,
    /// The pictures of its last turn that made any, as files.
    #[serde(default)]
    pub made: Vec<PathBuf>,
    /// Others were given the same task, of which the user keeps one.
    #[serde(default)]
    pub group: Option<String>,
    /// When its state was last asked for by a command that waits for it.
    #[serde(skip)]
    waited: Option<Instant>,
}

/// The first whose id or name is that, or else has all of its words.
fn pick_model<'a>(models: &'a [Value], wanted: &str) -> Option<&'a Value> {
    let wanted = wanted.trim().to_lowercase();
    let words: Vec<_> =
        wanted.split(|c: char| !c.is_alphanumeric() && c != '.').filter(|word| !word.is_empty()).collect();
    let names = |model: &Value| [text_of(model, "modelId").to_lowercase(), text_of(model, "label").to_lowercase()];
    let is_it = |model: &&Value| names(model).contains(&wanted);
    let has_all = |model: &&Value| words.iter().all(|word| names(model).iter().any(|name| name.contains(word)));
    models.iter().find(is_it).or_else(|| models.iter().find(has_all).filter(|_| !words.is_empty()))
}

impl Marks {
    /// The chat that started this one, as long as that shows.
    pub fn parent(&self, sid: &str) -> Option<&str> {
        self.children.get(sid).filter(|child| !child.closed).map(|child| &*child.by)
    }

    /// How many chats are above it.
    fn depth(&self, sid: &str) -> usize {
        let up = |sid: &&str| self.children.get(*sid).map(|child| &*child.by);
        std::iter::successors(Some(sid), up).take(DEEPEST + 1).count() - 1
    }
}

impl Session {
    pub(super) fn state(&self) -> &'static str {
        match self.doing().0 {
            true => "waiting",
            false if self.busy => "working",
            false if self.problem.is_object() => "failed",
            false => "done",
        }
    }

    /// What it said last, all of it.
    fn last_words(&self) -> String {
        let said = self.messages.all().iter().rfind(|m| m.role == Role::Assistant && !m.text.trim().is_empty());
        said.map(|message| message.text.clone()).unwrap_or_default()
    }
}

impl State {
    /// Everything in the folder of a chat, and what it started elsewhere.
    fn blocks(&mut self, sid: &str, command: &Value) -> Vec<Value> {
        let folder = self.project_of(sid, command);
        let shells = self.shells.wire()["terminals"].take();
        let shells = shells.as_array().into_iter().flatten().filter(|shell| {
            Some(text_of(shell, "folder")) == folder.as_ref().and_then(|folder| folder.to_str())
                || shell["job"]["by"] == *sid
        });
        let shells = shells.map(|shell| {
            let (job, state) = (&shell["job"], super::events::shell_state(shell));
            let title = super::events::shell_name(shell);
            json!({"id": shell["id"], "kind": "terminal", "title": title, "state": state, "by": job["by"],
                "activity": shell["says"]["message"], "progress": shell["says"]["progress"],
                "code": job["code"], "folder": shell["folder"]})
        });
        let mut all: Vec<_> = shells.collect();
        let pages = self.pages.wire()["pages"].take();
        let here = folder.as_ref().and_then(|folder| folder.to_str());
        let pages = pages.as_array().into_iter().flatten().filter(|page| Some(text_of(page, "folder")) == here);
        all.extend(pages.map(|page| {
            json!({"id": page["id"], "kind": "page", "title": page["title"], "state": "open", "by": page["by"],
                "folder": page["folder"], "activity": page["address"]})
        }));
        all.extend(self.board.cards().filter(|page| Some(text_of(page, "folder")) == here).map(|mut page| {
            page["activity"] = page["address"].take();
            page
        }));
        all.extend(self.quiets.cards().filter(|one| Some(text_of(one, "folder")) == here));
        let views = self.plugins.views()["views"].take();
        let views = views.as_array().into_iter().flatten().filter(|view| Some(text_of(view, "folder")) == here);
        all.extend(views.map(|view| {
            json!({"id": view["id"], "kind": "view", "title": view["title"], "state": view["state"], "by": view["by"],
                "folder": view["folder"], "activity": view["note"], "agent": view["plugin"]})
        }));
        let chats = self.marks.children.iter().filter(|(_, child)| !child.closed);
        let chats = chats.filter_map(|(id, child)| Some((id, child, self.sessions.get(id)?)));
        // The list of chats leaves out those that a chat started, but they are in the project as well.
        let is_here = |session: &Session| sid.is_empty() && session.cwd.to_str().is_some_and(|cwd| Some(cwd) == here);
        let chats = chats.filter(|(_, child, session)| child.by == sid || is_here(session));
        all.extend(chats.map(|(id, child, session)| {
            json!({"id": id, "kind": "chat", "title": session.title().unwrap_or("New chat"), "agent": session.kind.id,
                    "state": session.state(), "by": child.by, "folder": session.cwd, "activity": session.doing().1})
        }));
        // Asked from no chat, as by a plugin or the user: those of the project, the newest first.
        if let Some(here) = here.filter(|_| sid.is_empty()) {
            let rows = self.session_list()["sessions"].take();
            let known: std::collections::HashSet<_> = all.iter().map(|one| text_of(one, "id").to_owned()).collect();
            let rows = rows.as_array().into_iter().flatten().filter(|row| {
                row["archived"] != true
                    && !known.contains(text_of(row, "sid"))
                    && [text_of(row, "cwd"), text_of(row, "project")].contains(&here)
            });
            all.extend(rows.take(MOST_CHATS).map(|row| {
                let id = text_of(row, "sid");
                let title = [text_of(row, "name"), text_of(row, "preview")].into_iter().find(|name| !name.is_empty());
                let session = self.sessions.get(id);
                json!({"id": id, "kind": "chat", "title": title.unwrap_or("New chat"), "agent": row["agent"],
                    "state": session.map_or("open", |session| session.state()), "by": row["by"], "folder": here,
                    "activity": row["activity"]})
            }));
        }
        all
    }

    /// Starts an agent beside the one of this chat. It knows what was said here,
    /// and works in the same folder or in a copy of it.
    pub(super) fn start_beside(&mut self, conn: u64, sid: &str, command: &Value) -> Result<String, String> {
        // Or what already waits for the agent here.
        let waits = string(command, "message").map(str::to_owned);
        let given = match &waits {
            Some(message) => {
                let queue = self.sessions.get(sid).map(|session| &session.queue);
                let prompt = queue.and_then(|queue| queue.iter().find(|prompt| prompt["localId"] == **message));
                prompt.cloned().ok_or("it does not wait any more")?
            }
            None => json!({"text": command["text"], "attachments": command["attachments"]}),
        };
        let text = text_of(&given, "text");
        let has_files = given["attachments"].as_array().is_some_and(|files| !files.is_empty());
        let attachments = match has_files || command["fresh"] == true || command["tells"] != true {
            true => given["attachments"].clone(),
            // What it is about may only be seen in what the user sent along.
            false => self.pictures_sent(sid),
        };
        if text.trim().is_empty() && !has_files {
            return Err("say what it is to do".into());
        }
        // A task that one agent gives to the next is done by nobody.
        if self.marks.depth(sid) >= if command["tells"] == true { 1 } else { DEEPEST } {
            return Err("you were started for this task yourself; do it, or say that you cannot".into());
        }
        let Some(old) = self.sessions.get(sid) else { return Err("no such session".into()) };
        let agent = string(command, "agent").unwrap_or(old.kind.id);
        if !self.programs.contains_key(agent) {
            return Err("that agent is not installed".into());
        }
        let mut session = Session::new(old.cwd.clone());
        session.kind = translate::kind(agent);
        let wanted = string(command, "wants").filter(|wanted| !wanted.trim().is_empty());
        let named = wanted.map(|wanted| self.model_named(agent, wanted)).transpose()?;
        let model = named.or_else(|| command.get("model").filter(|m| m["modelId"].is_string()).cloned());
        let same = (agent == old.kind.id).then(|| (old.model.clone(), old.thinking.clone()));
        (session.model, session.thinking) = match (model, same) {
            (Some(model), _) => (model, None),
            (None, Some(same)) => same,
            (None, None) => (self.default_model(agent), None),
        };
        if let Some(level) = string(command, "thinking").filter(|level| !level.is_empty()) {
            let levels = self.catalogs.get(agent).map(|known| known.thinking_levels.clone()).unwrap_or_default();
            let levels: Vec<_> = levels.iter().filter_map(Value::as_str).collect();
            if !levels.is_empty() && !levels.contains(&level) {
                return Err(format!("{agent} does not think “{level}”; there is {}", levels.join(", ")));
            }
            session.thinking = Some(level.to_owned());
        }
        // Never more than the one that starts it. A pi without limits has none to
        // pass on, which is no reason for others to have none.
        let most = old.access(sid, &self.marks);
        let usual =
            if old.speaks_pi() && !session.speaks_pi() && most == Access::Full { Access::default() } else { most };
        session.access = string(command, "access").and_then(Access::parse).unwrap_or(usual).min(most);
        let limit = Some(session.access).filter(|access| session.speaks_pi() && *access != Access::Full);
        session.wants_copy = command["copy"] == true;
        if command["fresh"] != true && !old.messages.all().is_empty() {
            session.carried = Some(retell(old.kind, old.messages.all(), Place::Beside));
            session.carried_from = Some(old.title().map_or_else(|| "another chat".into(), brief));
        }
        session.name = string(command, "name").filter(|name| !name.trim().is_empty()).map(brief);
        session.loaded = true;
        let name = session.name.clone();
        let id = uuid::Uuid::new_v4().to_string();
        self.sessions.insert(id.clone(), session);
        if let Some(limit) = limit {
            self.limit(&id, limit);
        }
        self.marks.children.insert(
            id.clone(),
            Child { by: sid.to_owned(), name, tells: command["tells"] == true, ..Child::default() },
        );
        let local = string(command, "localId").map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        let prompt = json!({"type": "prompt", "sid": id, "text": text, "localId": local,
            "attachments": attachments});
        if let (Some(message), Some(session)) = (waits, self.sessions.get_mut(sid)) {
            session.queue.retain(|prompt| prompt["localId"] != *message);
            self.queue_changed(sid);
        }
        self.client_prompt(conn, &id, &prompt);
        self.save_marks();
        Ok(id)
    }

    /// A model of an agent by what it is called, or a part of that.
    fn model_named(&self, agent: &str, wanted: &str) -> Result<Value, String> {
        let known = self.catalogs.get(agent).map(|known| &known.models[..]).unwrap_or_default();
        let models: Vec<Value> = known.iter().map(|model| json!(model)).collect();
        pick_model(&models, wanted).cloned().ok_or_else(|| {
            let names: Vec<_> = models.iter().map(|model| text_of(model, "label")).take(30).collect();
            format!("{agent} has no model “{wanted}”; there is {}", names.join(", "))
        })
    }

    /// For the chat that started it, which shows it in a line of its own.
    pub(super) fn about_child(&self, sid: &str, row: &mut Value) {
        let Some(child) = self.marks.children.get(sid) else { return };
        if row.get("name").is_some_and(Value::is_null) {
            row["name"] = json!(child.name);
        }
        let Some(session) = self.sessions.get(sid) else { return };
        row["dialog"] = session.dialog.clone();
        row["since"] = session.since.into();
        row["made"] = json!(child.made);
        row["group"] = json!(child.group);
        row["changes"] = session.changes.clone();
    }

    /// The pictures of a chat's messages from here on, with their bytes.
    fn pictures_from(&self, sid: &str, from: usize, made: bool) -> Vec<(tive_proto::Attachment, String)> {
        let Some(session) = self.sessions.get(sid) else { return Vec::new() };
        let messages = session.messages.all().iter().skip(from);
        let messages = messages.filter(|message| if made { message.is_picture() } else { message.role == Role::User });
        let pictures = messages.flat_map(|message| &message.attachments).filter(|one| !one.is_text);
        let known = |one: &tive_proto::Attachment| Some(one.data.clone()).filter(|data| !data.is_empty());
        let pictures = pictures.filter_map(|one| {
            let read = || super::read_picture(session.path.as_deref()?, one, session.is_pi());
            Some((one.clone(), known(one).or_else(read)?))
        });
        pictures.collect()
    }

    /// Where the last turn of a chat starts.
    fn last_prompt(&self, sid: &str) -> usize {
        let messages = self.sessions.get(sid).map(|session| session.messages.all()).unwrap_or_default();
        messages.iter().rposition(|message| message.role == Role::User).unwrap_or(0)
    }

    /// The pictures the user sent with the last message, to be sent along.
    fn pictures_sent(&self, sid: &str) -> Value {
        let pictures = self.pictures_from(sid, self.last_prompt(sid), false).into_iter();
        pictures.map(|(one, data)| json!({"name": one.name, "mimeType": one.mime_type, "data": data})).collect()
    }

    /// The pictures of its last turn, put into files that other agents can use.
    fn put_down(&self, sid: &str) -> Vec<PathBuf> {
        let folder = self.config.state_dir.join("made");
        crate::config::private_folder(&folder).ok();
        let pictures = self.pictures_from(sid, self.last_prompt(sid), true).into_iter().enumerate();
        let files = pictures.filter_map(|(at, (one, data))| {
            let end = one.mime_type.rsplit('/').next().filter(|end| end.chars().all(char::is_alphanumeric))?;
            let file = folder.join(format!("{}-{}-{at}.{end}", super::short(sid), super::now_ms()));
            crate::config::write_private(&file, &BASE64_STANDARD.decode(data).ok()?).ok()?;
            Some(file)
        });
        files.collect()
    }

    /// Pictures that its last words lead to. Some agents only save them.
    fn pictures_named(&self, sid: &str) -> Vec<PathBuf> {
        let Some(session) = self.sessions.get(sid) else { return Vec::new() };
        let words = session.last_words();
        let mut found: Vec<PathBuf> = Vec::new();
        for word in words.split(|c: char| c.is_whitespace() || "()[]<>`\"'*,".contains(c)) {
            let word = word.trim_start_matches("file://").trim_end_matches(['.', ':', ';']);
            let is_picture = word
                .rsplit_once('.')
                .is_some_and(|(_, end)| ["png", "jpg", "jpeg", "webp", "gif", "svg"].contains(&&*end.to_lowercase()));
            if !is_picture || word.contains("://") {
                continue;
            }
            // The same one can be named in several ways.
            if let Ok(file) = crate::config::real(&session.cwd.join(word))
                && file.is_file()
                && !found.contains(&file)
            {
                found.push(file);
            }
        }
        found.truncate(4);
        found
    }

    /// A turn of it is over, well or not. If it was started from another chat
    /// and nobody waits there, that one is told.
    pub(super) fn child_settled(&mut self, sid: &str) {
        if let Some((conn, prompt)) = self.looks.remove(sid) {
            return self.has_looked(conn, sid, prompt);
        }
        if !self.marks.children.contains_key(sid) {
            return;
        }
        let mut made = self.put_down(sid);
        if made.is_empty() {
            made = self.pictures_named(sid);
        }
        let Some(child) = self.marks.children.get_mut(sid) else { return };
        let is_awaited = child.waited.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        let (parent, tells) = (child.by.clone(), std::mem::take(&mut child.tells));
        if !made.is_empty() {
            child.made.clone_from(&made);
        }
        self.save_marks();
        if tells && !is_awaited {
            self.tell_parent(&parent, sid, &made);
        }
    }

    /// Has another agent say what is on the pictures of a prompt, for a chat whose
    /// model cannot see them. False if there is none that could.
    pub(super) fn look_first(&mut self, conn: u64, sid: &str, prompt: &Value) -> bool {
        let can_see = |id: &&str| {
            let catalog = self.catalogs.get(*id);
            let fails = catalog.is_some_and(|c| c.problem.is_some() || c.default_model["blind"] == true);
            self.programs.contains_key(*id) && !fails
        };
        let Some(agent) = ["claude", "codex", "antigravity", "gemini", "opencode", "cursor"].into_iter().find(can_see)
        else {
            return false;
        };
        let task = "Describe what is on the attached pictures for another agent that cannot see them, but has to work with \
                    them: all text word by word, the layout, the colors, and whatever stands out. Say only that. The user \
                    wrote with them:";
        let ask = json!({"text": format!("{task}\n\n{}", text_of(prompt, "text")), "attachments": prompt["attachments"],
            "agent": agent, "fresh": true, "name": "Look at the picture"});
        let Ok(child) = self.start_beside(conn, sid, &ask) else { return false };
        self.looks.insert(child, (conn, prompt.clone()));
        if let Some(session) = self.sessions.get_mut(sid) {
            session.busy = true;
            session.since = super::now_ms();
            session.note =
                Some(format!("{} looks at the picture, which this model cannot see", translate::kind(agent).name));
        }
        self.emit_meta(sid);
        self.broadcast_status(sid, false);
        true
    }

    fn has_looked(&mut self, conn: u64, child: &str, mut prompt: Value) {
        let Some(session) = self.sessions.get(child) else { return };
        let (name, words) = (session.kind.name, session.last_words());
        prompt["seen"] = match session.problem.is_object() || words.is_empty() {
            true => "You cannot see pictures, and nobody could say what is on the ones that were sent. Say so.".into(),
            false => {
                format!("You cannot see pictures. This is what {name} says is on the ones that were sent:\n\n{words}")
                    .into()
            }
        };
        // Nobody has to look at that chat.
        self.hide(child);
        self.marks.children.remove(child);
        self.save_marks();
        let sid = text_of(&prompt, "sid").to_owned();
        if let Some(session) = self.sessions.get_mut(&sid) {
            (session.busy, session.note) = (false, None);
        }
        self.client_prompt(conn, &sid, &prompt);
    }

    fn tell_parent(&mut self, parent: &str, sid: &str, made: &[PathBuf]) {
        // The user stopped it, and has not said anything since.
        if self.sessions.get(parent).is_some_and(|session| session.queue_held) {
            return;
        }
        let Some(session) = self.sessions.get(sid) else { return };
        let how = if session.problem.is_object() { "could not finish" } else { "finished" };
        let title = brief(session.title().unwrap_or("its task"));
        let words = match session.problem.is_object() {
            true => session.outcome(),
            false => session.last_words(),
        };
        let mut text = format!("{NOTICE}{} {how} “{title}”\n\nIts id is {}.", session.kind.name, super::short(sid));
        text += &format!(" It said:\n\n{words}");
        if !made.is_empty() {
            let made: Vec<_> = made.iter().map(|file| file.to_string_lossy()).collect();
            text += &format!("\n\nPictures it made, which the user already sees:\n{}", made.join("\n"));
        }
        let local = uuid::Uuid::new_v4().to_string();
        let prompt = json!({"type": "prompt", "sid": parent, "text": text, "localId": local, "whenDone": true});
        self.command(0, prompt, false);
    }

    /// Files for the user. They show where the command was called, which lists
    /// them; whoever is away hears of it.
    fn show_files(&mut self, sid: &str, paths: Vec<PathBuf>, id: &Value) -> Value {
        let mut files = Vec::new();
        for path in paths {
            let found = path.metadata().ok().filter(std::fs::Metadata::is_file);
            let Some(found) = found else {
                let why = format!("there is no file {}", path.display());
                return json!({"type": "error", "id": id, "sid": sid, "message": why});
            };
            files.push(json!({"path": path, "size": found.len()}));
        }
        let name = |file: &Value| text_of(file, "path").rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        let names: Vec<_> = files.iter().map(name).collect();
        if let Some(session) = self.sessions.get(sid).filter(|session| session.viewers.is_empty()) {
            let what = match &names[..] {
                [one] => one.clone(),
                all => format!("{} files", all.len()),
            };
            let text = format!("{} sent you {what}", session.kind.name);
            let title = session.title().unwrap_or("Chat").to_owned();
            self.tell_phones(false, &json!({"sid": sid, "title": title, "text": text, "blocked": false}));
        }
        json!({"type": "file_shown", "id": id, "files": files})
    }

    /// Stops what works; puts away what does not.
    fn close_block(&mut self, conn: u64, block: &str) {
        if self.pages.has(block) {
            return self.command(conn, json!({"type": "page_close", "page": block}), false);
        }
        if self.end_quiet(block) {
            return;
        }
        if self.board.has(block) {
            // It goes from wherever it is, which every device hears.
            return self.close_page(block);
        }
        if self.plugins.has(block) {
            return self.command(conn, json!({"type": "view_close", "view": block}), false);
        }
        let Some(session) = self.sessions.get(block) else {
            return self.command(conn, json!({"type": "terminal_close", "terminal": block}), false);
        };
        if session.busy {
            return self.command(conn, json!({"type": "abort", "sid": block}), false);
        }
        if let Some(child) = self.marks.children.get_mut(block) {
            child.closed = true;
            self.save_marks();
        }
    }

    /// The commands about blocks. False if it is none of them.
    pub(super) fn block_command(&mut self, conn: u64, sid: &str, command: &Value) -> bool {
        let (kind, id, block) = (text_of(command, "type"), &command["id"], text_of(command, "block"));
        let error = |message: &str| {
            json!({"type": "error", "cmd": kind, "id": id, "sid": sid,
            "localId": command["localId"], "message": message})
        };
        let is_chat = self.sessions.contains_key(block);
        // A chat has a say only in those it started: another may do more than it.
        let is_foreign = is_chat && self.marks.children.get(block).is_none_or(|child| child.by != sid);
        if is_foreign && matches!(kind, "block_text" | "block_tell" | "block_close") {
            self.send(conn, &error("this chat did not start that one"));
            return true;
        }
        let answer = match kind {
            "start_beside" => match self.start_beside(conn, sid, command) {
                Ok(block) => json!({"type": "started_beside", "id": id, "sid": sid, "block": block}),
                Err(why) => error(&why),
            },
            "show_file" => {
                let paths = command["paths"].as_array().into_iter().flatten().filter_map(Value::as_str);
                self.show_files(sid, paths.map(PathBuf::from).collect(), id)
            }
            "blocks" => {
                let awaited = string(command, "for").and_then(|child| self.marks.children.get_mut(child));
                if let Some(child) = awaited.filter(|child| child.by == sid) {
                    child.waited = (command["left"] != true).then(Instant::now);
                }
                json!({"type": "blocks", "id": id, "blocks": self.blocks(sid, command)})
            }
            "block_text" if is_chat => {
                let text = self.sessions.get(block).map(Session::last_words);
                let made = self.marks.children.get(block).map(|child| &child.made);
                json!({"type": "block_text", "id": id, "text": text, "pictures": made})
            }
            "block_text" if self.plugins.has(block) => {
                json!({"type": "block_text", "id": id, "text": self.plugins.outline(block)})
            }
            "block_text" => match self.shells.text(block, command["lines"].as_u64().unwrap_or(100) as usize) {
                Some(text) => json!({"type": "block_text", "id": id, "text": text}),
                None => error("there is no such block"),
            },
            "block_tell" if is_chat => {
                if let Some(child) = self.marks.children.get_mut(block) {
                    child.tells |= command["tells"] == true;
                }
                let prompt = json!({"type": "prompt", "sid": block, "text": command["text"], "whenDone": true,
                    "localId": uuid::Uuid::new_v4().to_string()});
                self.client_prompt(conn, block, &prompt);
                json!({"type": "told", "id": id})
            }
            "block_tell" => {
                let line = format!("{}\r", text_of(command, "text"));
                match self.shells.write(block, line.as_bytes()) {
                    true => json!({"type": "told", "id": id}),
                    false => error("there is no such block"),
                }
            }
            "block_close" => {
                self.close_block(conn, block);
                json!({"type": "closed", "id": id})
            }
            _ => return false,
        };
        self.send(conn, &answer);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_by_a_part_of_its_name() {
        let model = |id: &str, label: &str| json!({"modelId": id, "label": label});
        let all = [
            model("default", "Default"),
            model("claude-opus-5-6", "Claude Opus 5.6"),
            model("claude-opus-5-5", "Claude Opus 5.5"),
        ];
        let of = |wanted: &str| pick_model(&all, wanted).map(|model| text_of(model, "modelId"));
        assert_eq!(
            [of("opus"), of("Opus 5.5"), of("claude-opus-5-5")],
            [Some("claude-opus-5-6"), Some("claude-opus-5-5"), Some("claude-opus-5-5")]
        );
        assert_eq!([of("gpt"), of(" - ")], [None, None]);
    }
}
