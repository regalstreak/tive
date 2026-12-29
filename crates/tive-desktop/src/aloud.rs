//! Reads an answer aloud, with the voice of the system, so nothing leaves the computer.

use std::io::Write as _;
use std::process::{Child, Command, Stdio};

use gpui::Context;

use crate::workspace::Workspace;

/// A voice that speaks, and stops when this is dropped.
pub struct Voice(Child);

impl Drop for Voice {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// What speaks here, which takes the text as its input: words of others never go into a command.
fn speaker() -> Command {
    // For tests, which must not wake whoever is there.
    if let Some(other) = std::env::var_os("TIVE_VOICE") {
        return Command::new(other);
    }
    #[cfg(target_os = "macos")]
    let speaker = {
        let mut say = Command::new("/usr/bin/say");
        say.args(["-f", "-"]);
        say
    };
    #[cfg(windows)]
    let speaker = {
        let mut shell = Command::new("powershell.exe");
        std::os::windows::process::CommandExt::creation_flags(&mut shell, 0x0800_0000);
        let script = "[Console]::InputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Speech; \
                      (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak([Console]::In.ReadToEnd())";
        shell.args(["-NoProfile", "-Command", script]);
        shell
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let speaker = {
        let mut say = Command::new("spd-say");
        say.args(["--wait", "--pipe-mode"]);
        say
    };
    speaker
}

impl Voice {
    pub fn is_speaking(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

pub fn speak(text: String) -> std::io::Result<Voice> {
    let mut child = speaker().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    if let Some(mut input) = child.stdin.take() {
        // Long ones are taken bit by bit.
        std::thread::spawn(move || input.write_all(text.as_bytes()));
    }
    Ok(Voice(child))
}

impl Workspace {
    /// Reads the last answer of the chat, or stops doing so.
    pub fn read_aloud(&mut self, cx: &mut Context<Self>) {
        let speaks = self.voice_aloud.take().is_some_and(|mut voice| voice.is_speaking());
        if speaks {
            return cx.notify();
        }
        let text = self.last_answer(cx).map(|(_, text)| text).unwrap_or_default();
        if text.is_empty() {
            return self.show_toast("There is no answer to read yet".into(), cx);
        }
        match speak(text) {
            Ok(voice) => {
                self.voice_aloud = Some(voice);
                self.show_toast("The same again stops it".into(), cx);
            }
            Err(_) => self.show_toast("This computer has no voice to read with".into(), cx),
        }
    }
}
