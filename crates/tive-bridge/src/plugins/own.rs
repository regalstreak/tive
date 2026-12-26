//! Plugins of our own that are part of this program. They speak the same protocol as any
//! other, over the same pipes, and know nothing that others could not.

mod files;
mod table;
mod viewer;

use std::collections::BTreeMap;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// By id, with what others have in their `plugin.json`.
pub const ALL: &[(&str, &str)] =
    &[("files", include_str!("own/files.json")), ("viewer", include_str!("own/viewer.json"))];

/// What a program hears, or does later by itself.
enum Heard {
    Frame(Value),
    /// Something that took a while is done, in this view.
    Later(String, Box<dyn FnOnce(&mut dyn Shown) + Send>),
    End,
}

/// To Tive, and to ourselves for later.
#[derive(Clone)]
struct Out {
    view: String,
    later: Sender<Heard>,
}

impl Out {
    fn say(&self, frame: &Value) {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{frame}").and_then(|()| out.flush()).ok();
    }

    /// Asks Tive for something, whose answer does not matter.
    fn ask(&self, method: &str, mut params: Value) {
        params["view"] = self.view.as_str().into();
        self.say(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn toast(&self, text: &str) {
        self.ask("toast", json!({"text": text}));
    }

    /// Does something slow beside all else, and something with what came of it after that.
    fn slowly<T: Send + 'static, S: 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut S, T) + Send + 'static,
    ) {
        let out = self.clone();
        std::thread::spawn(move || {
            let done = work();
            let then = move |shown: &mut dyn Shown| {
                if let Some(shown) = shown.any().downcast_mut::<S>() {
                    then(shown, done);
                }
            };
            out.later.send(Heard::Later(out.view.clone(), Box::new(then))).ok();
        });
    }
}

/// One view of ours.
trait Shown {
    fn any(&mut self) -> &mut dyn std::any::Any;
    /// `tree`, and what else `show` can say.
    fn draw(&mut self) -> Value;
    fn event(&mut self, action: &Value, value: &Value);
    fn rows(&mut self, _list: &str, _from: usize, _count: usize) -> Vec<Value> {
        Vec::new()
    }
    fn call(&mut self, method: &str, params: &Value) -> Result<Value, String>;
    fn visible(&mut self, _on: bool, _wide: bool) {}
}

/// What a view was opened with.
struct About {
    params: Value,
    project: PathBuf,
    kept: Value,
    wide: bool,
}

/// Runs one of ours until Tive goes.
pub fn run(id: &str) -> anyhow::Result<()> {
    let (later, heard): (Sender<Heard>, Receiver<Heard>) = channel();
    let reading = later.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(frame) = serde_json::from_str(&line) {
                reading.send(Heard::Frame(frame)).ok();
            }
        }
        reading.send(Heard::End).ok();
    });
    let mut views: BTreeMap<String, Box<dyn Shown>> = BTreeMap::new();
    let make = |view: &str, about: About| -> Box<dyn Shown> {
        let out = Out { view: view.to_owned(), later: later.clone() };
        match id {
            "files" => Box::new(files::Files::open(about, out)),
            _ => Box::new(viewer::Viewer::open(about, out)),
        }
    };
    let show = |id: &str, view: &mut Box<dyn Shown>| {
        let mut params = view.draw();
        params["view"] = id.into();
        let out = Out { view: id.to_owned(), later: later.clone() };
        out.say(&json!({"jsonrpc": "2.0", "method": "show", "params": params}));
    };
    while let Ok(heard) = heard.recv() {
        let frame = match heard {
            Heard::End => break,
            Heard::Later(id, then) => {
                if let Some(view) = views.get_mut(&id) {
                    then(&mut **view);
                    show(&id, view);
                }
                continue;
            }
            Heard::Frame(frame) => frame,
        };
        let params = &frame["params"];
        let name = params["view"].as_str().unwrap_or_default().to_owned();
        let mut answer = Ok(Value::Null);
        match frame["method"].as_str().unwrap_or_default() {
            "open" => {
                let about = About {
                    params: params["params"].clone(),
                    project: params["project"].as_str().unwrap_or_default().into(),
                    kept: params["kept"].clone(),
                    wide: params["wide"] != false,
                };
                let mut view = make(&name, about);
                show(&name, &mut view);
                views.insert(name, view);
            }
            "close" => drop(views.remove(&name)),
            "event" => {
                if let Some(view) = views.get_mut(&name) {
                    view.event(&params["action"], &params["value"]);
                    show(&name, view);
                }
            }
            "visible" => {
                if let Some(view) = views.get_mut(&name) {
                    view.visible(params["visible"] == true, params["wide"] != false);
                    show(&name, view);
                }
            }
            "rows" => {
                let (from, count) = (number(&params["from"]), number(&params["count"]));
                let rows = views
                    .get_mut(&name)
                    .map(|view| view.rows(params["list"].as_str().unwrap_or_default(), from, count));
                answer = Ok(json!({"rows": rows.unwrap_or_default()}));
            }
            "call" => {
                let method = params["method"].as_str().unwrap_or_default();
                answer = match views.get_mut(&name) {
                    Some(view) => {
                        let done = view.call(method, &params["params"]);
                        show(&name, view);
                        done
                    }
                    // Without a view, for as long as it takes to answer.
                    None => {
                        let project = params["project"].as_str().unwrap_or_default().into();
                        let about = About { params: params["params"].clone(), project, kept: Value::Null, wide: true };
                        make("", about).call(method, &params["params"])
                    }
                };
            }
            _ => {}
        }
        if !frame["id"].is_null() && !frame["method"].is_null() {
            let mut said = json!({"jsonrpc": "2.0", "id": frame["id"]});
            match answer {
                Ok(result) => said["result"] = result,
                Err(why) => said["error"] = json!({"code": -32000, "message": why}),
            }
            Out { view: String::new(), later: later.clone() }.say(&said);
        }
    }
    Ok(())
}

fn number(value: &Value) -> usize {
    value.as_u64().unwrap_or_default() as usize
}

/// `1.2 MB`
fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 999.5 && unit < UNITS.len() - 1 {
        (value, unit) = (value / 1000., unit + 1);
    }
    if unit == 0 || value >= 100. {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `12,345`
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// How long ago, as short as can be, or the day.
fn when(time: Option<SystemTime>) -> String {
    let Some(time) = time else { return String::new() };
    let ago = time.elapsed().unwrap_or_default().as_secs();
    match ago {
        0..60 => "now".into(),
        60..3600 => format!("{}m", ago / 60),
        3600..86_400 => format!("{}h", ago / 3600),
        86_400..604_800 => format!("{}d", ago / 86_400),
        _ => {
            let since = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
            let date = chrono::DateTime::from_timestamp(since, 0).map(|date| date.with_timezone(&chrono::Local));
            date.map(|date| date.format("%-d %b %Y").to_string()).unwrap_or_default()
        }
    }
}

/// What would act on whoever shows it, or hide something, becomes something to see.
fn plain(text: &str) -> String {
    let shown = |c: char| match c {
        '\n' | '\t' => c,
        '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'),
        '\u{7f}' => '\u{2421}',
        // Turns the direction of what follows, which can make a name look like another.
        '\u{80}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => '\u{fffd}',
        c => c,
    };
    text.replace("\r\n", "\n").chars().map(shown).collect()
}

/// Moves something to where the system keeps what was thrown away.
pub fn trash(path: &Path) -> Result<(), String> {
    if path.symlink_metadata().is_err() {
        return Err("it is not there any more".into());
    }
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    return trash::delete(path).map_err(|why| why.to_string());
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    Err("this system has no such place".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_is_easy_to_read_and_does_nothing() {
        assert_eq!((size(999), size(1500), size(123_400_000)), ("999 bytes".into(), "1.5 KB".into(), "123 MB".into()));
        assert_eq!((grouped(5), grouped(1234), grouped(150_000)), ("5".into(), "1,234".into(), "150,000".into()));
        assert_eq!(plain("\x1b[31mred\x07\r\nb\u{202e}c"), "␛[31mred␇\nb\u{fffd}c");
    }
}
