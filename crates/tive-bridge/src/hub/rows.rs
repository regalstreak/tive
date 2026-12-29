//! The list of chats, for apps that take what changed in it: `rows {rows[], gone[]}`. All of it is some
//! 50 KB with a hundred chats, and it changes whenever a chat begins or ends to work.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::{State, frame, text_of};

/// Rows by the id of their chat.
pub(super) type Listed = Arc<BTreeMap<String, Value>>;

/// What is new or different, and the ids of what is not there any more. Nothing if all is the same.
fn changes(before: &Listed, now: &Listed) -> Option<Value> {
    let rows: Vec<_> = now.iter().filter(|(sid, row)| before.get(*sid) != Some(row)).map(|(_, row)| row).collect();
    let gone: Vec<_> = before.keys().filter(|sid| !now.contains_key(*sid)).collect();
    (!rows.is_empty() || !gone.is_empty()).then(|| json!({"type": "rows", "rows": rows, "gone": gone}))
}

impl State {
    /// Tells everyone that chats came, went or are different.
    pub(super) fn broadcast_list(&mut self) {
        let list = self.session_list();
        let rows = list["sessions"].as_array().into_iter().flatten();
        let now: Listed = Arc::new(rows.map(|row| (text_of(row, "sid").to_owned(), row.clone())).collect());
        let all = frame(&list);
        // Most were told the same before.
        let mut made: Vec<(Listed, Option<super::Frame>)> = Vec::new();
        for connection in self.connections.values_mut() {
            let takes = connection.guest.is_none() && connection.who.as_ref().is_some_and(|who| who.can("rows"));
            let before = connection.listed.take();
            if takes {
                connection.listed = Some(now.clone());
            }
            let Some(before) = before.filter(|_| takes) else {
                connection.sender.send(all.clone()).ok();
                continue;
            };
            let known = made.iter().find(|(one, _)| Arc::ptr_eq(one, &before)).map(|(_, told)| told.clone());
            let told = known.unwrap_or_else(|| {
                let told = changes(&before, &now).map(|changed| frame(&changed));
                made.push((before, told.clone()));
                told
            });
            if let Some(told) = told {
                connection.sender.send(told).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_told() {
        let list = |rows: &[(&str, bool)]| -> Listed {
            Arc::new(rows.iter().map(|(sid, busy)| ((*sid).to_owned(), json!({"sid": sid, "busy": busy}))).collect())
        };
        let before = list(&[("a", false), ("b", false), ("c", false)]);
        assert_eq!(changes(&before, &before), None);
        let told = changes(&before, &list(&[("a", false), ("b", true), ("d", false)])).unwrap();
        assert_eq!(told["rows"], json!([{"sid": "b", "busy": true}, {"sid": "d", "busy": false}]));
        assert_eq!(told["gone"], json!(["c"]));
    }
}
