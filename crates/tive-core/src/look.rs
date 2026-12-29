//! The colors of terminals: read from the theme files of Ghostty, iTerm and VS
//! Code, and kept readable. Without one, each app uses its own.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub name: String,
    pub background: u32,
    pub foreground: u32,
    pub cursor: u32,
    pub selection: u32,
    /// The sixteen that programs call by number.
    pub ansi: Vec<u32>,
}

/// Less than this between text and what is behind it is hard to read.
const READABLE: f32 = 3.;

pub fn hex(text: &str) -> Option<u32> {
    let text = text.trim().trim_matches(['"', '\'']).trim_start_matches('#').trim_start_matches("0x");
    match text.len() {
        // `#abc`, and `#aabbccdd` with how much shows through.
        3 => {
            let short = u32::from_str_radix(text, 16).ok()?;
            Some([8, 4, 0].iter().fold(0, |all, shift| all << 8 | (short >> shift & 15) * 17))
        }
        6 => u32::from_str_radix(text, 16).ok(),
        8 => u32::from_str_radix(text.get(..6)?, 16).ok(),
        _ => None,
    }
}

/// Between two colors, a share of the way to the second.
pub fn mixed(from: u32, to: u32, share: f32) -> u32 {
    let (from, to) = (parts(from), parts(to));
    whole(std::array::from_fn(|ix| from[ix] + (to[ix] - from[ix]) * share))
}

fn parts(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (color >> shift & 255) as f32 / 255.)
}

fn whole(parts: [f32; 3]) -> u32 {
    parts.iter().fold(0, |all, part| all << 8 | (part.clamp(0., 1.) * 255.).round() as u32)
}

fn luminance(color: u32) -> f32 {
    let linear = |part: f32| if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
    let [r, g, b] = parts(color).map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1, the same, to 21, black on white.
pub fn contrast(one: u32, other: u32) -> f32 {
    let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
    one.max(other) / one.min(other)
}

/// The color, or as much lighter or darker as it takes to be read on `behind`.
pub fn readable(color: u32, behind: u32) -> u32 {
    apart(color, behind, READABLE)
}

/// The same with a contrast of one's own.
pub fn apart(color: u32, behind: u32, least: f32) -> u32 {
    if contrast(color, behind) >= least {
        return color;
    }
    let end = if luminance(behind) < 0.18 { [1.; 3] } else { [0.; 3] };
    let from = parts(color);
    let mixed = |share: f32| whole(std::array::from_fn(|ix| from[ix] + (end[ix] - from[ix]) * share));
    (1..=20).map(|step| mixed(step as f32 / 20.)).find(|color| contrast(*color, behind) >= least).unwrap_or(mixed(1.))
}

/// Well-known ones, from github.com/mbadolato/iTerm2-Color-Schemes (MIT).
pub fn known() -> Vec<Look> {
    serde_json::from_str(include_str!("../looks/looks.json")).unwrap_or_default()
}

impl Look {
    /// As a file of Ghostty, which `read` takes back.
    pub fn written(&self) -> String {
        let palette: String =
            self.ansi.iter().enumerate().map(|(ix, color)| format!("palette = {ix}=#{color:06x}\n")).collect();
        format!(
            "{palette}background = #{:06x}\nforeground = #{:06x}\ncursor-color = #{:06x}\nselection-background = #{:06x}\n",
            self.background, self.foreground, self.cursor, self.selection
        )
    }

    /// The same, with all of its colors readable on its background.
    pub fn made_readable(&self) -> Self {
        let put_right = |color: &u32| readable(*color, self.background);
        // The first one is meant to be close to a dark background, for what is drawn with it.
        let ansi = self.ansi.iter().enumerate();
        let ansi = ansi.map(|(ix, color)| if ix == 0 && self.is_dark() { *color } else { put_right(color) }).collect();
        Self { foreground: put_right(&self.foreground), ansi, ..self.clone() }
    }

    pub fn is_dark(&self) -> bool {
        luminance(self.background) < 0.18
    }

    /// A file of any of the three. `name` is what it is called unless it says so itself.
    pub fn read(name: &str, text: &str) -> Result<Self, String> {
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        let mut look = match () {
            () if trimmed.starts_with("<?xml") || trimmed.starts_with("<!DOCTYPE plist") => Self::of_iterm(trimmed),
            () if trimmed.starts_with(['{', '/']) => Self::of_code(trimmed),
            () => Self::of_ghostty(trimmed),
        }
        .ok_or("that is not a theme of Ghostty, iTerm or VS Code, or it has no colors for the terminal")?;
        if look.name.is_empty() {
            look.name = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        }
        Ok(look)
    }

    /// What was found: without all sixteen and what is behind them, it is none.
    fn made(ansi: [Option<u32>; 16], background: Option<u32>, foreground: Option<u32>) -> Option<Self> {
        let background = background?;
        // Some leave out the bright ones, which are then the usual ones.
        let ansi = (0..16).map(|ix| ansi[ix].or(ansi[ix % 8])).collect::<Option<Vec<_>>>()?;
        let foreground = foreground.unwrap_or(ansi[7]);
        Some(Self { name: String::new(), background, foreground, cursor: foreground, selection: ansi[8], ansi })
    }

    fn of_ghostty(text: &str) -> Option<Self> {
        let mut ansi = [None; 16];
        let (mut back, mut front, mut cursor, mut selection) = (None, None, None, None);
        for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
            let Some((key, value)) = line.split_once('=') else { continue };
            match key.trim() {
                "palette" => {
                    let Some((number, color)) = value.split_once('=') else { continue };
                    if let Some(slot) = number.trim().parse::<usize>().ok().and_then(|number| ansi.get_mut(number)) {
                        *slot = hex(color);
                    }
                }
                "background" => back = hex(value),
                "foreground" => front = hex(value),
                "cursor-color" => cursor = hex(value),
                "selection-background" => selection = hex(value),
                _ => {}
            }
        }
        let look = Self::made(ansi, back, front)?;
        Some(Self { cursor: cursor.unwrap_or(look.cursor), selection: selection.unwrap_or(look.selection), ..look })
    }

    /// A property list: a name, and a dictionary with the parts of its color.
    fn of_iterm(text: &str) -> Option<Self> {
        let color = |name: &str| {
            let (_, rest) = text.split_once(&format!("<key>{name}</key>"))?;
            let dict = rest.split_once("</dict>")?.0;
            let part = |name: &str| {
                let (_, rest) = dict.split_once(&format!("<key>{name} Component</key>"))?;
                let value = rest.split_once('>')?.1.split_once('<')?.0;
                value.trim().parse::<f32>().ok()
            };
            Some(whole([part("Red")?, part("Green")?, part("Blue")?]))
        };
        let ansi = std::array::from_fn(|ix| color(&format!("Ansi {ix} Color")));
        let look = Self::made(ansi, color("Background Color"), color("Foreground Color"))?;
        let cursor = color("Cursor Color").unwrap_or(look.cursor);
        Some(Self { cursor, selection: color("Selection Color").unwrap_or(look.selection), ..look })
    }

    fn of_code(text: &str) -> Option<Self> {
        const NAMES: [&str; 8] = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
        let theme: Value = serde_json::from_str(&without_comments(text)).ok()?;
        let color = |name: &str| theme["colors"][name].as_str().and_then(hex);
        let ansi = std::array::from_fn(|ix| {
            let bright = if ix < 8 { "" } else { "Bright" };
            color(&format!("terminal.ansi{bright}{}", NAMES[ix % 8]))
        });
        let back = color("terminal.background").or_else(|| color("editor.background"));
        let front = color("terminal.foreground").or_else(|| color("editor.foreground"));
        let look = Self::made(ansi, back, front)?;
        let name = theme["name"].as_str().unwrap_or_default().chars().take(60).collect();
        let cursor = color("terminalCursor.foreground").unwrap_or(look.cursor);
        let selection = color("terminal.selectionBackground").unwrap_or(look.selection);
        Some(Self { name, cursor, selection, ..look })
    }
}

/// VS Code allows comments, and a comma after the last one.
fn without_comments(text: &str) -> String {
    let (mut out, mut chars, mut quoted) = (String::with_capacity(text.len()), text.chars().peekable(), false);
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
            }
            '"' => {
                quoted = !quoted;
                out.push(c);
            }
            '/' if !quoted && chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '}' | ']' if !quoted => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &str = "# mine\npalette = 0=#101010\npalette = 1=#ff0000\npalette = 2=#00ff00\npalette = 3=#ffff00\n\
        palette = 4=#0000ff\npalette = 5=#ff00ff\npalette = 6=#00ffff\npalette = 7=#eeeeee\nbackground = #202020\n\
        foreground = dddddd\ncursor-color = #abc\n";

    #[test]
    fn themes_of_all_three_are_read() {
        let one = Look::read("Mine", GHOSTTY).unwrap();
        assert_eq!(
            (one.name.as_str(), one.background, one.foreground, one.cursor),
            ("Mine", 0x202020, 0xdddddd, 0xaabbcc)
        );
        assert_eq!((one.ansi[1], one.ansi[9], one.is_dark()), (0xff0000, 0xff0000, true));

        let names = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
        let colors: String = names.iter().map(|name| format!("\"terminal.ansi{name}\": \"#112233ff\", ")).collect();
        let code = format!(
            "// a theme\n{{\"name\": \"Two // not a comment\", \"colors\": {{{colors} \"editor.background\": \"#fff\", }}, /* end */}}"
        );
        let two = Look::read("file", &code).unwrap();
        assert_eq!(
            (two.name.as_str(), two.background, two.ansi[8], two.is_dark()),
            ("Two // not a comment", 0xffffff, 0x112233, false)
        );

        let part = |name: &str| {
            format!(
                "<key>{name}</key><dict><key>Blue Component</key><real>1</real><key>Green Component</key><real>0.5</real><key>Red Component</key><real>0</real></dict>"
            )
        };
        let all: String =
            (0..16).map(|ix| part(&format!("Ansi {ix} Color"))).chain([part("Background Color")]).collect();
        let three = Look::read("iTerm", &format!("<?xml version=\"1.0\"?><plist><dict>{all}</dict></plist>")).unwrap();
        assert_eq!((three.background, three.ansi[15]), (0x0080ff, 0x0080ff));
    }

    #[test]
    fn one_that_is_written_down_comes_back() {
        for look in known() {
            assert_eq!(Look::read(&look.name, &look.written()).unwrap(), look);
        }
    }

    #[test]
    fn those_built_in_are_whole() {
        let all = known();
        assert!(all.len() >= 12 && all.iter().all(|look| look.ansi.len() == 16 && !look.name.is_empty()));
        assert!(all.iter().any(Look::is_dark) && !all.iter().all(Look::is_dark));
    }

    #[test]
    fn what_is_no_theme_says_so() {
        for text in ["", "hello", "{\"colors\": {}}", "<?xml version=\"1.0\"?><plist/>", "background = #000"] {
            assert!(Look::read("x", text).is_err(), "{text}");
        }
    }

    #[test]
    fn colors_that_cannot_be_read_are_put_right_and_others_left_alone() {
        assert_eq!(readable(0xff7b7b, 0x000000), 0xff7b7b);
        for (color, behind) in [(0x0000aa, 0x000000), (0xffff00, 0xffffff), (0x222222, 0x202020)] {
            assert!(contrast(readable(color, behind), behind) >= READABLE);
        }
    }
}
