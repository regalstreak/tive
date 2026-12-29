//! What helps to find out what is wrong, as text to send to someone: versions,
//! what runs, and the end of the log. Without keys, names of folders of the
//! home, or anything that was said in a chat.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::{State, text_of, translate};

const LOG: usize = 120;

/// What a project is called can be private as well. Where Tive keeps things is not.
fn without_paths(text: &str) -> String {
    let mut parts = text.split("~/");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        // Names have spaces too, so rather a word too many than one too few.
        let end = part.find(|c| "\"'(),;\n".contains(c)).unwrap_or(part.len());
        out.push_str(if part.starts_with(".tivecode") { "~/" } else { "~/…" });
        out.push_str(if part.starts_with(".tivecode") { part } else { &part[end..] });
    }
    out
}

/// Without what is private: the home, the user, and whatever looks like a key.
fn cleaned(text: &str, home: &str, user: &str) -> String {
    let text = if home.len() > 1 { without_paths(&text.replace(home, "~")) } else { text.to_owned() };
    let text = if user.len() > 2 { text.replace(user, "me") } else { text };
    let is_key = |word: &str| {
        let plain: String = word.chars().filter(char::is_ascii_alphanumeric).collect();
        let has = |test: fn(&char) -> bool| plain.chars().any(|c| test(&c));
        plain.len() >= 24 && has(char::is_ascii_digit) && has(char::is_ascii_alphabetic)
    };
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars().chain(['\n']) {
        if c.is_ascii_alphanumeric() || "-_.+=".contains(c) {
            word.push(c);
            continue;
        }
        out.push_str(if is_key(&word) { "…" } else { &word });
        word.clear();
        out.push(c);
    }
    out.pop();
    out
}

impl State {
    pub(super) fn report(&self) -> String {
        let mut said = String::new();
        let up = self.started.elapsed().as_secs() / 60;
        let system = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        writeln!(said, "Tive {} on {system}, up {up} min, {}", env!("CARGO_PKG_VERSION"), self.config.owner).ok();
        let busy = self.sessions.values().filter(|session| session.busy).count();
        let count = |value: Value, key: &str| value[key].as_array().map_or(0, Vec::len);
        writeln!(
            said,
            "{} apps connected, {} chats open ({busy} working), {} terminals, {} pages, {} views",
            self.connections.len(),
            self.sessions.len(),
            count(self.shells.wire(), "terminals"),
            count(self.pages.wire(), "pages"),
            count(self.plugins.views(), "views"),
        )
        .ok();
        if let Some(all) = crate::servers::may_read_all() {
            writeln!(
                said,
                "macOS lets it read {}",
                if all { "all files" } else { "protected folders only once asked" }
            )
            .ok();
        }
        for (what, allowed) in crate::permits::all().into_iter().skip(1) {
            let may = allowed.map_or("not asked yet", |allowed| if allowed { "allowed" } else { "not allowed" });
            writeln!(said, "macOS, {what}: {may}").ok();
        }
        said.push_str("\nAgents\n");
        for kind in translate::KINDS {
            let how = match (self.programs.get(kind.id), self.catalogs.get(kind.id).and_then(|c| c.problem.as_ref())) {
                (None, _) => continue,
                (_, Some(problem)) => problem.clone(),
                (Some(_), None) => "ready".into(),
            };
            writeln!(said, "  {}: {how}", kind.name).ok();
        }
        let wrong = self.plugins.wire();
        for plugin in wrong["plugins"].as_array().into_iter().flatten() {
            if let Some(problem) = plugin["problem"].as_str() {
                writeln!(said, "  Plugin {}: {}", text_of(plugin, "name"), problem.lines().next().unwrap_or_default())
                    .ok();
            }
        }
        said.push_str("\nLog\n");
        for line in crate::logged(LOG) {
            writeln!(said, "  {line}").ok();
        }
        let home = std::env::home_dir().unwrap_or_default();
        let user = home.file_name().unwrap_or_default().to_string_lossy().into_owned();
        cleaned(&said, &home.to_string_lossy(), &user)
    }

    pub(super) fn report_frame(&self, id: &Value) -> Value {
        json!({"type": "report", "id": id, "text": self.report()})
    }
}

#[cfg(test)]
mod tests {
    use super::cleaned;

    #[test]
    fn nothing_private_is_in_a_report() {
        let text = "token=3f9a1c7e5b2d4f6a8c0e1b3d5f7a9c2e at /Users/ann/dev/shop by ann, port 8787, v0.1.1";
        let clean = cleaned(text, "/Users/ann", "ann");
        assert_eq!(clean, "… at ~/…, port 8787, v0.1.1");
        let log = "log: /Users/ann/.tivecode/bridge.log (cwd: /Users/ann/dev/secret plan, x)";
        assert_eq!(cleaned(log, "/Users/ann", "ann"), "log: ~/.tivecode/bridge.log (cwd: ~/…, x)");
        assert_eq!(cleaned("a normal line stays as it is\n", "/", ""), "a normal line stays as it is\n");
    }
}
