//! What keys and the mouse send to a program in a terminal.

use alacritty_terminal::term::TermMode;

/// A key that was pressed: its name, such as `up` or `a`, and what it types.
#[derive(Clone, Debug, Default)]
pub struct Key {
    pub name: String,
    pub text: Option<String>,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub command: bool,
}

impl Key {
    /// What it sends, as xterm has it. None is for the app.
    pub(crate) fn bytes(&self, mode: TermMode) -> Option<Vec<u8>> {
        let app_cursor = mode.contains(TermMode::APP_CURSOR);
        if self.command {
            // The Mac's own ways to move and delete in a line.
            return match &*self.name {
                "left" => Some(b"\x01".to_vec()),
                "right" => Some(b"\x05".to_vec()),
                "backspace" => Some(b"\x15".to_vec()),
                _ => None,
            };
        }
        if let Some(bytes) = self.told_apart(mode) {
            return Some(bytes);
        }
        let modifier = 1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.control);
        let arrow = |letter: char| match modifier {
            1 if app_cursor => format!("\x1bO{letter}"),
            1 => format!("\x1b[{letter}"),
            _ => format!("\x1b[1;{modifier}{letter}"),
        };
        let tilde =
            |number: u8| if modifier == 1 { format!("\x1b[{number}~") } else { format!("\x1b[{number};{modifier}~") };
        let text = match &*self.name {
            "left" if self.alt => "\x1bb".into(),
            "right" if self.alt => "\x1bf".into(),
            "backspace" if self.alt => "\x1b\x7f".into(),
            "up" => arrow('A'),
            "down" => arrow('B'),
            "right" => arrow('C'),
            "left" => arrow('D'),
            "home" => arrow('H'),
            "end" => arrow('F'),
            "pageup" => tilde(5),
            "pagedown" => tilde(6),
            "delete" => tilde(3),
            "insert" => tilde(2),
            // The first four are older than the others.
            name @ ("f1" | "f2" | "f3" | "f4") => {
                let letter = char::from(b'P' + name.as_bytes()[1] - b'1');
                if modifier == 1 { format!("\x1bO{letter}") } else { format!("\x1b[1;{modifier}{letter}") }
            }
            name if function(name).is_some() => tilde(function(name)?),
            "enter" if self.alt => "\x1b\r".into(),
            "enter" => "\r".into(),
            "tab" if self.shift => "\x1b[Z".into(),
            "tab" if self.control => return None,
            "tab" => "\t".into(),
            "escape" => "\x1b".into(),
            "backspace" => "\x7f".into(),
            "space" if self.control => "\0".into(),
            letter if self.control && letter.len() == 1 => {
                let code = letter.as_bytes()[0].to_ascii_uppercase();
                return matches!(code, b'@'..=b'_').then(|| vec![code - b'@']);
            }
            // Alt and a letter, where that types no other letter.
            _ if self.alt => format!("\x1b{}", self.letter()?),
            _ => self.text.clone()?,
        };
        Some(text.into_bytes())
    }

    /// What is printed on the key, with Shift.
    fn letter(&self) -> Option<String> {
        let name = if self.name == "space" { " " } else { &*self.name };
        (name.chars().count() == 1).then(|| if self.shift { name.to_uppercase() } else { name.to_owned() })
    }

    /// Keys that are the same as others in the old way, for programs that ask to have them told
    /// apart: `CSI number ; modifiers u`, as Kitty has it. So Shift and Return can be a new line.
    fn told_apart(&self, mode: TermMode) -> Option<Vec<u8>> {
        let all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
        if !all && !mode.contains(TermMode::DISAMBIGUATE_ESC_CODES) {
            return None;
        }
        let modifier = 1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.control);
        let number = match &*self.name {
            // These stay as they are alone, or a program that died would leave one unable to type.
            "enter" if all || modifier > 1 => 13,
            "tab" if all || modifier > 1 => 9,
            "backspace" if all || modifier > 1 => 127,
            "escape" => 27,
            "space" if all || self.alt || self.control => 32,
            name if name.chars().count() == 1 && (all || self.alt || self.control) => {
                u32::from(name.to_lowercase().chars().next()?)
            }
            _ => return None,
        };
        let text = self.text.as_ref().filter(|_| all && mode.contains(TermMode::REPORT_ASSOCIATED_TEXT));
        let text = text.filter(|text| !text.chars().any(char::is_control));
        let text = text.map(|text| text.chars().map(|c| u32::from(c).to_string()).collect::<Vec<_>>().join(":"));
        Some(
            match (modifier, text) {
                (_, Some(text)) => format!("\x1b[{number};{modifier};{text}u"),
                (1, None) => format!("\x1b[{number}u"),
                _ => format!("\x1b[{number};{modifier}u"),
            }
            .into_bytes(),
        )
    }
}

/// F5 and further, by their old numbers.
fn function(name: &str) -> Option<u8> {
    let number: usize = name.strip_prefix('f')?.parse().ok()?;
    [15, 17, 18, 19, 20, 21, 23, 24].get(number.checked_sub(5)?).copied()
}

/// What a mouse does to a program that wants to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
    /// Moved, with a button held or none.
    Move,
    /// The wheel, by one line.
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    pub press: Press,
    /// 0 is left, 1 the middle, 2 right. None if none is held.
    pub button: Option<u8>,
    pub line: usize,
    pub column: usize,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

impl Mouse {
    /// None if the program does not want this.
    pub fn bytes(&self, mode: TermMode) -> Option<Vec<u8>> {
        let wants = match self.press {
            Press::Move if self.button.is_some() => mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
            Press::Move => mode.contains(TermMode::MOUSE_MOTION),
            _ => mode.intersects(TermMode::MOUSE_MODE),
        };
        if !wants {
            return None;
        }
        let button = match self.press {
            Press::WheelUp => 64,
            Press::WheelDown => 65,
            Press::Move => 32 + self.button.unwrap_or(3),
            Press::Down | Press::Up => self.button?,
        };
        let held = 4 * u8::from(self.shift) + 8 * u8::from(self.alt) + 16 * u8::from(self.control);
        let (column, line) = (self.column + 1, self.line + 1);
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if self.press == Press::Up { 'm' } else { 'M' };
            return Some(format!("\x1b[<{};{column};{line}{end}", button + held).into_bytes());
        }
        // The old way has one byte for each, and does not say which button was let go.
        let button = if self.press == Press::Up { 3 } else { button };
        let place = |n: usize| u8::try_from(n + 32).ok();
        Some([b"\x1b[M", &[32 + button + held, place(column)?, place(line)?][..]].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_send_what_programs_expect() {
        let key = |name: &str| Key { name: name.into(), ..Key::default() };
        let plain = |key: Key| key.bytes(TermMode::NONE).unwrap();
        assert_eq!(plain(Key { control: true, ..key("c") }), [3]);
        assert_eq!(plain(key("up")), b"\x1b[A");
        assert_eq!(plain(Key { shift: true, ..key("right") }), b"\x1b[1;2C");
        assert_eq!(plain(Key { alt: true, ..key("left") }), b"\x1bb");
        assert_eq!(plain(Key { command: true, ..key("backspace") }), [0x15]);
        assert_eq!(Key { command: true, ..key("k") }.bytes(TermMode::NONE), None);
        assert_eq!(key("up").bytes(TermMode::APP_CURSOR).unwrap(), b"\x1bOA");
        assert_eq!((plain(key("f1")), plain(key("f12"))), (b"\x1bOP".to_vec(), b"\x1b[24~".to_vec()));
        assert_eq!(plain(Key { shift: true, ..key("f5") }), b"\x1b[15;2~");
    }

    #[test]
    fn other_keys_are_as_in_xterm() {
        let key = |name: &str| Key { name: name.into(), ..Key::default() };
        let plain = |key: Key| String::from_utf8(key.bytes(TermMode::NONE).unwrap()).unwrap();
        assert_eq!([plain(key("f1")), plain(key("f5")), plain(key("f12"))], ["\x1bOP", "\x1b[15~", "\x1b[24~"]);
        assert_eq!(plain(Key { shift: true, ..key("f3") }), "\x1b[1;2R");
        assert_eq!(plain(Key { alt: true, ..key("b") }), "\x1bb");
        assert_eq!(plain(Key { alt: true, shift: true, ..key("b") }), "\x1bB");
        assert!(key("f13").bytes(TermMode::NONE).is_none());
    }

    #[test]
    fn keys_are_told_apart_for_programs_that_ask() {
        let mode = TermMode::DISAMBIGUATE_ESC_CODES;
        let key = |name: &str| Key { name: name.into(), text: Some(name.into()), ..Key::default() };
        let said = |key: Key, mode| String::from_utf8(key.bytes(mode).unwrap()).unwrap();
        assert_eq!(said(Key { shift: true, ..key("enter") }, mode), "\x1b[13;2u");
        assert_eq!(
            [said(key("enter"), mode), said(key("escape"), mode), said(key("a"), mode)],
            ["\r", "\x1b[27u", "a"]
        );
        assert_eq!(said(Key { control: true, ..key("i") }, mode), "\x1b[105;5u");
        assert_eq!(said(key("a"), mode | TermMode::REPORT_ALL_KEYS_AS_ESC), "\x1b[97u");
        let all = mode | TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::REPORT_ASSOCIATED_TEXT;
        assert_eq!(said(Key { shift: true, text: Some("A".into()), ..key("a") }, all), "\x1b[97;2;65u");
        assert_eq!(Key { command: true, ..key("k") }.bytes(all), None);
    }

    #[test]
    fn the_mouse_is_told_as_the_program_wants_it() {
        let mouse =
            |press, button| Mouse { press, button, line: 4, column: 9, shift: false, alt: false, control: true };
        let click = mouse(Press::Down, Some(0));
        assert_eq!(click.bytes(TermMode::NONE), None);
        assert_eq!(click.bytes(TermMode::MOUSE_REPORT_CLICK).unwrap(), [27, b'[', b'M', 48, 42, 37]);
        let mode = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
        assert_eq!(mouse(Press::Up, Some(2)).bytes(mode).unwrap(), b"\x1b[<18;10;5m");
        assert_eq!(mouse(Press::Move, Some(0)).bytes(mode).unwrap(), b"\x1b[<48;10;5M");
        assert_eq!(mouse(Press::Move, None).bytes(mode), None);
        assert_eq!(mouse(Press::WheelDown, None).bytes(mode).unwrap(), b"\x1b[<81;10;5M");
    }
}
