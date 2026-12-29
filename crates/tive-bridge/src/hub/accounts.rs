//! Several accounts for one agent, such as one of work and one of one's own. Each has a
//! folder of its own for its sign-in, which the agent is told to use instead of the usual
//! one. All else is the same in it, by links to the usual one: settings, skills, and the
//! chats, so that a chat can go on with another account once the plan of one is used up.
//!
//! The user signs in in a terminal, by the agent's own command. The bridge never reads
//! what that writes down.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Session, State, string, text_of};
use crate::config::{private_folder, write_private};
use crate::translate;

/// How an agent is told which folder is its own, and what of it all accounts share.
struct Way {
    agent: &'static str,
    variable: &'static str,
    usual: &'static str,
    /// Folders that have to be there, as the chats are in them.
    chats: &'static str,
    shared: &'static [&'static str],
}

const WAYS: [Way; 2] = [
    Way {
        agent: "claude",
        variable: "CLAUDE_CONFIG_DIR",
        usual: ".claude",
        chats: "projects",
        shared: &["CLAUDE.md", "settings.json", "skills", "agents", "commands", "plugins", "hooks", "file-history"],
    },
    Way {
        agent: "codex",
        variable: "CODEX_HOME",
        usual: ".codex",
        chats: "sessions",
        shared: &["AGENTS.md", "config.toml", "skills", "prompts", "rules", "hooks.json"],
    },
];

fn way(agent: &str) -> Option<&'static Way> {
    WAYS.iter().find(|way| way.agent == agent)
}

impl Way {
    /// Where the agent has its own things without us.
    fn home(&self) -> PathBuf {
        let given = std::env::var_os(self.variable).filter(|given| !given.is_empty()).map(PathBuf::from);
        given.unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(self.usual))
    }

    /// Makes the folder of an account, or adds what is new in the usual one since.
    fn prepare(&self, folder: &Path) -> std::io::Result<()> {
        let home = self.home();
        private_folder(folder)?;
        std::fs::create_dir_all(home.join(self.chats))?;
        for name in std::iter::once(&self.chats).chain(self.shared) {
            let (from, to) = (home.join(name), folder.join(name));
            if from.exists() && to.symlink_metadata().is_err() {
                link(&from, &to)?;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(windows)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    match from.is_dir() {
        true => std::os::windows::fs::symlink_dir(from, to),
        false => std::os::windows::fs::symlink_file(from, to),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Account {
    id: String,
    agent: String,
    name: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    all: Vec<Account>,
    /// Which one new chats of a project have, by its folder and the agent.
    projects: BTreeMap<PathBuf, BTreeMap<String, String>>,
}

pub(super) struct Accounts {
    file: PathBuf,
    folder: PathBuf,
    book: Book,
}

impl Accounts {
    pub(super) fn load(state: &Path) -> Self {
        let file = state.join("accounts.json");
        let book = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, folder: state.join("accounts"), book }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.book).unwrap_or_default();
        if let Err(error) = write_private(&self.file, &body) {
            crate::log!("could not save the accounts: {error}");
        }
    }

    fn get(&self, id: &str) -> Option<&Account> {
        self.book.all.iter().find(|one| one.id == id)
    }

    /// Of an agent for a project; nothing is the usual one.
    fn of_project(&self, folder: &Path, agent: &str) -> Option<&str> {
        self.book.projects.get(folder)?.get(agent).map(String::as_str)
    }

    /// What an account of an agent is told with. Nothing for the usual one.
    fn env(&self, id: &str) -> Option<(&'static str, String)> {
        let account = self.get(id)?;
        let (way, folder) = (way(&account.agent)?, self.folder.join(id));
        if let Err(error) = way.prepare(&folder) {
            crate::log!("could not prepare an account: {error}");
        }
        Some((way.variable, folder.to_string_lossy().into_owned()))
    }

    pub(super) fn wire(&self) -> Value {
        json!({"type": "accounts", "accounts": self.book.all, "agents": WAYS.map(|way| way.agent)})
    }
}

impl State {
    /// The project a chat belongs to, also if it works in a copy of it.
    fn home_of(&self, folder: &Path) -> PathBuf {
        self.worktrees.get(folder).map_or_else(|| folder.to_owned(), |tree| tree.project.clone())
    }

    /// Decides which account a chat has, before its agent starts for the first time, and
    /// says what that is told with.
    pub(super) fn account_env(&mut self, sid: &str) -> Option<(&'static str, String)> {
        let session = self.sessions.get(sid)?;
        let agent = session.kind.id;
        let chosen = session.account.clone().or_else(|| {
            let folder = self.home_of(&session.cwd);
            self.accounts.of_project(&folder, agent).map(str::to_owned)
        });
        // One that is gone, or was of the agent that had this chat before.
        let chosen = chosen.filter(|id| self.accounts.get(id).is_some_and(|account| account.agent == agent));
        if let Some(session) = self.sessions.get_mut(sid) {
            session.account.clone_from(&chosen);
        }
        self.accounts.env(&chosen?)
    }

    /// What its use is counted under: the agent, or that and the account.
    pub(super) fn payer(&self, session: &Session) -> (String, String) {
        let account = session.account.as_ref().and_then(|id| self.accounts.get(id));
        match account.filter(|account| account.agent == session.kind.id) {
            Some(account) => {
                (format!("{}@{}", session.kind.id, account.id), format!("{}, {}", session.kind.name, account.name))
            }
            None => (session.kind.id.to_owned(), session.kind.name.to_owned()),
        }
    }

    pub(super) fn account_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type");
        let done = match kind {
            "accounts" => Ok(()),
            "account_add" => self.account_add(conn, command),
            "account_login" => self.account_login(conn, command),
            "account_remove" => self.account_remove(text_of(command, "account")),
            "account_use" => self.account_use(command),
            _ => return false,
        };
        match done {
            Ok(()) if kind == "accounts" => {
                let mut wire = self.accounts.wire();
                wire["id"] = command["id"].clone();
                self.send(conn, &wire);
            }
            Ok(()) => self.broadcast(&self.accounts.wire()),
            Err(why) => {
                let sid = &command["sid"];
                self.send(
                    conn,
                    &json!({"type": "error", "cmd": kind, "id": command["id"], "sid": sid, "message": why}),
                );
            }
        }
        true
    }

    /// Makes one, has the chat and its project use it, and lets the user sign in.
    fn account_add(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        let (agent, name) = (text_of(command, "agent"), text_of(command, "name").trim());
        let way = way(agent).ok_or("this agent has one account alone")?;
        let is_taken = |one: &Account| one.agent == agent && one.name.eq_ignore_ascii_case(name);
        if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
            return Err("give the account a short name, such as Work".into());
        }
        if self.accounts.book.all.iter().any(is_taken) {
            return Err(format!("there is an account “{name}” already"));
        }
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_owned();
        way.prepare(&self.accounts.folder.join(&id)).map_err(|error| format!("could not make it: {error}"))?;
        self.accounts.book.all.push(Account { id: id.clone(), agent: agent.to_owned(), name: name.to_owned() });
        self.accounts.save();
        let mut next = command.clone();
        next["account"] = id.into();
        if !text_of(command, "sid").is_empty() {
            self.account_use(&next)?;
        }
        self.account_login(conn, &next)
    }

    /// Opens a terminal in which the user signs in.
    fn account_login(&mut self, conn: u64, command: &Value) -> Result<(), String> {
        let sid = text_of(command, "sid").to_owned();
        let account = self.accounts.get(text_of(command, "account")).cloned().ok_or("there is no such account")?;
        let folder = self.project_of(&sid, command).unwrap_or_else(|| self.config.cwd.clone());
        let kind = translate::kind(&account.agent);
        let program = self.programs.get(kind.id).ok_or("that agent is not installed")?.to_string_lossy().into_owned();
        let (variable, value) = self.accounts.env(&account.id).ok_or("there is no such account")?;
        let quoted = |word: &str| shlex::try_quote(word).map(String::from).map_err(|_| "its folder has an odd name");
        let more = kind.login.split(' ').skip(1).collect::<Vec<_>>().join(" ");
        let line = match cfg!(windows) {
            true => {
                let single = |text: &str| format!("'{}'", text.replace('\'', "''"));
                format!("$env:{variable}={}; & {} {more}", single(&value), single(&program))
            }
            false => format!("{variable}={} {} {more}", quoted(&value)?, quoted(&program)?),
        };
        let asked = json!({"run": line, "name": format!("Sign in: {}", account.name)});
        let terminal = self.shells.start(&folder, &asked, "").map_err(|error| error.to_string())?;
        self.terminals_changed();
        // Whoever asked for it is to see it.
        self.send(conn, &json!({"type": "terminal_started", "id": command["id"], "sid": sid, "terminal": terminal}));
        Ok(())
    }

    fn account_remove(&mut self, id: &str) -> Result<(), String> {
        let at = self.accounts.book.all.iter().position(|one| one.id == id).ok_or("there is no such account")?;
        let using = |session: &&Session| session.account.as_deref() == Some(id) && session.busy;
        if self.sessions.values().any(|session| using(&session)) {
            return Err("a chat works with it; wait for that, or stop it".into());
        }
        self.accounts.book.all.remove(at);
        self.accounts.book.projects.values_mut().for_each(|agents| agents.retain(|_, account| account != id));
        self.accounts.save();
        let using: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.account.as_deref() == Some(id))
            .map(|(sid, _)| sid.clone())
            .collect();
        for sid in using {
            self.kill(&sid);
            if let Some(session) = self.sessions.get_mut(&sid) {
                session.account = None;
            }
            self.emit_meta(&sid);
        }
        // Links go as links: what they lead to is not touched.
        std::fs::remove_dir_all(self.accounts.folder.join(id))
            .map_err(|error| format!("its sign-in is still there: {error}"))
    }

    /// A chat goes on with another account, and new ones of its project begin with it.
    fn account_use(&mut self, command: &Value) -> Result<(), String> {
        let sid = text_of(command, "sid").to_owned();
        let wanted = string(command, "account").filter(|id| !id.is_empty()).map(str::to_owned);
        if !self.ensure_session(&sid) {
            return Err("no such session".into());
        }
        let session = self.sessions.get(&sid).ok_or("no such session")?;
        if session.busy {
            return Err("wait for the agent to finish, or stop it first".into());
        }
        let agent = session.kind.id;
        if let Some(id) = &wanted
            && self.accounts.get(id).is_none_or(|account| account.agent != agent)
        {
            return Err("that account is of another agent".into());
        }
        let folder = self.home_of(&session.cwd);
        let project = self.accounts.book.projects.entry(folder).or_default();
        match &wanted {
            Some(id) => drop(project.insert(agent.to_owned(), id.clone())),
            None => drop(project.remove(agent)),
        }
        self.accounts.book.projects.retain(|_, agents| !agents.is_empty());
        self.accounts.save();
        // It starts anew with the next message, and goes on with the same chat.
        self.kill(&sid);
        if let Some(session) = self.sessions.get_mut(&sid) {
            session.account = wanted;
            session.limits.clear();
            session.problem = Value::Null;
        }
        self.save_chat(&sid);
        self.emit_meta(&sid);
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn an_account_shares_all_but_its_sign_in() {
        let root = std::env::temp_dir().join(format!("tive-accounts-{}", uuid::Uuid::new_v4()));
        let (home, folder) = (root.join("usual"), root.join("work"));
        std::fs::create_dir_all(home.join("projects/a")).unwrap();
        std::fs::write(home.join("CLAUDE.md"), "be kind").unwrap();
        std::fs::write(home.join(".credentials.json"), "mine").unwrap();
        // As `prepare` does it, without changing the environment of other tests.
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["projects", "CLAUDE.md"] {
            link(&home.join(name), &folder.join(name)).unwrap();
        }
        assert!(folder.join("projects/a").is_dir() && !folder.join(".credentials.json").exists());
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(home.join("projects/a").is_dir() && home.join("CLAUDE.md").is_file(), "only the links are gone");
        std::fs::remove_dir_all(root).unwrap();
        let shared = WAYS.iter().flat_map(|way| way.shared);
        assert!(shared.clone().all(|name| !name.contains("auth") && !name.contains("credential")));
    }
}
