//! What people have from other terminals: where their settings are, and those of iTerm
//! and kitty in the words of Ghostty, which `setup.rs` understands.

use std::path::{Path, PathBuf};

use crate::setup::{Coming, coming};

/// The settings of an app that was found here.
pub struct Found {
    pub app: &'static str,
    pub path: PathBuf,
}

/// Those there are on this computer. Only looks whether the files are there.
pub fn found() -> Vec<Found> {
    let home = std::env::var_os("TIVE_TRY_HOME").map(PathBuf::from).or_else(std::env::home_dir).unwrap_or_default();
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let places = [
        ("Ghostty", home.join("Library/Application Support/com.mitchellh.ghostty/config")),
        ("Ghostty", config.join("ghostty/config")),
        ("iTerm", home.join("Library/Preferences/com.googlecode.iterm2.plist")),
        ("kitty", config.join("kitty/kitty.conf")),
        ("tmux", home.join(".tmux.conf")),
        ("tmux", config.join("tmux/tmux.conf")),
    ];
    let mut found: Vec<Found> = Vec::new();
    for (app, path) in places {
        let has_any = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() > 0);
        if has_any && !found.iter().any(|one| one.app == app) {
            found.push(Found { app, path });
        }
    }
    found
}

/// What a file of any of them would bring. Asks `plutil` of the system for one of iTerm, which is not text.
pub fn read(path: &Path) -> Coming {
    if path.extension().is_some_and(|ending| ending == "plist") {
        let text = std::process::Command::new("/usr/bin/plutil")
            .args(["-convert", "xml1", "-o", "-", "--"])
            .arg(path)
            .output()
            .map(|ran| String::from_utf8_lossy(&ran.stdout).into_owned());
        return of_iterm(&text.unwrap_or_default());
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    if path.file_name().is_some_and(|name| name == "kitty.conf") { of_kitty(&text) } else { coming(&text) }
}

/// The dictionaries right inside of a piece of a property list.
fn dicts(text: &str) -> Vec<&str> {
    let (mut all, mut depth, mut begin, mut at) = (Vec::new(), 0, 0, 0);
    while let Some(next) = text[at..].find('<') {
        let here = at + next;
        if text[here..].starts_with("<dict>") {
            if depth == 0 {
                begin = here;
            }
            depth += 1;
        } else if text[here..].starts_with("</dict>") {
            depth -= 1;
            if depth == 0 {
                all.push(&text[begin..here]);
            }
            // The end of what this is in.
            if depth < 0 {
                break;
            }
        }
        at = here + 1;
    }
    all
}

fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let rest = text.split_once(&format!("<key>{key}</key>"))?.1.trim_start();
    if rest.starts_with("<true/>") {
        return Some("true");
    }
    if rest.starts_with("<false/>") {
        return Some("false");
    }
    Some(rest.split_once('>')?.1.split_once('<')?.0.trim())
}

/// The profile that new windows have.
fn of_iterm(text: &str) -> Coming {
    let Some((_, profiles)) = text.split_once("<key>New Bookmarks</key>") else { return Coming::default() };
    let profiles = dicts(profiles);
    let usual = value(text, "Default Bookmark Guid");
    let profile = profiles.iter().find(|one| value(one, "Guid") == usual).or(profiles.first());
    let Some(profile) = profile else { return Coming::default() };
    let mut lines = String::new();
    // “JetBrainsMono-Regular 13”
    if let Some((font, size)) = value(profile, "Normal Font").and_then(|font| font.rsplit_once(' ')) {
        lines += &format!("font-family = {font}\nfont-size = {size}\n");
    }
    let shape = match value(profile, "Cursor Type") {
        Some("0") => "underline",
        Some("1") => "bar",
        _ => "block",
    };
    lines += &format!("cursor-style = {shape}\n");
    if let Some(blinks) = value(profile, "Blinking Cursor") {
        lines += &format!("cursor-style-blink = {blinks}\n");
    }
    if let Some(copies) = value(text, "CopySelection") {
        lines += &format!("copy-on-select = {copies}\n");
    }
    let mut coming = coming(&lines);
    let name = value(profile, "Name").unwrap_or("iTerm");
    let whole = format!("<?xml version=\"1.0\"?><plist>{profile}</dict></plist>");
    coming.look = tive_core::look::Look::read(name, &whole).ok().map(|look| (format!("iTerm {name}"), look.written()));
    coming
}

fn of_kitty(text: &str) -> Coming {
    let mut lines = String::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let Some((key, value)) = line.split_once(char::is_whitespace) else { continue };
        let value = value.trim();
        let line = match key {
            "font_family" => format!("font-family = {value}"),
            "font_size" => format!("font-size = {value}"),
            "cursor_shape" => format!("cursor-style = {}", if value == "beam" { "bar" } else { value }),
            "cursor_blink_interval" => format!("cursor-style-blink = {}", !value.starts_with('0')),
            "copy_on_select" => format!("copy-on-select = {}", value != "no"),
            "background" | "foreground" => format!("{key} = {value}"),
            "cursor" => format!("cursor-color = {value}"),
            "selection_background" => format!("selection-background = {value}"),
            "map" => {
                let Some((keys, action)) = value.split_once(char::is_whitespace) else { continue };
                let action = match action.trim() {
                    "new_tab" => "new_tab",
                    "new_os_window" => "new_window",
                    "next_tab" => "next_tab",
                    "previous_tab" => "previous_tab",
                    "close_tab" => "close_tab",
                    "launch --location=vsplit" => "new_split:right",
                    "launch --location=hsplit" => "new_split:down",
                    "neighboring_window left" => "goto_split:left",
                    "neighboring_window right" => "goto_split:right",
                    "neighboring_window up" => "goto_split:up",
                    "neighboring_window down" => "goto_split:down",
                    "toggle_layout stack" => "toggle_split_zoom",
                    "no_op" => "unbind",
                    other => other,
                };
                format!("keybind = {keys}={action}")
            }
            _ => match key.strip_prefix("color").and_then(|number| number.parse::<u8>().ok()) {
                Some(number) => format!("palette = {number}={value}"),
                None => format!("{key} = {value}"),
            },
        };
        lines += &(line + "\n");
    }
    coming(&lines)
}

/// A font as this system calls it: some apps write “JetBrainsMono-Regular” for JetBrains Mono.
pub fn known_font(name: &str, all: &[String]) -> Option<String> {
    let squeezed = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let (whole, family) = (squeezed(name), squeezed(name.split('-').next().unwrap_or(name)));
    let find = |wanted: &str| all.iter().find(|one| squeezed(one) == *wanted).cloned();
    find(&whole).or_else(|| find(&family))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_profile_of_iterm_is_taken_with_its_colors() {
        let color = |name: &str, red: &str| {
            format!(
                "<key>{name}</key><dict><key>Red Component</key><real>{red}</real><key>Green Component</key><real>0</real><key>Blue Component</key><real>0</real></dict>"
            )
        };
        let colors: String = (0..16).map(|ix| color(&format!("Ansi {ix} Color"), "0.5")).collect();
        let profile = |guid: &str, font: &str| {
            format!(
                "<dict><key>Name</key><string>{guid}</string><key>Guid</key><string>{guid}</string><key>Normal Font</key><string>{font}</string><key>Cursor Type</key><integer>1</integer><key>Blinking Cursor</key><true/>{colors}{}</dict>",
                color("Background Color", "0")
            )
        };
        let text = format!(
            "<?xml version=\"1.0\"?><plist><dict><key>CopySelection</key><false/><key>Default Bookmark Guid</key><string>B</string><key>New Bookmarks</key><array>{}{}</array><key>Other</key><dict/></dict></plist>",
            profile("A", "Monaco 12"),
            profile("B", "JetBrainsMono-Regular 14")
        );
        let coming = of_iterm(&text);
        assert_eq!(
            coming.settings,
            [
                "terminal-font = JetBrainsMono-Regular",
                "terminal-larger = 2",
                "terminal-cursor = line",
                "terminal-blinks = on",
                "terminal-selects = off"
            ]
        );
        let (name, look) = coming.look.unwrap();
        assert!(name == "iTerm B" && look.contains("palette = 1=#800000") && look.contains("background = #000000"));
        assert_eq!(of_iterm("nothing"), Coming::default());
    }

    #[test]
    fn kitty_is_understood() {
        let colors: String = (0..8).map(|ix| format!("color{ix} #11223{ix}\n")).collect();
        let coming = of_kitty(&format!(
            "# mine\nfont_family Fira Code\nfont_size 13.0\ncursor_shape beam\ncursor_blink_interval 0\nmap ctrl+a>c new_tab\nbackground #101010\nforeground #eeeeee\n{colors}"
        ));
        assert_eq!(
            coming.settings,
            ["terminal-font = Fira Code", "terminal-larger = 1", "terminal-cursor = line", "terminal-blinks = off"]
        );
        assert_eq!(coming.file, "ctrl-a c = project-tab\n");
        assert!(coming.look.is_some());
    }

    #[test]
    fn a_font_is_found_by_what_other_apps_call_it() {
        let all = ["JetBrains Mono", "Menlo", "Fira Code"].map(str::to_owned);
        assert_eq!(known_font("JetBrainsMono-Regular", &all).as_deref(), Some("JetBrains Mono"));
        assert_eq!(known_font("Menlo-Regular", &all).as_deref(), Some("Menlo"));
        assert_eq!(known_font("Monaco", &all), None);
    }
}
