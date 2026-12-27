use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

/// Stands before what Tive tells an agent by itself.
pub const NOTICE: &str = "[From Tive] ";

/// What the user typed, without what Tive added for the agent below it.
pub fn typed(text: &str) -> &str {
    text.split_once(&format!("\n\n{NOTICE}")).map_or(text, |(typed, _)| typed.trim_end())
}

/// Before the files that `tive show` puts into a chat, each in a line of its own.
pub const SHOWN: &str = "Shown to the user:";

/// A file for the user: where it is on the computer, and its size in bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub path: String,
    pub size: u64,
}

/// One display-ready transcript row. Clients draw it; they never parse agent
/// output themselves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: Role,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub thinking: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_path: Option<String>,
    #[serde(default)]
    pub tool_command: Option<String>,
    #[serde(default)]
    pub tool_diff: String,
    #[serde(default)]
    pub tool_result: String,
    #[serde(default)]
    pub is_streaming: bool,
    /// Who said or did it, in a chat that went from one agent to another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

impl ChatMessage {
    pub fn new(id: impl Into<String>, role: Role) -> Self {
        Self {
            id: id.into(),
            role,
            text: String::new(),
            thinking: String::new(),
            attachments: Vec::new(),
            tool_name: None,
            tool_path: None,
            tool_command: None,
            tool_diff: String::new(),
            tool_result: String::new(),
            is_streaming: false,
            agent: None,
        }
    }

    /// Another agent was started with it: `tive agent ..`.
    pub fn starts_agents(&self) -> bool {
        let by_command = self.tool_command.as_deref().is_some_and(|command| command.contains("tive agent "));
        let by_name = self.tool_name.as_deref().is_some_and(|name| name.ends_with("agent_run"));
        self.role == Role::Tool && (by_command || by_name)
    }

    /// The files it put into the chat for the user: `tive show ..`.
    pub fn shows(&self) -> Vec<Shown> {
        let by_command = self.tool_command.as_deref().is_some_and(|command| command.contains("tive show "));
        let by_name = self.tool_name.as_deref().is_some_and(|name| name.ends_with("file_show"));
        if self.role != Role::Tool || !(by_command || by_name) {
            return Vec::new();
        }
        let lines = self.tool_result.lines().skip_while(|line| line.trim() != SHOWN).skip(1);
        let files = lines.map_while(|line| {
            let (size, path) = line.strip_prefix("- ")?.split_once(" bytes: ")?;
            Some(Shown { path: path.trim().to_owned(), size: size.parse().ok()? })
        });
        files.collect()
    }

    /// What Tive told the agent by itself, in one line. Nobody typed it.
    pub fn notice(&self) -> Option<&str> {
        let text = self.text.strip_prefix(NOTICE).filter(|_| self.role == Role::User)?;
        text.lines().next()
    }

    /// A tool that made a picture, which is an answer rather than work on the way to one.
    pub fn is_picture(&self) -> bool {
        let name = self.tool_name.as_deref().unwrap_or_default().to_lowercase();
        let makes = name.contains("image") && ["gen", "create", "edit", "draw"].iter().any(|verb| name.contains(verb));
        self.role == Role::Tool && makes && !self.attachments.is_empty()
    }
}

/// An attachment by reference. The bytes stay in the session file and are
/// fetched by `blob` when a client actually shows them, so opening a chat full
/// of screenshots costs nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub mime_type: String,
    /// `<message id>/<index of the content part>`
    #[serde(default)]
    pub blob: String,
    /// Length of the base64 payload.
    #[serde(default)]
    pub size: usize,
    #[serde(default)]
    pub is_text: bool,
    /// The base64 payload, only when it is sent inline.
    #[serde(default)]
    pub data: String,
    /// Where the payload sits in the session file.
    #[serde(skip)]
    pub file_range: Option<(u64, u64)>,
}
