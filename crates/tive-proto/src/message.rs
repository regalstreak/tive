use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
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
        }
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
