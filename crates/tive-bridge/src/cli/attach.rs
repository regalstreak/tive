//! `tive terminal attach ID`: a terminal of Tive in the one that this is typed in,
//! also one of another computer. It goes on there when this one leaves, or its
//! connection is lost. As a block of Tive it puts terminals of several computers
//! beside each other.

use std::io::{IsTerminal as _, Write as _};

use anyhow::{Context as _, bail, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt as _;

use super::bridge::Bridge;
use super::out::Out;
use crate::failure::{Code, Failure};

/// Ctrl-], as in telnet: no program that people use wants it.
const LEAVE: u8 = 0x1d;

/// The terminal here, as programs want it, until this is dropped.
struct Raw(#[cfg(unix)] libc::termios);

#[cfg(unix)]
impl Raw {
    fn start() -> anyhow::Result<Self> {
        // SAFETY: both only touch the value they are given.
        unsafe {
            let mut now: libc::termios = std::mem::zeroed();
            ensure!(libc::tcgetattr(0, &mut now) == 0, "this is no terminal");
            let mut raw = now;
            libc::cfmakeraw(&mut raw);
            ensure!(libc::tcsetattr(0, libc::TCSANOW, &raw) == 0, "this terminal cannot be used");
            Ok(Self(now))
        }
    }
}

#[cfg(unix)]
impl Drop for Raw {
    fn drop(&mut self) {
        // What a program there turned on would stay: the mouse, pastes that are marked, another screen, no cursor.
        let calm = "\x1b[?1049l\x1b[?1000;1002;1003;1006;1004;2004;1l\x1b[<u\x1b[?25h\x1b[0m\r\n";
        std::io::stdout().write_all(calm.as_bytes()).ok();
        std::io::stdout().flush().ok();
        // SAFETY: as above.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
    }
}

#[cfg(unix)]
fn size() -> (u16, u16) {
    let mut size = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: it only fills in the value.
    let asked = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) };
    if asked == 0 && size.ws_col > 0 { (size.ws_col, size.ws_row) } else { (80, 24) }
}

/// Leaves out what a program asks the terminal: the bridge there has answered, and an
/// answer from here would be typed into the program.
#[derive(Default)]
struct Questions {
    held: Vec<u8>,
}

impl Questions {
    fn without(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.held);
        all.extend_from_slice(bytes);
        let mut out = Vec::with_capacity(all.len());
        let mut at = 0;
        while at < all.len() {
            if all[at] != 0x1b {
                out.push(all[at]);
                at += 1;
                continue;
            }
            let rest = &all[at..];
            let Some(length) = sequence(rest) else {
                // Not all of it is here yet. One that never ends is no sequence.
                if rest.len() < 4096 {
                    self.held = rest.to_vec();
                    return out;
                }
                out.push(0x1b);
                at += 1;
                continue;
            };
            if !asks(&rest[..length]) {
                out.extend_from_slice(&rest[..length]);
            }
            at += length;
        }
        out
    }
}

/// How long the sequence at the start is. None if its end is missing.
fn sequence(bytes: &[u8]) -> Option<usize> {
    match bytes.get(1)? {
        b'[' => bytes[2..].iter().position(|byte| (0x40..=0x7e).contains(byte)).map(|end| end + 3),
        b']' | b'P' | b'_' | b'^' | b'X' => {
            let ends = |at: &usize| bytes[*at] == 7 || (bytes[*at] == 0x1b && bytes.get(at + 1) == Some(&b'\\'));
            (2..bytes.len()).find(ends).map(|at| if bytes[at] == 7 { at + 1 } else { at + 2 })
        }
        _ => Some(2),
    }
}

fn asks(sequence: &[u8]) -> bool {
    let Some(last) = sequence.last() else { return false };
    match sequence[1] {
        b'[' => {
            let inner = &sequence[2..sequence.len() - 1];
            match last {
                b'c' | b'n' => true,
                b'p' => inner.ends_with(b"$"),
                b'u' => inner.starts_with(b"?"),
                b'q' => inner.starts_with(b">"),
                b't' => matches!(
                    inner.split(|byte| *byte == b';').next(),
                    Some(b"14" | b"16" | b"18" | b"19" | b"20" | b"21")
                ),
                _ => false,
            }
        }
        // A colour, or the clipboard.
        b']' => sequence.windows(2).any(|part| part[0] == b';' && part[1] == b'?'),
        b'P' => matches!(sequence.get(2), Some(b'$' | b'+')),
        _ => false,
    }
}

#[cfg(not(unix))]
pub async fn run(_: Bridge, _: String, _: &Out) -> anyhow::Result<()> {
    bail!(Failure::new(Code::Conflict, "not on Windows yet"))
}

#[cfg(unix)]
pub async fn run(mut bridge: Bridge, id: String, out: &Out) -> anyhow::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    if super::far::is_agent() {
        bail!(Failure::new(Code::NotAllowed, "this is for a person; use: tive terminal read, send and key"));
    }
    let is_person = std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !out.json;
    ensure!(is_person, Failure::new(Code::Conflict, "this has to be typed in a terminal"));
    if std::env::var("TIVE_TERMINAL").is_ok_and(|own| own == id) {
        bail!(Failure::new(Code::Conflict, "that is this terminal itself"));
    }
    let mut resized = signal(SignalKind::window_change())?;
    let mut hung_up = signal(SignalKind::hangup())?;
    let mut ended = signal(SignalKind::terminate())?;
    let where_ = |size: (u16, u16)| json!({"columns": size.0, "lines": size.1});
    let ask = |kind: &str, more: Value| {
        let mut command = json!({"type": kind, "terminal": id});
        for (key, value) in more.as_object().into_iter().flatten() {
            command[key] = value.clone();
        }
        command
    };
    let raw = Raw::start()?;
    let mut last_size = size();
    print!("\x1b[2J\x1b[H");
    bridge.say(ask("terminal_view", where_(last_size))).await?;
    let (mut keys, mut typed) = (tokio::io::stdin(), vec![0; 64 << 10]);
    let mut questions = Questions::default();
    let mut write = |bytes: &[u8]| -> std::io::Result<()> {
        let mut screen = std::io::stdout().lock();
        screen.write_all(bytes)?;
        screen.flush()
    };
    let mut lost = false;
    let why = loop {
        tokio::select! {
            read = keys.read(&mut typed) => {
                let count = read.unwrap_or(0);
                let leaves = typed[..count].iter().position(|byte| *byte == LEAVE);
                let text = &typed[..leaves.unwrap_or(count)];
                // What is typed into nothing would come later, and somewhere else.
                if !text.is_empty() && !lost {
                    bridge.say(ask("terminal_input", json!({"data": BASE64_STANDARD.encode(text)}))).await?;
                }
                if count == 0 || leaves.is_some() {
                    break "It goes on without you.";
                }
            }
            frame = bridge.hear() => {
                let frame = match frame {
                    Ok(Some(frame)) => frame,
                    Err(_) if bridge.is_far() => {
                        if !std::mem::replace(&mut lost, true) {
                            write(b"\r\n\x1b[0;7m The connection was lost. Trying again; Ctrl-] leaves. \x1b[0m")?;
                        }
                        continue;
                    }
                    Ok(None) | Err(_) => break "Tive went away. The terminal goes on without it.",
                };
                if std::mem::take(&mut lost) {
                    // All of it again, as nobody knows how much of it came.
                    write(b"\x1bc")?;
                    questions = Questions::default();
                    bridge.say(ask("terminal_view", where_(last_size))).await?;
                }
                match frame["type"].as_str().unwrap_or_default() {
                    "terminal_output" if frame["terminal"] == *id => {
                        let bytes = BASE64_STANDARD.decode(frame["data"].as_str().unwrap_or_default())?;
                        if frame["reset"] == true {
                            write(b"\x1bc")?;
                        }
                        write(&questions.without(&bytes))?;
                        bridge.say(ask("terminal_got", json!({}))).await?;
                    }
                    "terminals" => {
                        let all = frame["terminals"].as_array().context("no terminals")?;
                        if !all.iter().any(|one| one["id"] == *id) {
                            break "It was closed.";
                        }
                    }
                    _ => {}
                }
            }
            _ = resized.recv() => {
                if size() != last_size {
                    last_size = size();
                    bridge.say(ask("terminal_resize", where_(last_size))).await?;
                }
            }
            _ = hung_up.recv() => break "",
            _ = ended.recv() => break "",
        }
    };
    drop(raw);
    println!("{why}");
    // A read of the keyboard cannot be taken back, and would keep this from ending.
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_asks_is_left_out_also_in_pieces() {
        let text = b"a\x1b[31mred\x1b[6nb\x1b[>c\x1b]11;?\x07c\x1b]0;title\x07\x1b[?25l\x1b[?2026$p\x1bP+q544e\x1b\\d\x1b[?1049h\x1b[?u\x1b[2;5H\x1b7";
        let wanted = b"a\x1b[31mredbc\x1b]0;title\x07\x1b[?25ld\x1b[?1049h\x1b[2;5H\x1b7";
        assert_eq!(Questions::default().without(text), wanted);
        for size in [1, 2, 3, 7] {
            let mut questions = Questions::default();
            let out: Vec<u8> = text.chunks(size).flat_map(|part| questions.without(part)).collect();
            assert_eq!(out, wanted, "in pieces of {size}");
        }
    }
}
