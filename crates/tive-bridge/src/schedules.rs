//! "At this cadence, start a new chat in this folder and send this prompt."

use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::write_private;
use crate::cron::{Cron, describe, to_cron};
use crate::now_ms;
use crate::transcript::string;

const MIN_PERIOD_MS: i64 = 5 * 60_000;
/// Scheduled runs at once, so nine o'clock doesn't starve interactive chats.
const MAX_CONCURRENT: usize = 2;
/// Counting manual runs too: a client stuck in a loop must not start agents,
/// which cost money, without bound.
const HARD_MAX_CONCURRENT: usize = 4;
const MANUAL_COOLDOWN_MS: i64 = 10_000;
/// A run missed while the bridge was down still happens if it was this recent.
const CATCH_UP_MS: i64 = 30 * 60_000;
const MAX_HISTORY: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub cron: String,
    pub tz: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub model: Option<Value>,
    #[serde(default)]
    pub thinking_level: Option<String>,
    pub enabled: bool,
    /// Whoever knows this may start it, by the address that has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub last_run_at: Option<i64>,
    #[serde(default)]
    pub last_sid: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
    /// Newest first.
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(skip)]
    due_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    at: i64,
    sid: Option<String>,
    status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// What a schedule waits for that has no time.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// With this label, or any if that is empty.
    Issue(String),
}

/// `on issue`, `on issue LABEL` or `on webhook`, as it is kept where the cron is otherwise.
fn on_event(cadence: &str) -> Option<Result<String>> {
    let rest = cadence.trim().strip_prefix("on ").or_else(|| cadence.trim().strip_prefix("On "))?;
    let (what, label) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
    let label = label.trim();
    Some(match (&*what.to_lowercase(), label) {
        ("webhook", "") => Ok("on webhook".into()),
        ("issue", label) if label.chars().count() <= 50 && !label.chars().any(char::is_control) => {
            Ok(format!("on issue {label}").trim_end().to_owned())
        }
        _ => Err(anyhow::anyhow!("it can wait “on issue”, “on issue LABEL” or “on webhook”")),
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Reason {
    Due,
    /// Something happened that it waits for.
    Event,
    Manual,
}

pub struct Schedules {
    path: PathBuf,
    list: Vec<Schedule>,
    /// When it was last looked, to notice a clock that was put back.
    seen: DateTime<Utc>,
}

impl Schedule {
    fn zone(&self) -> Tz {
        self.tz.parse().unwrap_or(Tz::UTC)
    }

    fn next_after(&self, from: DateTime<Utc>) -> Option<i64> {
        Some(Cron::parse(&self.cron).ok()?.next(self.zone(), from)?.timestamp_millis())
    }

    /// Validates what a client sent. Errors are shown to the user as they are.
    fn from_input(input: &Value, existing: Option<&Schedule>) -> Result<Self> {
        let text = |key| string(input, key).map(str::trim).filter(|v| !v.is_empty());
        let name = text("name").context("give the schedule a name")?;
        ensure!(name.chars().count() <= 80, "name is too long");
        let prompt = text("prompt").context("give the schedule a prompt to run")?;
        ensure!(prompt.chars().count() <= 20_000, "prompt is too long");
        // A client that edits a schedule sends its `cron` back; `cadence` is a
        // preset the user just picked.
        let when = text("cadence").or_else(|| text("cron")).unwrap_or_default();
        let event = on_event(when).transpose()?;
        let cron = event.clone().map_or_else(|| to_cron(when), Ok)?;
        let tz = text("tz")
            .map(str::to_owned)
            .or_else(|| existing.map(|e| e.tz.clone()))
            .or_else(|| iana_time_zone::get_timezone().ok())
            .unwrap_or_else(|| "UTC".into());
        let zone: Tz = tz.parse().ok().with_context(|| format!("unknown timezone: {tz}"))?;
        let mut first = None;
        if event.is_none() {
            let parsed = Cron::parse(&cron)?;
            let next = parsed.next(zone, Utc::now()).context("that cadence never comes around")?;
            if let Some(second) = parsed.next(zone, next) {
                let period = (second - next).num_milliseconds();
                ensure!(period >= MIN_PERIOD_MS, "a schedule can run at most every {} minutes", MIN_PERIOD_MS / 60_000);
            }
            first = Some(next.timestamp_millis());
        }
        let hook = (cron == "on webhook").then(|| {
            // Never one that a client made up, which could be guessed.
            let known = existing.and_then(|e| e.hook.clone());
            known.unwrap_or_else(|| format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()))
        });
        let model = input.get("model").and_then(|m| {
            let id = string(m, "modelId")?;
            let label = string(m, "label").unwrap_or(id);
            Some(json!({"agent": string(m, "agent"), "provider": string(m, "provider").unwrap_or_default(), "modelId": id,
                "label": label}))
        });
        let existing = existing.cloned();
        let kept = existing.as_ref();
        Ok(Self {
            id: kept.map(|e| e.id.clone()).or_else(|| text("id").map(str::to_owned)).unwrap_or_else(new_id),
            name: name.to_owned(),
            prompt: prompt.to_owned(),
            cron,
            tz,
            cwd: text("cwd").map(str::to_owned).or_else(|| kept?.cwd.clone()),
            model: model.or_else(|| kept?.model.clone()),
            thinking_level: text("thinkingLevel").map(str::to_owned).or_else(|| kept?.thinking_level.clone()),
            enabled: input["enabled"] != false,
            created_at: kept.map_or_else(now_ms, |e| e.created_at),
            last_run_at: kept.and_then(|e| e.last_run_at),
            last_sid: kept.and_then(|e| e.last_sid.clone()),
            last_status: kept.and_then(|e| e.last_status.clone()),
            due_at: first,
            hook,
            runs: existing.map(|e| e.runs).unwrap_or_default(),
        })
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Schedules {
    pub fn load(path: PathBuf) -> Self {
        let mut list = Vec::new();
        if let Ok(raw) = std::fs::read(&path) {
            match serde_json::from_slice::<Value>(&raw) {
                Ok(stored) => {
                    let entries = stored.get("schedules").unwrap_or(&stored).as_array().cloned().unwrap_or_default();
                    for entry in entries {
                        let known = serde_json::from_value::<Schedule>(entry.clone()).ok();
                        match Schedule::from_input(&entry, known.as_ref()) {
                            Ok(schedule) => list.push(schedule),
                            Err(e) => crate::log!("schedules: dropping unusable entry {}: {e}", entry["name"]),
                        }
                    }
                }
                Err(e) => crate::log!("schedules: {} is not valid JSON, starting empty: {e}", path.display()),
            }
            crate::log!("schedules: loaded {}", list.len());
        }
        let caught_up = Utc::now() - chrono::Duration::milliseconds(CATCH_UP_MS);
        for schedule in &mut list {
            // Never earlier than what already ran.
            let ran = schedule.last_run_at.and_then(DateTime::from_timestamp_millis).unwrap_or(caught_up);
            // Or, by a clock that was wrong, not yet.
            let ran = if ran > Utc::now() { caught_up } else { ran };
            schedule.due_at = schedule.next_after(caught_up.max(ran));
        }
        list.sort_by_key(|s| s.created_at);
        Self { path, list, seen: Utc::now() }
    }

    fn save(&self) {
        let body = json!({"version": 1, "schedules": self.list});
        let body = serde_json::to_vec_pretty(&body).unwrap_or_default();
        if let Err(e) = write_private(&self.path, &body) {
            crate::log!("schedules: save failed: {e}");
        }
    }

    /// Where they run.
    pub fn folders(&self) -> impl Iterator<Item = PathBuf> {
        self.list.iter().filter_map(|schedule| schedule.cwd.as_ref().map(PathBuf::from))
    }

    /// For the apps, with the address of those that have one. It is of this computer alone.
    pub fn wire(&self, port: u16) -> Value {
        let one = |schedule: &Schedule| {
            let mut wire = wire(schedule);
            wire["address"] = schedule.hook.as_ref().map(|hook| format!("http://127.0.0.1:{port}/hook/{hook}")).into();
            wire
        };
        self.list.iter().map(one).collect()
    }

    pub fn get(&self, id: &str) -> Option<&Schedule> {
        self.list.iter().find(|s| s.id == id)
    }

    /// Those that wait for something to be looked for: which, where, and for what.
    pub fn waiting(&self) -> Vec<(String, Option<String>, Event)> {
        let waits = self.list.iter().filter(|schedule| schedule.enabled);
        let issue = |schedule: &Schedule| schedule.cron.strip_prefix("on issue").map(|l| Event::Issue(l.trim().into()));
        waits.filter_map(|one| Some((one.id.clone(), one.cwd.clone(), issue(one)?))).collect()
    }

    pub fn any_waits(&self) -> bool {
        self.list.iter().any(|schedule| schedule.enabled)
    }

    pub fn waits_for_issues(&self) -> bool {
        !self.waiting().is_empty()
    }

    /// The one that an address starts.
    pub fn hook(&self, secret: &str) -> Option<String> {
        let is_it = |schedule: &&Schedule| {
            schedule.enabled && schedule.hook.as_deref().is_some_and(|hook| crate::config::same_token(hook, secret))
        };
        self.list.iter().find(is_it).map(|schedule| schedule.id.clone())
    }

    pub fn put(&mut self, input: &Value) -> Result<Value> {
        let at = string(input, "id").and_then(|id| self.list.iter().position(|s| s.id == id));
        let schedule = Schedule::from_input(input, at.map(|ix| &self.list[ix]))?;
        let saved = wire(&schedule);
        match at {
            Some(ix) => self.list[ix] = schedule,
            None => self.list.push(schedule),
        }
        self.save();
        Ok(saved)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|s| s.id != id);
        let removed = self.list.len() < before;
        if removed {
            self.save();
        }
        removed
    }

    /// Ids that should run now.
    pub fn take_due(&mut self) -> Vec<String> {
        self.due_at(Utc::now())
    }

    fn due_at(&mut self, now: DateTime<Utc>) -> Vec<String> {
        // The clock was put back, as after a wrong start. What was planned by the
        // wrong one could be years away.
        if std::mem::replace(&mut self.seen, now) - now > chrono::Duration::minutes(2) {
            self.list.iter_mut().for_each(|schedule| schedule.due_at = None);
        }
        let mut due = Vec::new();
        for schedule in self.list.iter_mut().filter(|s| s.enabled) {
            let Some(at) = schedule.due_at.filter(|at| *at <= now.timestamp_millis()) else {
                if schedule.due_at.is_none() {
                    schedule.due_at = schedule.next_after(now);
                }
                continue;
            };
            schedule.due_at = schedule.next_after(now);
            if now.timestamp_millis() - at > CATCH_UP_MS {
                crate::log!("schedule \"{}\": missed by too long, skipping to the next run", schedule.name);
            } else {
                due.push(schedule.id.clone());
            }
        }
        due
    }

    /// Why a run must not start now, if it mustn't.
    pub fn refusal(&mut self, id: &str, reason: Reason, is_busy: impl Fn(&str) -> bool) -> Option<&'static str> {
        let active = self.list.iter().filter_map(|s| s.last_sid.as_deref()).filter(|sid| is_busy(sid)).count();
        let schedule = self.get(id)?;
        if active >= HARD_MAX_CONCURRENT {
            return Some("too many runs already active");
        }
        // What happens elsewhere can happen as often as it likes.
        if reason != Reason::Due {
            let recent = schedule.last_run_at.is_some_and(|at| (0..MANUAL_COOLDOWN_MS).contains(&(now_ms() - at)));
            if recent || reason == Reason::Manual {
                return recent.then_some("just ran, try again in a moment");
            }
        }
        let previous = schedule.last_sid.clone().filter(|sid| is_busy(sid));
        if previous.is_some() {
            if reason == Reason::Due {
                self.record(id, "skipped", previous, None);
            }
            return Some("previous run still going");
        }
        if active >= MAX_CONCURRENT {
            if reason == Reason::Due {
                self.record(id, "skipped", None, None);
            }
            return Some("too many scheduled runs at once");
        }
        None
    }

    pub fn record(&mut self, id: &str, status: &str, sid: Option<String>, error: Option<String>) {
        let Some(schedule) = self.list.iter_mut().find(|s| s.id == id) else { return };
        let at = now_ms();
        schedule.last_run_at = Some(at);
        schedule.last_status = Some(status.to_owned());
        if sid.is_some() {
            schedule.last_sid = sid.clone();
        }
        schedule.runs.insert(0, Run { at, sid, status: status.to_owned(), error });
        schedule.runs.truncate(MAX_HISTORY);
        self.save();
    }
}

/// A schedule plus what the apps show about it.
fn wire(schedule: &Schedule) -> Value {
    let mut wire = serde_json::to_value(schedule).unwrap_or_default();
    // Not `cadence`: that is an input, and a client sending this object back
    // would be handing us prose.
    wire["cadenceLabel"] = match schedule.cron.strip_prefix("on ") {
        Some("webhook") => "On a webhook".into(),
        Some("issue") => "On a new issue".into(),
        Some(issue) => format!("On an issue labelled {}", issue.trim_start_matches("issue ")).into(),
        None => describe(&schedule.cron).into(),
    };
    wire["nextRunAt"] = schedule.enabled.then(|| schedule.next_after(Utc::now())).flatten().into();
    wire
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_was_wrong_does_not_stop_schedules() {
        let path = std::env::temp_dir().join(format!("tive-schedules-{}.json", new_id()));
        let mut schedules = Schedules::load(path.clone());
        schedules.put(&json!({"name": "a", "prompt": "x", "cadence": "5m", "tz": "UTC"})).unwrap();
        let now = Utc::now();
        let later = |minutes: i64| now + chrono::Duration::minutes(minutes);
        assert_eq!(schedules.due_at(later(6)).len(), 1);
        // The clock says it is years later, and is then put right.
        schedules.due_at(later(5 * 365 * 24 * 60));
        assert!(schedules.due_at(later(7)).is_empty());
        assert_eq!(schedules.due_at(later(13)).len(), 1, "it goes on as before");
        // The same when it ran by the wrong clock before a restart.
        let id = schedules.list[0].id.clone();
        schedules.list[0].last_run_at = Some(later(5 * 365 * 24 * 60).timestamp_millis());
        schedules.save();
        let mut again = Schedules::load(path.clone());
        assert!(again.refusal(&id, Reason::Manual, |_| false).is_none());
        assert_eq!(again.due_at(now).len(), 1);
        std::fs::remove_file(path).unwrap();
    }
}
