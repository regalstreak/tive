//! What is next to a chat: its terminals, files, and the servers it started.

use std::ops::Range;

use alacritty_terminal::grid::Scroll;
use serde_json::{Value, json};
use tive_core::gate::{Gate, Way};
use tive_core::links::Lead;
use tive_core::look;
use tive_core::terminal::{Cursor, Ink, Key, Screen, Size, Terminal, input};
use tokio::task::JoinHandle;

use crate::{App, State, draw};

/// The terminal on screen; the bridge keeps the others.
pub struct Viewed {
    id: String,
    engine: Terminal,
}

/// A port of the computer that is also one here.
pub struct Forward {
    here: u16,
    serving: JoinHandle<()>,
    foreign: bool,
}

const MOST_FORWARDS: usize = 64;
const MOST_FOREIGN: usize = 4;

impl Drop for Forward {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

fn size(call: &Value) -> Size {
    let read = |key: &str| call[key].as_u64().unwrap_or(0).clamp(2, 1000) as usize;
    Size { columns: read("columns"), lines: read("lines") }
}

/// `-1` the usual color, `-2` the background, `-3` what is picked, `-4` what was found, `-5` the one looked at, below 16 one of the sixteen, and
/// from `0x1000000` on a color of its own.
fn number(ink: Ink) -> i64 {
    match ink {
        Ink::Text => -1,
        Ink::Hit => -4,
        Ink::Shown => -5,
        Ink::Canvas => -2,
        Ink::Selection => -3,
        Ink::Named(index) => index.into(),
        Ink::Rgb(color) => 0x1_000_000 + i64::from(color),
    }
}

/// How well a color that a program chose itself has to be read, and on which background.
#[derive(Clone, Copy, Debug)]
pub struct Clear {
    paper: u32,
    least: f32,
}

impl Clear {
    pub fn read(call: &Value) -> Self {
        let paper = call["paper"].as_i64().unwrap_or(0) as u32 & 0xff_ffff;
        Self { paper, least: call["least"].as_f64().unwrap_or(1.) as f32 }
    }

    /// The colors of the sixteen were put right already.
    fn ink(self, ink: Ink, line: usize, column: usize, fills: &[(usize, Range<usize>, Ink)]) -> Ink {
        let Ink::Rgb(color) = ink else { return ink };
        let behind = fills.iter().find(|(at, columns, _)| *at == line && columns.contains(&column));
        match behind.map(|(.., ink)| *ink) {
            None | Some(Ink::Canvas) => Ink::Rgb(look::apart(color, self.paper, self.least)),
            Some(Ink::Rgb(behind)) => Ink::Rgb(look::apart(color, behind, self.least)),
            // What these look like is up to the app.
            Some(_) => ink,
        }
    }
}

fn screen(id: &str, terminal: &Terminal, clear: Option<Clear>) -> Value {
    let Screen { mut runs, fills, cursor, .. } = terminal.screen();
    if let Some(clear) = clear.filter(|clear| clear.least > 1.) {
        runs.iter_mut().for_each(|run| run.ink = clear.ink(run.ink, run.line, run.column, &fills));
    }
    let runs = runs.into_iter().map(|run| {
        let looks = [(run.bold, 1), (run.italic, 2), (run.underlined, 4), (run.dim, 8)];
        let looks: u8 = looks.into_iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
        json!([run.line, run.column, run.text, number(run.ink), looks])
    });
    let fills = fills.into_iter().map(|(line, columns, ink)| json!([line, columns.start, columns.end, number(ink)]));
    let cursor = cursor.map(|(line, column, shape)| {
        let shape = match shape {
            Cursor::Block => 0,
            Cursor::Beam => 1,
            Cursor::Underline => 2,
        };
        json!([line, column, shape])
    });
    let Size { columns, lines } = terminal.size();
    let (back, kept) = terminal.scrolled();
    json!({"t": "screen", "terminal": id, "columns": columns, "lines": lines, "cursor": cursor,
        "runs": runs.collect::<Vec<_>>(), "fills": fills.collect::<Vec<_>>(), "picked": terminal.picked(), "back": back, "kept": kept, "full": terminal.is_full_screen()})
}

impl State {
    /// Takes what the bridge says about terminals. True if the screen changed.
    pub fn terminal(&mut self, frame: &Value, updates: &mut Vec<Value>) -> bool {
        let id = frame["terminal"].as_str().unwrap_or_default();
        if frame["type"] == "terminal_started" {
            updates.push(json!({"t": "terminal_started", "terminal": id}));
            return false;
        }
        let Some(viewed) = self.viewed.as_mut().filter(|viewed| viewed.id == id) else { return false };
        if frame["type"] == "terminal_size" {
            viewed.engine.resize(size(frame));
        } else {
            if let Some(text) = viewed.engine.output(frame) {
                updates.push(json!({"t": "copied", "text": text}));
            }
            viewed.engine.look_again();
            self.replica.request(json!({"type": "terminal_got", "terminal": id}));
        }
        true
    }

    pub fn screen(&self) -> Option<Value> {
        self.viewed.as_ref().map(|viewed| screen(&viewed.id, &viewed.engine, self.clear))
    }

    /// After a new connection, which knows nothing of who looks at what.
    pub fn view_again(&mut self) {
        if let Some(viewed) = &mut self.viewed {
            let size = viewed.engine.size();
            viewed.engine = Terminal::new(size);
            let (columns, lines) = (size.columns, size.lines);
            let view = json!({"type": "terminal_view", "terminal": viewed.id, "columns": columns, "lines": lines});
            self.replica.request(view);
        }
    }

    /// What someone did in the terminal.
    fn act_in_terminal(&mut self, call: &Value) {
        let text = |key: &str| call[key].as_str().unwrap_or_default();
        let id = text("terminal");
        if call["do"] == "terminal_view" {
            let size = size(call);
            let known = self.viewed.as_mut().filter(|viewed| viewed.id == id);
            let kind = if known.is_some() { "terminal_resize" } else { "terminal_view" };
            match known {
                Some(viewed) if viewed.engine.size() == size => return,
                Some(viewed) => viewed.engine.resize(size),
                None => {
                    self.leave_terminal();
                    self.viewed = Some(Viewed { id: id.to_owned(), engine: Terminal::new(size) });
                }
            }
            let (columns, lines) = (size.columns, size.lines);
            return self.replica.request(json!({"type": kind, "terminal": id, "columns": columns, "lines": lines}));
        }
        let Some(Viewed { id, engine }) = &mut self.viewed else { return };
        let bytes = match text("do") {
            "terminal_leave" => return self.leave_terminal(),
            "terminal_picture" => {
                let picture = engine.picture(id, text("mimeType"), text("data"));
                return self.replica.request(picture);
            }
            "terminal_paste" => Some(engine.pasted(text("text"))),
            "terminal_go" => {
                match text("to") {
                    "top" => engine.term.scroll_display(Scroll::Top),
                    "end" => engine.term.scroll_display(Scroll::Bottom),
                    "up" => engine.term.scroll_display(Scroll::PageUp),
                    "down" => engine.term.scroll_display(Scroll::PageDown),
                    "command" => drop(engine.go_to_command(true)),
                    "next_command" => drop(engine.go_to_command(false)),
                    _ => {}
                }
                None
            }
            "terminal_let_go" => {
                engine.let_go();
                None
            }
            "terminal_pick_all" => {
                engine.select_all();
                None
            }
            "terminal_scroll" => {
                let lines = call["lines"].as_i64().unwrap_or(0) as i32;
                if engine.is_full_screen() {
                    let arrow = if lines > 0 { "\x1bOA" } else { "\x1bOB" };
                    Some(arrow.repeat(lines.unsigned_abs() as usize).into_bytes())
                } else {
                    engine.term.scroll_display(Scroll::Delta(lines));
                    None
                }
            }
            _ => {
                let held = |key: &str| call[key] == true;
                let key = Key {
                    name: text("key").to_owned(),
                    text: call["text"].as_str().map(str::to_owned),
                    shift: held("shift"),
                    alt: held("alt"),
                    control: held("control"),
                    command: false,
                };
                engine.term.scroll_display(Scroll::Bottom);
                engine.let_go();
                let bytes = engine.key(&key);
                // Alt puts an escape before what a key types.
                match key.text.as_deref().filter(|_| key.alt && !key.control && key.name.chars().count() == 1) {
                    Some(text) => Some([b"\x1b", text.as_bytes()].concat()),
                    None => bytes,
                }
            }
        };
        if let Some(bytes) = bytes {
            engine.typed(&bytes);
            self.replica.request(input(id, &bytes));
        }
    }

    fn leave_terminal(&mut self) {
        if let Some(viewed) = self.viewed.take() {
            self.replica.request(json!({"type": "terminal_leave", "terminal": viewed.id}));
        }
    }
}

impl App {
    pub fn terminal(&self, call: &Value) {
        let mut state = self.lock();
        state.act_in_terminal(call);
        let screen = state.screen();
        Self::flush(&mut state);
        drop(state);
        self.tell(screen.into_iter().collect());
    }

    /// What someone does with a finger on the terminal, and what came of it.
    pub fn touch(&self, call: &Value) -> Value {
        let at = (call["line"].as_i64().unwrap_or(0) as i32, call["column"].as_u64().unwrap_or(0) as usize);
        let mut state = self.lock();
        let Some(Viewed { engine, .. }) = &mut state.viewed else { return Value::Null };
        let said = match call["do"].as_str().unwrap_or_default() {
            "terminal_pick" => {
                engine.pick(at);
                json!(engine.picked().is_some())
            }
            "terminal_stretch" => {
                // Held at the edge, it goes on to what is out of sight.
                let lines = engine.size().lines as i32;
                let beyond = if at.0 < 0 { 1 } else { -i32::from(at.0 >= lines) };
                engine.term.scroll_display(Scroll::Delta(beyond));
                json!(engine.stretch((at.0.clamp(0, lines - 1), at.1), call["first"] == true))
            }
            "terminal_picked" => return json!(engine.picked_text()),
            "terminal_seek" => {
                engine.find(call["query"].as_str().unwrap_or_default().trim());
                json!(engine.found_says())
            }
            "terminal_seek_on" => {
                engine.step_found(if call["back"] == true { -1 } else { 1 });
                json!(engine.found_says())
            }
            "terminal_lead" => {
                return match engine.lead(at) {
                    Some((shown, Lead::Web(to))) => json!({"shown": shown, "to": to}),
                    Some((_, Lead::File(path, line))) => json!({"file": path, "line": line}),
                    None => Value::Null,
                };
            }
            _ => return Value::Null,
        };
        let screen = state.screen();
        drop(state);
        self.tell(screen.into_iter().collect());
        said
    }

    /// Everything on the terminal, for adding it to a message.
    pub fn terminal_text(&self) -> String {
        let state = self.lock();
        let Some(viewed) = &state.viewed else { return String::new() };
        let mut lines = vec![String::new(); viewed.engine.size().lines];
        for run in viewed.engine.screen().runs {
            let line = &mut lines[run.line];
            let gap = run.column.saturating_sub(line.chars().count());
            line.extend(std::iter::repeat_n(' ', gap));
            line.push_str(&run.text);
        }
        lines.join("\n").trim().to_owned()
    }

    /// Makes a port of the computer reachable here, and returns which it is.
    /// `foreign` if a page from elsewhere is why.
    pub fn forward(&self, port: u16, foreign: bool) -> Option<u16> {
        let state = self.lock();
        if let Some(forward) = state.forwards.get(&port) {
            return Some(forward.here);
        }
        // Or a page could use up all that the phone has.
        let foreigners = state.forwards.values().filter(|forward| forward.foreign).count();
        if state.forwards.len() >= MOST_FORWARDS || (foreign && foreigners >= MOST_FOREIGN) {
            return None;
        }
        let tunnels = state.tunnels.clone()?;
        drop(state);
        let guard = self.guard.clone();
        let serve = move |stream, way| guard.clone().serve(stream, way);
        let (here, serving) = self.runtime.block_on(tunnels.open_for(port, serve)).ok()?;
        let new = Forward { here, serving, foreign };
        // Another request of the page may have been faster.
        let mut state = self.lock();
        let here = state.forwards.entry(port).or_insert(new).here;
        self.guard.opened(here);
        Some(here)
    }

    /// Where players, pictures and downloads find a file of the computer.
    pub fn address(&self, path: &str, more: &[(&str, &str)]) -> Option<String> {
        let mut state = self.lock();
        if state.gate.is_none() {
            let way = Way::There(state.tunnels.clone()?);
            state.gate = self.runtime.block_on(Gate::open(way)).ok();
        }
        state.gate.as_ref().map(|gate| gate.address(path, more))
    }

    pub fn stop_forwarding(&self) {
        self.lock().forwards.clear();
        self.guard.forget();
    }
}

/// A `folder`, `file` or `file_saved`, ready to draw.
pub fn file(mut frame: Value) -> Value {
    frame["t"] = frame["type"].take();
    if let Some(text) = frame["text"].as_str() {
        let path = frame["path"].as_str().unwrap_or_default();
        let lines = draw::code(text, path);
        if tive_core::kind::is_page(path) {
            frame["blocks"] = draw::page(text);
        }
        frame["lines"] = lines;
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_that_programs_choose_can_be_read_on_what_is_behind_them() {
        let clear = Clear::read(&json!({"paper": -1, "least": 4.5}));
        assert_eq!(clear.paper, 0xff_ffff, "as Android has it, with a sign");
        let fills = [(0, 5..9, Ink::Rgb(0x10_1010)), (1, 0..9, Ink::Named(4))];
        let ink = |line, column| clear.ink(Ink::Rgb(0xf0_f0f0), line, column, &fills);
        let Ink::Rgb(on_paper) = ink(0, 0) else { panic!() };
        assert!(look::contrast(on_paper, 0xff_ffff) >= 4.5);
        assert_eq!(ink(0, 6), Ink::Rgb(0xf0_f0f0), "on its own dark ground it is fine");
        assert_eq!(ink(1, 2), Ink::Rgb(0xf0_f0f0));
        assert_eq!(clear.ink(Ink::Text, 0, 0, &fills), Ink::Text);
    }
}
