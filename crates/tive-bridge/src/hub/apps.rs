//! What is asked of a window, by the name of the action: `tive action`. The bridge
//! only passes it on, to the app whose window was in front last.

use serde_json::{Value, json};

use super::{State, text_of};

impl State {
    /// `app_host` says that there is a window, `action {action?}` is for one, and
    /// `app_answer` is what came of it. Without an action, all are listed.
    pub(super) fn app_command(&mut self, conn: u64, command: &Value) -> bool {
        let kind = text_of(command, "type");
        if !matches!(kind, "app_host" | "action" | "app_answer") {
            return false;
        }
        let latest = self.connections.iter().map(|(id, connection)| (connection.app, *id)).max();
        let (count, host) = latest.unwrap_or_default();
        let Some(connection) = self.connections.get_mut(&conn) else { return true };
        match kind {
            // One on another computer has windows of its own, for its own user.
            "app_host" if connection.local => connection.app = count + 1,
            "action" => {
                let why = match () {
                    () if !connection.local => "only on the computer itself",
                    () if count == 0 => "no window of Tive is open on this computer",
                    () => {
                        let by_agent = !text_of(command, "sid").is_empty();
                        let ask = json!({"type": "app_ask", "from": conn, "id": command["id"],
                            "action": text_of(command, "action"), "byAgent": by_agent});
                        self.send(host, &ask);
                        return true;
                    }
                };
                let code = if count == 0 { "away" } else { "not_allowed" };
                let error = json!({"type": "error", "cmd": kind, "id": command["id"], "message": why, "code": code});
                self.send(conn, &error);
            }
            "app_answer" if connection.app > 0 => {
                if let Some(from) = command["from"].as_u64() {
                    self.send(from, command);
                }
            }
            _ => {}
        }
        true
    }
}
