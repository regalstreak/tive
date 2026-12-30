//! Programs and web pages of others that the user lets in. Each has a key of its
//! own, which can be taken back, and may only look, or act as well. A web page is
//! let in from the one address the user named, and from nowhere else.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// What starts a key, so that one can tell what it is.
const START: &str = "tive-guest-";
const MOST: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guest {
    pub id: String,
    pub name: String,
    /// The hash of its key. The key itself is only shown once.
    key: String,
    /// Scheme and host, for a web page.
    pub page: Option<String>,
    /// The one project it is let in to. Such a one comes by MCP alone, where that is held to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// It may do things, and not only look.
    pub acts: bool,
    made: i64,
    /// One of the user's own devices that may not do everything.
    #[serde(skip)]
    pub device: Option<Rights>,
}

/// What a device that is let in may do, if not everything.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rights {
    /// See what there is.
    Looks,
    /// And write to agents, and answer them.
    Chats,
}

/// What an app of ours asks for by itself, or to show more. Nothing of it changes anything.
const DEVICE_LOOKS: &[&str] = &[
    "used",
    "looks",
    "looking_at",
    "selected",
    "speech",
    "saved_tabs",
    "git_log",
    "faces",
    "checks",
    "comments",
    "roster",
    "terminal_picture",
];

const DEVICE_CHATS: &[&str] = &[
    "new",
    "warm",
    "prompt",
    "abort",
    "unqueue",
    "send_queued",
    "ui_response",
    "notice_answer",
    "branch",
    "compact",
    "set_session_name",
    "mark",
    "set_model",
    "set_thinking",
    "transcribe",
    "speech_warm",
    "comment_set",
    "comments_send",
    "comments_drop",
];

/// What only looks. Nothing here starts, changes or answers anything.
const LOOKS: &[&str] = &[
    "ping",
    "status",
    "costs",
    "usage",
    "project",
    "blocks",
    "board",
    "board_follow",
    "kinds",
    "block_text",
    "layouts",
    "layout",
    "terminals",
    "terminal_text",
    "terminal_view",
    "terminal_got",
    "terminal_leave",
    "pages",
    "views",
    "view_text",
    "view_look",
    "view_leave",
    "view_rows",
    "plugins",
    "models",
    "files",
    "list_files",
    "read_file",
    "changes",
    "diff",
    "find",
    "search",
    "events_follow",
    "list_sessions",
    "open",
    "history",
    "blob",
    "list_schedules",
    "introduce",
    "clients",
];

/// What acts. Not here, and so never for others: keys and passwords, who may come
/// in, the settings, adding agents or plugins, and the browser of the user.
const ACTS: &[&str] = &[
    "new",
    "prompt",
    "abort",
    "warm",
    "unqueue",
    "send_queued",
    "ui_response",
    "branch",
    "compact",
    "set_session_name",
    "mark",
    "block_open",
    "block_call",
    "block_tell",
    "block_close",
    "rename",
    "undo",
    "layout_op",
    "layout_set",
    "start_beside",
    "terminal_new",
    "terminal_type",
    "terminal_input",
    "terminal_resize",
    "terminal_take",
    "terminal_close",
    "terminal_reopen",
    "terminal_rename",
    "view_open",
    "view_event",
    "view_close",
    "view_reopen",
    "plugin_call",
    "open_file",
    "show_file",
    "write_file",
    "commit",
    "run_schedule",
    "device_ask",
    "page_keep",
];

impl Guest {
    pub fn of_device(id: &str, name: &str, rights: Rights) -> Self {
        Self { id: id.into(), name: name.into(), device: Some(rights), ..Self::default() }
    }

    pub fn may(&self, kind: &str) -> bool {
        if let Some(rights) = self.device {
            let chats = rights == Rights::Chats && DEVICE_CHATS.contains(&kind);
            return chats || LOOKS.contains(&kind) || DEVICE_LOOKS.contains(&kind);
        }
        LOOKS.contains(&kind) || (self.acts && ACTS.contains(&kind))
    }

    pub fn wire(&self) -> Value {
        json!({"id": self.id, "name": self.name, "page": self.page, "folder": self.folder, "acts": self.acts, "made": self.made})
    }
}

fn file(state: &Path) -> PathBuf {
    state.join("guests.json")
}

fn hashed(key: &str) -> String {
    Sha256::digest(key).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn all(state: &Path) -> Vec<Guest> {
    std::fs::read(file(state)).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

fn save(state: &Path, all: &[Guest]) -> Result<(), String> {
    let body = serde_json::to_vec(all).map_err(|why| why.to_string())?;
    crate::config::write_private(&file(state), &body).map_err(|why| format!("could not save it: {why}"))
}

/// Scheme and host of a web page, as a browser says it.
/// Without encryption only on this computer.
fn origin(page: &str) -> Result<String, String> {
    let page = page.trim().trim_end_matches('/').to_lowercase();
    let (scheme, rest) = page.split_once("://").ok_or("the address starts with https://")?;
    let host = rest.split('/').next().unwrap_or_default();
    let is_host = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    let is_here = ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|here| host.strip_prefix(here).is_some_and(|port| port.is_empty() || port.starts_with(':')));
    match scheme {
        _ if !is_host => Err("that is not the address of a page".into()),
        "https" => Ok(format!("https://{host}")),
        "http" if is_here => Ok(format!("http://{host}")),
        _ => Err("only pages with https://, or of this computer".into()),
    }
}

/// A new one, and its key, which nobody can look up again.
pub fn add(
    state: &Path,
    name: &str,
    page: Option<&str>,
    folder: Option<PathBuf>,
    acts: bool,
) -> Result<(Guest, String), String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() {
        return Err("say what it is called".into());
    }
    let page = page.filter(|page| !page.trim().is_empty()).map(origin).transpose()?;
    if page.is_some() && folder.is_some() {
        return Err("a web page is not let in for one project".into());
    }
    let mut known = all(state);
    if known.len() >= MOST {
        return Err("there are too many already; remove one first".into());
    }
    let secret = [(); 2].map(|()| uuid::Uuid::new_v4().simple().to_string()).concat();
    let key = format!("{START}{secret}");
    let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_owned();
    let guest = Guest { id, name, key: hashed(&key), page, folder, acts, made: crate::now_ms(), device: None };
    known.push(guest.clone());
    save(state, &known)?;
    Ok((guest, key))
}

pub fn remove(state: &Path, id: &str) -> Result<Guest, String> {
    let mut known = all(state);
    let at = known.iter().position(|guest| guest.id == id || guest.name == id).ok_or("there is no such app")?;
    let gone = known.remove(at);
    save(state, &known)?;
    Ok(gone)
}

/// Who has this key, if they come from where they may.
pub fn admit(state: &Path, key: &str, from: Option<&str>) -> Option<Guest> {
    if !key.starts_with(START) {
        return None;
    }
    let hash = hashed(key);
    let guest = all(state).into_iter().find(|guest| guest.key == hash)?;
    // A page says where it is from, which its browser sees to. A program has no such place.
    (guest.page.as_deref() == from.map(|from| from.to_lowercase()).as_deref()).then_some(guest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_works_from_where_it_is_for_and_until_it_is_taken_back() {
        let state = std::env::temp_dir().join(format!("tive-guests-{}", uuid::Uuid::new_v4().simple()));
        crate::config::private_folder(&state).unwrap();
        let (tool, tool_key) = add(&state, "Deck", None, None, false).unwrap();
        let (page, page_key) = add(&state, "Board", Some("https://Example.com/app/"), None, true).unwrap();
        assert_eq!(page.page.as_deref(), Some("https://example.com"));
        assert!(!std::fs::read_to_string(file(&state)).unwrap().contains(&page_key), "the key is not kept");
        assert_eq!(admit(&state, &tool_key, None), Some(tool.clone()));
        assert_eq!(admit(&state, &tool_key, Some("https://example.com")), None);
        assert_eq!(admit(&state, &page_key, Some("https://example.com")), Some(page));
        for other in [None, Some("https://evil.example"), Some("http://example.com"), Some("null")] {
            assert_eq!(admit(&state, &page_key, other), None, "{other:?}");
        }
        remove(&state, "Deck").unwrap();
        assert_eq!(admit(&state, &tool_key, None), None);
        std::fs::remove_dir_all(&state).ok();
    }

    #[test]
    fn one_that_looks_changes_nothing_and_none_gets_at_keys() {
        let mut guest = Guest::default();
        assert!(guest.may("board") && !guest.may("terminal_type") && !guest.may("prompt"));
        guest.acts = true;
        assert!(guest.may("terminal_type"));
        for never in [
            "pair",
            "guest_add",
            "settings_set",
            "secrets",
            "secret_request",
            "plugin_set",
            "plugin_add",
            "plugin_update",
            "plugin_list",
            "agent_add",
            "browser",
            "browser_host",
        ] {
            assert!(!guest.may(never), "{never}");
        }
    }

    #[test]
    fn a_device_with_fewer_rights_gets_no_terminal_and_never_more_rights() {
        let (looks, chats) = [Rights::Looks, Rights::Chats].map(|rights| Guest::of_device("d", "Pixel", rights)).into();
        assert!(looks.may("open") && !looks.may("prompt") && !looks.may("ui_response"));
        assert!(chats.may("prompt") && chats.may("ui_response"));
        for never in
            ["terminal_input", "terminal_new", "write_file", "set_access", "settings_set", "commit", "agent_add"]
        {
            assert!(!looks.may(never) && !chats.may(never), "{never}");
        }
    }

    #[test]
    fn only_addresses_of_pages_are_taken() {
        assert_eq!(origin("http://localhost:5173/").as_deref(), Ok("http://localhost:5173"));
        for bad in [
            "example.com",
            "http://example.com",
            "file:///x",
            "https://",
            "https://a b",
            "http://localhost.evil.example",
        ] {
            assert!(origin(bad).is_err(), "{bad}");
        }
    }
}
