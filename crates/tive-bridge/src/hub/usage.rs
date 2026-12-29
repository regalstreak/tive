//! What is left of the plan of each agent, as it last said, and what all chats
//! cost, day by day.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{State, now_ms, translate};

/// So many days of costs are kept.
const DAYS: usize = 400;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Plan {
    /// When it said so, in milliseconds.
    at: i64,
    limits: Vec<Value>,
    /// With the account, if there are several.
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    /// By agent.
    plans: BTreeMap<String, Plan>,
    /// Dollars by day (`2026-12-28`), and in it by agent.
    costs: BTreeMap<String, BTreeMap<String, f64>>,
}

#[derive(Default)]
pub(super) struct Usage {
    file: PathBuf,
    book: Book,
}

fn day(back: i64) -> String {
    (chrono::Local::now() - chrono::Duration::days(back)).format("%Y-%m-%d").to_string()
}

/// What a chat cost since it last said. It counts from nothing again when its agent starts anew.
fn since(before: Option<f64>, now: f64) -> f64 {
    match before {
        Some(before) if now >= before => now - before,
        _ => now,
    }
}

impl Usage {
    pub(super) fn load(file: PathBuf) -> Self {
        let book = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        Self { file, book }
    }

    fn save(&self) {
        let body = serde_json::to_vec(&self.book).unwrap_or_default();
        if let Err(error) = crate::config::write_private(&self.file, &body) {
            crate::log!("could not save what was used: {error}");
        }
    }

    /// Whether that is news.
    pub(super) fn said(&mut self, agent: &str, name: &str, limits: &[Value]) -> bool {
        if limits.is_empty() {
            return false;
        }
        let plan = self.book.plans.entry(agent.to_owned()).or_default();
        plan.at = now_ms();
        if plan.limits == limits && plan.name == name {
            return false;
        }
        plan.limits = limits.to_vec();
        plan.name = name.to_owned();
        self.save();
        true
    }

    pub(super) fn cost(&mut self, agent: &str, before: Option<f64>, now: f64) {
        let more = since(before, now);
        if !more.is_finite() || more <= 0. {
            return;
        }
        *self.book.costs.entry(day(0)).or_default().entry(agent.to_owned()).or_default() += more;
        while self.book.costs.len() > DAYS {
            self.book.costs.pop_first();
        }
        self.save();
    }

    /// The costs of the last days, of which today is one.
    fn costs(&self, days: i64) -> Value {
        let from = day(days - 1);
        let mut by: BTreeMap<&str, f64> = BTreeMap::new();
        for costs in self.book.costs.range(from..).map(|(_, costs)| costs) {
            costs.iter().for_each(|(agent, cost)| *by.entry(agent).or_default() += cost);
        }
        json!({"all": by.values().sum::<f64>(), "agents": by})
    }

    pub(super) fn wire(&self) -> Value {
        let plans = self.book.plans.iter().map(|(agent, plan)| {
            let name = translate::KINDS.iter().find(|kind| kind.id == agent).map_or(&**agent, |kind| kind.name);
            let name = if plan.name.is_empty() { name } else { &plan.name };
            json!({"agent": agent, "name": name, "at": plan.at, "limits": plan.limits})
        });
        json!({"type": "usage", "plans": plans.collect::<Vec<_>>(),
            "cost": {"today": self.costs(1), "week": self.costs(7), "month": self.costs(30)}})
    }
}

impl State {
    pub(super) fn limits_said(&mut self, agent: &str, name: &str, limits: &[Value]) {
        if self.used.said(agent, name, limits) {
            self.broadcast(&self.used.wire());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costs_add_up_over_chats_and_new_starts() {
        assert_eq!((since(None, 0.5), since(Some(0.5), 0.75), since(Some(2.), 0.25)), (0.5, 0.25, 0.25));
        let file = std::env::temp_dir().join(format!("tive-usage-{}.json", uuid::Uuid::new_v4()));
        let mut usage = Usage::load(file.clone());
        usage.cost("claude", None, 0.5);
        usage.cost("claude", Some(0.5), 0.75);
        usage.cost("pi", None, 0.25);
        usage.cost("pi", Some(0.25), 0.25);
        let limits = [json!({"name": "Week", "used": 0.4})];
        assert!(
            usage.said("claude", "Claude Code", &limits)
                && !usage.said("claude", "Claude Code", &limits)
                && !usage.said("claude", "", &[])
        );
        let wire = Usage::load(file.clone()).wire();
        assert_eq!(
            (&wire["cost"]["today"]["all"], &wire["cost"]["week"]["agents"]["claude"]),
            (&json!(1.), &json!(0.75))
        );
        assert_eq!(
            (&wire["plans"][0]["name"], &wire["plans"][0]["limits"][0]["used"]),
            (&json!("Claude Code"), &json!(0.4))
        );
        std::fs::remove_file(file).unwrap();
    }
}
