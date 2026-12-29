//! What the user chose in Settings, kept in `~/.tivecode/desktop.json`.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use gpui::{App, Global};
use serde::{Deserialize, Serialize};

use crate::projects::Look;

const RECENT_MODELS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Dark,
    Light,
}

/// The last choices for one agent.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choices {
    /// Provider, id and label.
    pub model: Option<(String, String, String)>,
    pub thinking: Option<String>,
    pub access: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub appearance: Appearance,
    /// Which of `theme::ACCENTS`.
    pub accent: usize,
    pub text_size: f32,
    /// It was started before.
    pub welcomed: bool,
    /// What the app speaks; empty is English.
    pub language: String,
    pub notifications: bool,
    /// What is heard when an agent needs the user, and when one is done. Of `sound::ALL`.
    pub sound_needs: String,
    pub sound_done: String,
    /// Brings the quick window from any app; none if empty.
    pub quick_key: String,
    /// A mark in the menu bar, with what waits.
    pub menu_bar: bool,
    /// The titles of chats can be found with that of the system.
    pub spotlight: bool,
    /// The icon in the Dock says how many chats wait for the user.
    pub counts_on_icon: bool,
    /// Return inserts a line and command-return sends.
    pub send_with_command: bool,
    pub sidebar_hidden: bool,
    /// Agents may use the browser beside the chat.
    pub agents_browse: bool,
    /// `system` for that of the Mac; what the bridge has chosen if empty.
    pub dictation: String,
    /// Programs in the terminal may change the clipboard.
    pub terminals_copy: bool,
    /// Of the terminal; the usual one if empty.
    pub terminal_font: String,
    /// So much larger than usual its text is.
    pub terminal_larger: f32,
    /// How tall its lines are, as a share of the text.
    pub terminal_line: f32,
    /// `block`, `beam` or `underline`; what the program asks for if empty.
    pub terminal_cursor: String,
    pub terminal_blinks: bool,
    /// In points, for what is not a block.
    pub terminal_cursor_width: f32,
    /// It glides to where it is next.
    pub terminal_smooth: bool,
    /// From 100 to 900.
    pub terminal_weight: f32,
    /// Between letters, in points.
    pub terminal_spacing: f32,
    /// `->` as one sign, where the font has one.
    pub terminal_ligatures: bool,
    /// Fonts for what the first one lacks, with commas between them.
    pub terminal_fallback: String,
    /// Colors that programs choose are kept so far from what is behind them; 1 leaves them alone.
    pub terminal_contrast: f32,
    /// The whole app has the colors of the terminals.
    pub looks_everywhere: bool,
    /// How much of what is behind the window shows through its frame, and through the page.
    pub see_through: f32,
    pub page_see_through: f32,
    /// Of what shows through: `none`, `little`, `usual` or `strong`.
    pub blur: String,
    pub high_contrast: bool,
    /// `natural`, `quick` or `off`. The system may turn it off as well.
    pub motion: String,
    /// Between blocks, in points; they are cards then.
    pub block_gap: f32,
    /// So much darker are those that are not in use.
    pub block_dim: f32,
    /// The head of a block only shows while the mouse is there.
    pub block_heads_hide: bool,
    /// Where the tabs of a project are: `top`, `bottom`, `left` or `right`.
    pub tabs_at: String,
    /// They only show while the mouse is at that edge.
    pub tabs_hide: bool,
    /// The list of chats is at the right.
    pub sidebar_right: bool,
    /// Hidden, it comes while the mouse is at its edge.
    pub sidebar_peeks: bool,
    /// Before something ends that still works.
    pub asks_to_close: bool,
    /// What happens with newer versions of the app, and which are meant.
    pub updates: tive_core::update::How,
    pub update_channel: tive_core::update::Channel,
    /// Of the app, in the Dock: `usual`, `light` or `colour`.
    pub app_icon: String,
    /// What is selected in it is copied at once.
    pub terminal_selects: bool,
    /// Option is Alt in it, instead of typing other letters.
    pub terminal_alt: bool,
    /// Typing goes to the block that the mouse is over.
    pub focus_follows: bool,
    /// Blocks of a tab get the same room again whenever one comes or goes.
    pub keeps_even: bool,
    /// A tab stays, empty, when the last block in it is closed.
    pub keeps_tabs: bool,
    /// A line at the foot of each block says which keys work in it.
    pub shows_keys: bool,
    /// Web pages that nobody looks at give their memory back after so many minutes. 0 is never.
    pub pages_sleep: u64,
    pub sidebar_width: f32,
    pub changes_width: f32,
    pub terminal_height: f32,
    /// Where everything is on the page.
    pub blocks: Option<tive_core::layout::Layout>,
    /// The addresses of pages that are blocks of their own.
    pub pages: BTreeMap<String, String>,
    /// Paths that were last put somewhere, by project.
    pub recent_paths: BTreeMap<String, Vec<String>>,
    /// Folders whose pages have cookies and sign-ins of their own.
    pub own_logins: std::collections::BTreeSet<String>,
    /// The app that opens files; the first installed one if empty.
    pub editor: String,
    /// Shortcut id to keystroke, only where it differs from the default. An
    /// empty keystroke turns the shortcut off.
    pub keys: BTreeMap<String, String>,
    /// What new chats start with: the agent, and what was last chosen for it.
    pub agent: String,
    pub choices: BTreeMap<String, Choices>,
    /// `provider/model`, newest first.
    pub recent_models: Vec<String>,
    /// Projects whose chats are hidden, by name.
    pub folded: Vec<String>,
    /// How much room parts beside each other have in views, by plugin and part.
    pub shares: HashMap<String, Vec<f32>>,
    /// How each project looks, by folder.
    pub projects: BTreeMap<String, Look>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            appearance: Appearance::Dark,
            accent: 0,
            text_size: 14.,
            welcomed: false,
            language: String::new(),
            notifications: true,
            sound_needs: String::new(),
            sound_done: String::new(),
            quick_key: String::new(),
            menu_bar: false,
            spotlight: false,
            counts_on_icon: true,
            send_with_command: false,
            sidebar_hidden: false,
            agents_browse: true,
            dictation: String::new(),
            terminals_copy: false,
            terminal_font: String::new(),
            terminal_larger: 0.,
            terminal_line: 1.42,
            terminal_cursor: String::new(),
            terminal_blinks: false,
            terminal_cursor_width: 1.5,
            terminal_smooth: false,
            terminal_weight: 400.,
            terminal_spacing: 0.,
            terminal_ligatures: true,
            terminal_fallback: String::new(),
            terminal_contrast: 3.,
            looks_everywhere: false,
            see_through: 0.07,
            page_see_through: 0.,
            blur: "usual".into(),
            high_contrast: false,
            motion: "natural".into(),
            block_gap: 0.,
            block_dim: 0.,
            block_heads_hide: false,
            tabs_at: "top".into(),
            tabs_hide: false,
            sidebar_right: false,
            sidebar_peeks: true,
            asks_to_close: true,
            updates: Default::default(),
            update_channel: Default::default(),
            app_icon: "usual".into(),
            terminal_selects: false,
            terminal_alt: !cfg!(target_os = "macos"),
            focus_follows: false,
            keeps_even: false,
            keeps_tabs: false,
            shows_keys: false,
            pages_sleep: 30,
            sidebar_width: crate::sidebar::WIDTH,
            changes_width: crate::panel::WIDTH,
            terminal_height: 260.,
            blocks: None,
            pages: BTreeMap::new(),
            recent_paths: BTreeMap::new(),
            own_logins: Default::default(),
            editor: String::new(),
            keys: BTreeMap::new(),
            agent: "pi".into(),
            choices: BTreeMap::new(),
            recent_models: Vec::new(),
            folded: Vec::new(),
            shares: HashMap::new(),
            projects: BTreeMap::new(),
        }
    }
}

impl Global for Prefs {}

pub fn path() -> PathBuf {
    std::env::var_os("TIVE_PREFS")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".tivecode/desktop.json"))
}

impl Prefs {
    pub fn load() -> Self {
        let stored = std::fs::read(path()).unwrap_or_default();
        let mut prefs: Self = serde_json::from_slice(&stored).unwrap_or_default();
        // Whoever had Tive before there was a welcome needs none.
        prefs.welcomed |= !stored.is_empty() && !String::from_utf8_lossy(&stored).contains("\"welcomed\"");
        prefs
    }

    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) {
        let before = cx.global::<Self>().clone();
        let mut prefs = before.clone();
        change(&mut prefs);
        // What `settings.conf` says is used, but not saved as if it had been chosen.
        let (chosen, prefs) = crate::setup::parted(&before, prefs, cx);
        let path = path();
        let saved = serde_json::to_vec_pretty(&chosen).map_err(std::io::Error::from).and_then(|body| {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let partial = path.with_extension("json.tmp");
            std::fs::write(&partial, body)?;
            std::fs::rename(partial, &path)
        });
        if let Err(error) = saved {
            eprintln!("could not save settings: {error}");
        }
        prefs.take_effect();
        crate::looks::follow(&prefs, cx);
        cx.set_global(prefs);
        cx.refresh_windows();
    }

    /// For places that know no settings.
    pub fn take_effect(&self) {
        self.show_appearance();
        crate::theme::set_accent(self.accent);
        crate::ui::set_text_size(self.text_size);
        crate::lang::follow(&self.language);
        crate::theme::set_glass(self.see_through, self.high_contrast || crate::mac::wants_contrast());
        crate::motion::set_quick(self.motion == "quick");
    }

    /// A terminal's text, a little below the chat's own.
    pub fn terminal_size(&self) -> f32 {
        (self.text_size - 2. + self.terminal_larger).clamp(7., 40.)
    }

    /// The text of terminals one step larger or smaller, or as usual again.
    pub fn larger_terminal(&mut self, by: Option<f32>) {
        let size = self.terminal_size() + by.unwrap_or(0.);
        self.terminal_larger = match by {
            Some(_) => size.clamp(7., 40.) - (self.text_size - 2.),
            None => 0.,
        };
    }

    pub fn terminal_family(&self) -> &str {
        if self.terminal_font.is_empty() { crate::theme::MONO } else { &self.terminal_font }
    }

    /// Code and diffs, a touch smaller still.
    pub fn code_size(&self) -> f32 {
        (self.text_size - 2.5).max(9.)
    }

    /// The file editor, which AppKit draws.
    pub fn editor_size(&self) -> f32 {
        (self.text_size - 2.).max(10.)
    }

    pub fn used_model(&mut self, model: String) {
        self.recent_models.retain(|m| *m != model);
        self.recent_models.insert(0, model);
        self.recent_models.truncate(RECENT_MODELS);
    }
}

fn drafts_path() -> PathBuf {
    path().with_file_name("drafts.json")
}

/// What was typed but not sent, by chat.
pub fn load_drafts() -> HashMap<String, String> {
    std::fs::read(drafts_path()).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

pub fn save_drafts(drafts: &HashMap<String, String>) {
    let path = drafts_path();
    if drafts.is_empty() && !path.exists() {
        return;
    }
    let partial = path.with_extension("json.tmp");
    let body = serde_json::to_vec(drafts).unwrap_or_default();
    if let Err(error) = std::fs::write(&partial, body).and_then(|()| std::fs::rename(partial, path)) {
        eprintln!("could not save drafts: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::Prefs;

    #[test]
    fn the_other_sizes_follow_the_setting() {
        let default = Prefs::default();
        assert_eq!((default.terminal_size(), default.code_size(), default.editor_size()), (12., 11.5, 12.));
        let large = Prefs { text_size: 20., ..default };
        assert!(large.terminal_size() > 12. && large.code_size() > 11.5 && large.editor_size() > 12.);
    }
}
