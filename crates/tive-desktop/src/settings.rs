//! The settings page.

use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};
use serde_json::json;
use tive_core::replica::Listed;

use crate::glass::{Glass, Material as _};
use crate::input::TextInput;
use crate::keys;
use crate::lang::tr;
use crate::mac;
use crate::prefs::{Appearance, Prefs};
use crate::sidebar::drag_window;
use crate::theme::{ACCENTS, MONO, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::welcome::Progress;
use crate::workspace::{HEADER, Workspace};

/// The start of the bridge's key in a pairing link, as the phone shows it.
fn key_start(link: &str) -> Option<String> {
    let key = link.split_once("bridge=")?.1.split('&').next()?;
    let parts: Vec<_> = key.as_bytes().chunks(4).take(4).map(String::from_utf8_lossy).collect();
    (key.len() >= 16).then(|| parts.join(" "))
}

impl Prefs {
    /// Makes the system match the chosen appearance.
    pub fn show_appearance(&self) {
        mac::set_appearance(match self.appearance {
            Appearance::System => None,
            Appearance::Dark => Some(true),
            Appearance::Light => Some(false),
        });
    }
}

pub fn choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(&'static str, T)],
    current: T,
    theme: Theme,
    choose: fn(T, &mut Prefs),
) -> impl IntoElement {
    segments(id.into(), options, current, theme, move |value, cx| {
        Prefs::change(cx, |prefs| choose(value, prefs));
        cx.global::<Prefs>().show_appearance();
    })
}

pub fn segments<T: Copy + PartialEq + 'static>(
    id: gpui::SharedString,
    options: &[(&'static str, T)],
    current: T,
    theme: Theme,
    choose: impl Fn(T, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    let key = id.clone();
    let options = options.iter().enumerate().map(|(ix, (label, value))| {
        let (value, choose) = (*value, choose.clone());
        div()
            .id(gpui::ElementId::NamedInteger(id.clone(), ix as u64))
            .reachable(&theme)
            .aria_label(tr(*label))
            .role(gpui::Role::RadioButton)
            .aria_toggled(if value == current { gpui::Toggled::True } else { gpui::Toggled::False })
            .px_3()
            .h(ui::row(24.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .text_size(ui::words(12.5))
            .cursor_pointer()
            .when(value == current, |d| {
                d.relative().child(ui::chosen_here(key.clone())).font_weight(FontWeight::MEDIUM)
            })
            .when(value != current, |d| d.text_color(theme.muted).hover(move |s| s.bg(theme.hover)))
            .active(move |s| s.bg(theme.pressed))
            .on_click(move |_, _, cx| choose(value, cx))
            .child(tr(*label))
    });
    ui::choices(id.clone(), &theme).children(options)
}

/// Black on white whatever the theme, as cameras want it.
fn qr(link: &str, side: f32) -> gpui::AnyElement {
    let Ok(code) = qrcode::QrCode::with_error_correction_level(link, qrcode::EcLevel::M) else {
        return div().into_any_element();
    };
    let width = code.width();
    let dark: Vec<bool> = code.to_colors().into_iter().map(|color| color == qrcode::Color::Dark).collect();
    let drawing = gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let cell = bounds.size.width / width as f32;
            for (row, cells) in dark.chunks(width).enumerate() {
                // Neighbours are drawn as one, or hairlines show between them.
                let mut column = 0;
                while column < width {
                    let run = cells[column..].iter().take_while(|dark| **dark).count();
                    if run > 0 {
                        let at = bounds.origin + gpui::point(cell * column as f32, cell * row as f32);
                        let area = gpui::size(cell * run as f32 + px(0.3), cell + px(0.3));
                        window.paint_quad(gpui::fill(gpui::Bounds::new(at, area), gpui::black()));
                    }
                    column += run.max(1);
                }
            }
        },
    );
    div()
        .flex_none()
        .size(px(side))
        .p(px(14.))
        .rounded(px(16.))
        .bg(gpui::white())
        .child(drawing.size_full())
        .into_any_element()
}

/// What stands in front of a line, bright if that is ready or in use.
pub fn tile(icon: gpui::Svg, bright: bool, theme: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .glass(Glass::Button, 9., theme)
        .child(icon.size(px(17.)).text_color(if bright { theme.text } else { theme.muted }))
}

pub fn row(
    icon: gpui::Svg,
    name: String,
    detail: String,
    control: gpui::AnyElement,
    ready: bool,
    theme: Theme,
) -> gpui::AnyElement {
    let tile = tile(icon, ready, &theme);
    div()
        .px(px(14.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(tile)
        .child(
            div().flex_1().min_w_0().child(div().font_weight(FontWeight::MEDIUM).child(name)).child(
                div().line_clamp(2).text_ellipsis().text_size(ui::words(12.)).text_color(theme.muted).child(detail),
            ),
        )
        .child(control)
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SettingsTab {
    #[default]
    General,
    Looks,
    Agents,
    Terminal,
    Dictation,
    Plugins,
    Devices,
    Shortcuts,
    Bridge,
    About,
}

/// The key of the quick window, while a new one is recorded.
pub const QUICK_KEY: &str = "quick window";
const GUIDE: &str = "https://github.com/regalstreak/tive/blob/plugins/docs/GUIDE.md";
const NETWORK: &str = "https://github.com/regalstreak/tive/blob/plugins/docs/NETWORK.md";

const TABS: [(SettingsTab, &str, &str); 10] = [
    (SettingsTab::General, "General", "settings"),
    (SettingsTab::Looks, "Looks", "sliders"),
    (SettingsTab::Agents, "Agents", "spark"),
    (SettingsTab::Terminal, "Terminal", "terminal"),
    (SettingsTab::Dictation, "Dictation", "mic"),
    (SettingsTab::Plugins, "Blocks", "puzzle"),
    (SettingsTab::Devices, "Devices", "laptop"),
    (SettingsTab::Shortcuts, "Shortcuts", "keyboard"),
    (SettingsTab::Bridge, "Bridge", "command"),
    (SettingsTab::About, "About", "info"),
];

/// Shortcuts by what they are about.
pub const GROUPS: [(&str, &[&str]); 5] = [
    (
        "Chats",
        &[
            "new-chat",
            "beside",
            "parallel",
            "chat-left",
            "chat-right",
            "new-window",
            "search",
            "find",
            "waiting",
            "next",
            "previous",
            "rename",
            "compact",
            "talk",
            "aloud",
            "chat-menu",
        ],
    ),
    ("Message", &["composer", "add", "attach", "voice", "stop"]),
    ("Agent", &["model", "thinking", "access", "account", "folder", "issues", "compare"]),
    (
        "Tabs and blocks",
        &[
            "project-tab",
            "close-project-tab",
            "next-tab",
            "previous-tab",
            "undo-close",
            "back",
            "forward",
            "go-up",
            "go-down",
            "fill",
            "float",
            "send-back",
            "bring-front",
            "float-new",
            "small",
            "all-small",
            "move-left",
            "move-right",
            "move-up",
            "move-down",
            "to-next-tab",
            "to-previous-tab",
            "even",
            "only",
            "larger",
            "smaller",
            "swap-left",
            "swap-right",
            "swap-up",
            "swap-down",
            "to-new-tab",
            "to-window",
            "terminal-block",
            "keep-in-sight",
            "save-layout",
            "use-layout",
            "tab-menu",
        ],
    ),
    (
        "Window",
        &[
            "anywhere",
            "commands",
            "sidebar",
            "list-block",
            "pull-block",
            "welcome",
            "full-screen",
            "panel",
            "changes",
            "files",
            "insert-path",
            "quick-look",
            "open-with",
            "replace",
            "browser",
            "own-logins",
            "plugins",
            "new-tab",
            "terminal",
            "terminal-panel",
            "split-right",
            "split-down",
            "copy-mode",
            "clear-terminal",
            "reset-terminal",
            "copy-colored",
            "type-in-all",
            "terminal-larger",
            "terminal-smaller",
            "terminal-usual",
            "agents",
            "schedules",
            "settings",
            "computer",
        ],
    ),
];

/// Adding an agent, in the place of the list of them.
pub struct NewAgent {
    command: gpui::Entity<TextInput>,
    listed: Option<Vec<Listed>>,
    problem: Option<String>,
}

impl Workspace {
    /// In the place of the chats.
    pub fn render_settings_list(&self, width: f32, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = TABS.into_iter().map(|(tab, label, icon)| {
            let chosen = self.settings_tab == tab;
            let color = if chosen { theme.text } else { theme.muted };
            div()
                .id(label)
                .reachable(&theme)
                .aria_label(tr(label))
                .h(ui::row(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(9.))
                .rounded(px(9.))
                .cursor_pointer()
                .text_color(color)
                .when(chosen, |d| d.relative().child(ui::chosen_here("settings-list")).font_weight(FontWeight::MEDIUM))
                .when(!chosen, |d| d.hover(move |s| s.bg(theme.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings_tab = tab;
                    if tab == SettingsTab::Agents {
                        this.ask_kit(cx);
                    }
                    this.new_agent = None;
                    this.recording = None;
                    if tab == SettingsTab::Dictation {
                        this.request(serde_json::json!({"type": "speech"}), cx);
                    }
                    if tab == SettingsTab::Plugins {
                        this.show_plugins(cx);
                    }
                    if tab == SettingsTab::Terminal {
                        this.request(serde_json::json!({"type": "returns"}), cx);
                    }
                    if tab == SettingsTab::Bridge {
                        this.request(serde_json::json!({"type": "permits"}), cx);
                    }
                    if tab == SettingsTab::Devices {
                        this.request(serde_json::json!({"type": "devices"}), cx);
                        this.request(serde_json::json!({"type": "guests"}), cx);
                    } else {
                        this.stop_pairing(cx);
                    }
                    cx.notify();
                }))
                .child(ui::icon(icon, &theme).text_color(color))
                .child(tr(label))
                .children((tab == SettingsTab::About && self.has_update(cx)).then(|| ui::dot(theme.accent)))
        });
        let page_shown = self.page;
        let back = div()
            .id("leave-settings")
            .reachable(&theme)
            .aria_label("Leave the settings")
            .h(ui::row(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .cursor_pointer()
            .text_color(theme.muted)
            .hover(move |s| s.bg(theme.hover).text_color(theme.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.show_page(page_shown, window, cx)))
            .child(ui::icon("back", &theme).size(px(14.)))
            .child(tr("Back"));
        div()
            .w(px(width))
            .h_full()
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .child(
                div()
                    .h(px(HEADER))
                    .pl(px(crate::workspace::LIGHTS))
                    .flex()
                    .items_center()
                    .on_mouse_down(MouseButton::Left, drag_window)
                    .child(back),
            )
            .child(
                div().px(px(8.)).pt(px(4.)).child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(ui::gliding("settings-list", Glass::Row, 10., &theme))
                        .children(tabs),
                ),
            )
    }

    pub fn render_settings(
        &self,
        theme: Theme,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let page = match self.settings_tab {
            SettingsTab::General => self.render_general(theme, cx),
            SettingsTab::Looks => self.render_looks(theme, window, cx),
            SettingsTab::Agents => self.render_agent_settings(theme, cx),
            SettingsTab::Terminal => self.render_terminal_settings(theme, cx),
            SettingsTab::Dictation => self.render_dictation(theme, cx),
            SettingsTab::Plugins => self.render_plugin_settings(theme, cx),
            SettingsTab::Devices => self.render_devices(theme, cx),
            SettingsTab::Shortcuts => self.render_shortcuts(theme, cx),
            SettingsTab::Bridge => self.render_bridge(theme, cx),
            SettingsTab::About => self.render_about(theme, cx),
        };
        div().id(("settings-page", self.settings_tab as usize)).size_full().overflow_y_scroll().child(page)
    }

    /// Kept by the bridge, so it is the same on all devices.
    fn steering_choice(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
        let waits = self.transcript.read(cx).replica.waits;
        let options = [("Steers it", false), ("Waits", true)].into_iter().map(|(label, value)| {
            div()
                .id(label)
                .reachable(&theme)
                .aria_label(tr(label))
                .px_3()
                .h(ui::row(24.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(ui::words(12.5))
                .cursor_pointer()
                .when(value == waits, |d| {
                    d.relative().child(ui::chosen_here("steering")).font_weight(FontWeight::MEDIUM)
                })
                .when(value != waits, |d| d.text_color(theme.muted).hover(move |s| s.bg(theme.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "settings_set", "steers": !value}), cx);
                }))
                .child(tr(label))
        });
        ui::choices("steering", &theme).children(options)
    }

    /// So is this.
    fn undo_choice(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
        let now = self.transcript.read(cx).replica.undo_for.unwrap_or(60);
        let times = [("15 s", 15), ("A minute", 60), ("10 minutes", 600), ("An hour", 3600)];
        let times = times.into_iter().map(|(label, seconds)| {
            ui::tab(("undo-for", seconds as usize), tr(label), seconds == now, &theme)
                .when(seconds == now, |d| d.relative().child(ui::chosen_here("undo-for")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "settings_set", "undoFor": seconds}), cx);
                }))
        });
        ui::choices("undo-for", &theme).children(times)
    }

    /// And this.
    #[cfg(mac)]
    fn sleep_choice(theme: Theme, cx: &gpui::App) -> gpui::Div {
        let now = cx.global::<Prefs>().pages_sleep;
        let times = [("10 minutes", 10), ("Half an hour", 30), ("2 hours", 120), ("Never", 0)];
        let times = times.into_iter().map(|(label, minutes)| {
            ui::tab(("pages-sleep", minutes as usize), tr(label), minutes == now, &theme)
                .when(minutes == now, |d| d.relative().child(ui::chosen_here("pages-sleep")))
                .on_click(move |_, _, cx| Prefs::change(cx, |prefs| prefs.pages_sleep = minutes))
        });
        ui::choices("pages-sleep", &theme).children(times)
    }

    fn render_terminal_settings(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
        let prefs = cx.global::<Prefs>();
        let replica = &self.transcript.read(cx).replica;
        let tells = replica.programs_tell == Some(true);
        let font =
            if prefs.terminal_font.is_empty() { "The usual one".to_owned() } else { prefs.terminal_font.clone() };
        let step = |id: &'static str, icon: &'static str, by: f32| {
            ui::icon_button(id, icon, &theme)
                .on_click(move |_, _, cx| Prefs::change(cx, |prefs| prefs.larger_terminal(Some(by))))
        };
        let looks = [
            ui::setting(
                "Font",
                None,
                ui::button("terminal-font", font, &theme).on_click(
                    cx.listener(|this, _, window, cx| this.show_palette(crate::palette::Kind::Fonts, window, cx)),
                ),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Text size",
                Some("Also ⌘+ and ⌘− in a terminal".replace('⌘', if cfg!(mac) { "⌘" } else { "Ctrl " })),
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(step("terminal-smaller", "minimize", -1.))
                    .child(div().w(px(34.)).text_center().child(format!("{}", prefs.terminal_size())))
                    .child(step("terminal-larger", "plus", 1.)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Line height",
                None,
                choices(
                    "terminal-line",
                    &[("Tight", 1.2_f32), ("Default", 1.42), ("Loose", 1.65)],
                    prefs.terminal_line,
                    theme,
                    |v, p| p.terminal_line = v,
                ),
                &theme,
            )
            .into_any_element(),
        ];
        let weights = [("Light", 300.), ("Regular", 400.), ("Medium", 500.), ("Bold", 700.)];
        let letters = [
            ui::setting(
                "Weight",
                Some("As far as the font has it".into()),
                choices("terminal-weight", &weights, prefs.terminal_weight, theme, |v, p| p.terminal_weight = v),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Between letters",
                None,
                choices(
                    "terminal-spacing",
                    &[("Tight", -0.5), ("Default", 0.), ("Loose", 0.8)],
                    prefs.terminal_spacing,
                    theme,
                    |v, p| p.terminal_spacing = v,
                ),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Signs such as -> as one",
                Some("Ligatures, if the font has them".into()),
                ui::toggle("terminal-ligatures", prefs.terminal_ligatures, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminal_ligatures = !p.terminal_ligatures)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Colours that are hard to read",
                Some("Those that programs choose themselves are made lighter or darker, as much as it takes".into()),
                choices(
                    "terminal-contrast",
                    &[("Leave them", 1.), ("Put right", 3.), ("Strong", 4.5)],
                    prefs.terminal_contrast,
                    theme,
                    |v, p| p.terminal_contrast = v,
                ),
                &theme,
            )
            .into_any_element(),
        ];
        let cursors = [("Automatic", ""), ("Block", "block"), ("Line", "beam"), ("Underline", "underline")];
        let cursor = cursors.iter().find(|(_, name)| *name == prefs.terminal_cursor).map_or("", |(_, name)| *name);
        let uses = [
            ui::setting(
                "Cursor",
                Some("Automatic is what the program asks for".into()),
                choices("terminal-cursor", &cursors, cursor, theme, |v, p| p.terminal_cursor = v.to_owned()),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "How thick",
                Some("A line, and one under the letter".into()),
                choices(
                    "terminal-cursor-width",
                    &[("Thin", 1.), ("Default", 1.5), ("Thick", 3.)],
                    prefs.terminal_cursor_width,
                    theme,
                    |v, p| p.terminal_cursor_width = v,
                ),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "It glides",
                None,
                ui::toggle("terminal-smooth", prefs.terminal_smooth, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminal_smooth = !p.terminal_smooth)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "It blinks",
                None,
                ui::toggle("terminal-blinks", prefs.terminal_blinks, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminal_blinks = !p.terminal_blinks)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Copy what I select",
                Some("As soon as you let go of the mouse".into()),
                ui::toggle("terminal-selects", prefs.terminal_selects, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminal_selects = !p.terminal_selects)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                if cfg!(mac) { "Option is Alt" } else { "Alt goes to programs" },
                Some(if cfg!(mac) { "Instead of typing letters such as å" } else { "As in ⌥B, a word back" }.into()),
                ui::toggle("terminal-alt", prefs.terminal_alt, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminal_alt = !p.terminal_alt)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Programs in the terminal may copy",
                Some("Also those on other computers, and files made to do it when shown".into()),
                ui::toggle("terminals-copy", prefs.terminals_copy, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.terminals_copy = !p.terminals_copy)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Programs in the terminal may send notices",
                Some("Until you say so, only the app itself shows what they tell".into()),
                ui::toggle("programs-tell", tells, &theme).on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "settings_set", "programsTell": !tells}), cx);
                })),
                &theme,
            )
            .into_any_element(),
        ];
        let usual = &replica.usual_terminal;
        let asks = |id: &'static str, says: String, kind: crate::palette::Kind| {
            let ask = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.show_palette(kind.clone(), window, cx);
            });
            ui::button(id, says, &theme).max_w(px(260.)).on_click(ask)
        };
        let shell = if usual.program.is_empty() { "The usual one".into() } else { usual.program.clone() };
        let env = match &usual.env[..] {
            [] => "Nothing".to_owned(),
            [(name, _)] => name.clone(),
            [(name, _), more @ ..] => format!("{name} and {} more", more.len()),
        };
        let (follows, opens) = (usual.follows, usual.opens);
        let starts = [
            ui::setting(
                "Shell",
                Some("For new terminals, also of agents".into()),
                asks("terminal-shell", shell, crate::palette::Kind::TerminalShell),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Set for what runs there",
                Some("Not for keys: every device of yours can read it".into()),
                asks("terminal-env", env, crate::palette::Kind::TerminalEnv),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Begin where the last one is",
                Some("Instead of in the folder of the project".into()),
                ui::toggle("terminal-follows", follows, &theme).on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "settings_set", "terminals": {"follows": !follows}}), cx);
                })),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Programs open their pages in Tive",
                Some("In new terminals, for those that go by BROWSER; agents always do".into()),
                ui::toggle("terminal-opens", opens, &theme).on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "settings_set", "terminals": {"opens": !opens}}), cx);
                })),
                &theme,
            )
            .into_any_element(),
        ];
        ui::page("Terminal", &theme)
            .child(ui::card(looks, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(starts, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(letters, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(uses, &theme))
            .children(self.render_returns(theme, cx))
    }

    fn render_general(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
        let prefs = cx.global::<Prefs>().clone();
        let writing = [
            ui::setting(
                "Send messages with",
                Some("The other one starts a new line".into()),
                choices(
                    "send",
                    &[("Return", false), (if cfg!(mac) { "⌘ Return" } else { "Ctrl Return" }, true)],
                    prefs.send_with_command,
                    theme,
                    |v, p| {
                        p.send_with_command = v;
                    },
                ),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Type where the mouse is",
                Some("A block is chosen when you point at it, without a click".into()),
                ui::toggle("focus-follows", prefs.focus_follows, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.focus_follows = !p.focus_follows)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Say which keys work",
                Some("In a quiet line at the foot of the block you are in".into()),
                ui::toggle("shows-keys", prefs.shows_keys, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.shows_keys = !p.shows_keys)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Keep blocks even",
                Some("Those side by side get the same room whenever one comes or goes".into()),
                ui::toggle("keeps-even", prefs.keeps_even, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.keeps_even = !p.keeps_even)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Keep a tab when its last block is closed",
                Some("It stays empty, and offers what can be opened in it".into()),
                ui::toggle("keeps-tabs", prefs.keeps_tabs, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.keeps_tabs = !p.keeps_tabs)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "What was closed can come back for",
                Some("It goes on running that long, out of sight".into()),
                self.undo_choice(theme, cx),
                &theme,
            )
            .into_any_element(),
            #[cfg(mac)]
            ui::setting(
                "Web pages nobody looks at give their memory back after",
                Some("They are back where they were once you look. What plays, or where you typed, stays".into()),
                Self::sleep_choice(theme, cx),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "What I send while an agent works",
                Some("Steering reaches it after the step it is on. /queue and /steer before a message do it the other way".into()),
                self.steering_choice(theme, cx),
                &theme,
            )
            .into_any_element(),
        ];
        let replica = &self.transcript.read(cx).replica;
        let tells = |id: &'static str, key: &'static str, on: bool| {
            ui::toggle(id, on, &theme).on_click(cx.listener(move |this, _, _, cx| {
                this.request(json!({"type": "settings_set", key: !on}), cx);
            }))
        };
        let [from, to] = replica.quiet.unwrap_or([22 * 60, 7 * 60]);
        let is_quiet = replica.quiet.is_some();
        let hour = |id: &'static str, at: u16, which: usize| {
            ui::button(id, format!("{}:{:02}", at / 60, at % 60), &theme).on_click(cx.listener(
                move |this, _, _, cx| {
                    // An hour later with each click, around the clock.
                    let mut times = [from, to];
                    times[which] = (at / 60 + 1) % 24 * 60;
                    this.request(json!({"type": "settings_set", "quiet": times}), cx);
                },
            ))
        };
        let on_devices = |id: &'static str, key: &'static str, now: &str| {
            let places = [("Everywhere", "all"), ("Computers", "computers"), ("Phones", "phones"), ("Nowhere", "none")];
            let places = places.into_iter().enumerate().map(|(at, (name, on))| {
                ui::tab((id, at), tr(name), on == now, &theme)
                    .when(on == now, |d| d.relative().child(ui::chosen_here(id)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request(json!({"type": "settings_set", key: on}), cx);
                    }))
            });
            ui::choices(id, &theme).children(places)
        };
        let sounds = crate::sound::ALL;
        let chosen = |name: &str| sounds.iter().find(|(_, each)| *each == name).map_or("", |(_, each)| *each);
        let notices = [
            ui::setting(
                "Tell me when an agent needs me",
                Some("On this computer only when you look elsewhere".into()),
                on_devices("needs-on", "needsOn", &replica.needs_on),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Tell me when an agent is done",
                None,
                on_devices("done-on", "doneOn", &replica.done_on),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Only the device I am at",
                Some("Phones hear of it three minutes later, if you have not looked by then".into()),
                tells("one-device", "oneDevice", !replica.all_devices),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Quiet hours",
                Some("Nothing is told then, on any device. A click on a time moves it by an hour".into()),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(is_quiet, |d| d.child(hour("quiet-from", from, 0)).child("to").child(hour("quiet-to", to, 1)))
                    .child(ui::toggle("quiet", is_quiet, &theme).on_click(cx.listener(move |this, _, _, cx| {
                        let quiet = if is_quiet { serde_json::Value::Null } else { json!([from, to]) };
                        this.request(json!({"type": "settings_set", "quiet": quiet}), cx);
                    }))),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Notices on this computer",
                None,
                ui::toggle("notifications", prefs.notifications, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.notifications = !p.notifications)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Sound when an agent needs me",
                None,
                choices("sound-needs", &sounds, chosen(&prefs.sound_needs), theme, |v, p| {
                    p.sound_needs = v.to_owned();
                    crate::sound::play(v);
                }),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Sound when an agent is done",
                None,
                choices("sound-done", &sounds, chosen(&prefs.sound_done), theme, |v, p| {
                    p.sound_done = v.to_owned();
                    crate::sound::play(v);
                }),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Count on the app's icon",
                Some("How many chats wait for you".into()),
                ui::toggle("counts-on-icon", prefs.counts_on_icon, &theme)
                    .on_click(|_, _, cx| Prefs::change(cx, |p| p.counts_on_icon = !p.counts_on_icon)),
                &theme,
            )
            .into_any_element(),
        ];
        // Where the system has such things.
        let outside = crate::outside::IS_THERE.then(|| {
            let at_login = crate::outside::starts_at_login();
            let login =
                ui::toggle("at-login", at_login == Some(true), &theme).on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(why) = crate::outside::start_at_login(at_login != Some(true)) {
                        this.show_toast(why, cx);
                    }
                    cx.notify();
                }));
            let login = ui::setting(
                "Open Tive when I log in",
                Some("Agents and schedules go on without it: the bridge starts by itself".into()),
                login,
                &theme,
            );
            [
                ui::setting(
                    "In the menu bar",
                    Some("What needs you, from any app".into()),
                    ui::toggle("menu-bar", prefs.menu_bar, &theme).on_click(cx.listener(|this, _, _, cx| {
                        Prefs::change(cx, |p| p.menu_bar = !p.menu_bar);
                        this.tell_outside(cx);
                    })),
                    &theme,
                )
                .into_any_element(),
                ui::setting(
                    "Chats in Spotlight",
                    Some("Their titles, which then are in the list that Spotlight keeps on this computer".into()),
                    ui::toggle("spotlight", prefs.spotlight, &theme).on_click(cx.listener(|this, _, _, cx| {
                        Prefs::change(cx, |p| p.spotlight = !p.spotlight);
                        this.tell_outside(cx);
                    })),
                    &theme,
                )
                .into_any_element(),
                login.into_any_element(),
            ]
        });
        let editors = std::iter::once("").chain(crate::changes::installed_editors());
        let editors: Vec<_> = editors
            .map(|name| {
                let label = match name {
                    "" => "Automatic",
                    "Visual Studio Code" => "VS Code",
                    name => name,
                };
                (label, name)
            })
            .collect();
        let current = editors.iter().find(|(_, name)| *name == prefs.editor).map_or("", |(_, name)| *name);
        let files = [ui::setting(
            "Open files in",
            None,
            choices("editor", &editors, current, theme, |v, p| p.editor = v.to_owned()),
            &theme,
        )
        .into_any_element()];
        ui::page("General", &theme)
            .child(ui::card(writing, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(notices, &theme))
            .children(outside.map(|rows| div().pt(px(14.)).child(ui::card(rows, &theme))))
            .child(div().h(px(14.)))
            .child(ui::card(files, &theme))
    }

    fn add_agents(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let command = cx.new(|cx| TextInput::new("Such as: my-agent acp", "", cx));
        window.focus(&gpui::Focusable::focus_handle(command.read(cx), cx), cx);
        self.new_agent = Some(NewAgent { command, listed: None, problem: None });
        self.request(json!({"type": "agent_registry"}), cx);
        cx.notify();
    }

    fn add_by_command(&mut self, cx: &mut Context<Self>) {
        let Some(adding) = &self.new_agent else { return };
        let command = adding.command.read(cx).text().trim().to_owned();
        if !command.is_empty() {
            self.request(json!({"type": "agent_add", "command": command}), cx);
        }
    }

    pub fn show_registry(&mut self, listed: Vec<Listed>, problem: Option<String>, cx: &mut Context<Self>) {
        if let Some(adding) = &mut self.new_agent {
            (adding.listed, adding.problem) = (Some(listed), problem);
            cx.notify();
        }
    }

    pub fn agent_was_added(&mut self, name: &str, cx: &mut Context<Self>) {
        self.new_agent = None;
        self.show_toast(format!("Added {name}. Asking what it offers…"), cx);
    }

    fn render_new_agent(&self, adding: &NewAgent, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let faint = |text: String| div().py(px(10.)).text_size(ui::words(12.)).text_color(theme.faint).child(text);
        let rows = adding.listed.iter().flatten().map(|one| {
            let detail = one.needs.clone().unwrap_or_else(|| one.about.clone());
            let under = [one.runs.clone(), one.license.clone()].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
            let name = |what: &str| gpui::ElementId::Name(format!("{what} {}", one.id).into());
            let control = match (&one.runs, &one.site) {
                _ if one.added && !one.newer => div().text_color(theme.muted).child(tr("Added")).into_any_element(),
                (Some(_), _) => {
                    let entry = one.entry.clone();
                    let add = cx
                        .listener(move |this, _, _, cx| this.request(json!({"type": "agent_add", "entry": entry}), cx));
                    ui::button(name("add"), if one.newer { "Update" } else { "Add" }, &theme)
                        .on_click(add)
                        .into_any_element()
                }
                (None, Some(site)) => {
                    let site = site.clone();
                    let visit =
                        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| cx.open_url(&site);
                    ui::button(name("site"), "Website", &theme).on_click(visit).into_any_element()
                }
                _ => div().into_any_element(),
            };
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(one.name.clone()))
                .child(div().truncate().text_size(ui::words(12.)).text_color(theme.muted).child(detail))
                .when(!under.is_empty(), |d| {
                    d.child(
                        div()
                            .truncate()
                            .text_size(ui::words(11.))
                            .font_family(MONO)
                            .text_color(theme.faint)
                            .child(under),
                    )
                });
            let row = div().px(px(14.)).py(px(10.)).flex().items_center().gap(px(12.));
            row.child(words).child(control).into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        let state = match (&adding.listed, &adding.problem) {
            (_, Some(problem)) => Some(faint(problem.clone()).into_any_element()),
            (None, None) => Some(div().py(px(14.)).child(ui::working("registry", &theme)).into_any_element()),
            _ => None,
        };
        let close = cx.listener(|this, _, _, cx| {
            this.new_agent = None;
            cx.notify();
        });
        let computer = if self.is_here() { "this computer".to_owned() } else { self.computer_name(cx).to_string() };
        ui::page("Add an agent", &theme)
            .child(div().mt(px(-8.)).mb(px(14.)).text_color(theme.muted).child(tr(format!("Any agent that speaks the Agent Client Protocol works here. They are made by others, and can do on {computer} what you can."))))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::field(&adding.command, &theme).flex_1())
                    .child(ui::button("add-command", "Add by command", &theme).on_click(cx.listener(|this, _, _, cx| this.add_by_command(cx))))
                    .child(ui::button("add-close", "Back", &theme).on_click(close)),
            )
            .child(div().h(px(14.)))
            .children(state)
            .when(!rows.is_empty(), |d| d.child(ui::card(rows, &theme)))
    }

    fn render_agent_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        if let Some(adding) = &self.new_agent {
            return self.render_new_agent(adding, theme, cx);
        }
        let replica = &self.transcript.read(cx).replica;
        let (agents, missing) = (replica.agents.clone(), replica.missing.clone());
        let updates = replica.updates.clone();
        let updating = updates.iter().any(|update| update.state == "running");
        let chosen = cx.global::<Prefs>().agent.clone();
        let rows: Vec<_> = agents
            .into_iter()
            .map(|agent| {
                let is_chosen = agent.id == chosen;
                let (id, ready) = (agent.id.clone(), agent.problem.is_none());
                let detail = match (&agent.problem, agent.models.len()) {
                    (Some(_), _) if !agent.login.is_empty() => {
                        format!("Not signed in. Run {} in a terminal", agent.login)
                    }
                    (Some(problem), _) => problem.clone(),
                    (None, 0) => "Asking what it offers…".into(),
                    (None, 1) => "1 model".into(),
                    (None, count) => format!("{count} models"),
                };
                let detail = match agent.cannot.is_empty() || !ready {
                    true => detail,
                    false => format!("{detail}. Cannot {}", agent.cannot.join(" or ")),
                };
                let login = agent.login.clone();
                let control = match ready {
                    true => div()
                        .id(gpui::ElementId::Name(format!("use {id}").into()))
                        .reachable(&theme)
                        .aria_label(tr(if is_chosen { "For new chats" } else { "Use for new chats" }))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .cursor_pointer()
                        .text_color(if is_chosen { theme.text } else { theme.muted })
                        .on_click(move |_, _, cx| Prefs::change(cx, |prefs| prefs.agent = id.clone()))
                        .child(tr(if is_chosen { "For new chats" } else { "Use for new chats" }))
                        .when(is_chosen, |d| d.child(ui::icon("check", &theme).size(px(13.)).text_color(theme.accent)))
                        .into_any_element(),
                    false if login.is_empty() => div().into_any_element(),
                    false => ui::button(gpui::ElementId::Name(format!("login {id}").into()), "Copy command", &theme)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(login.clone()));
                            this.show_toast("Copied".into(), cx);
                        }))
                        .into_any_element(),
                };
                let control = match agent.added {
                    false => control,
                    true => {
                        let id = agent.id.clone();
                        let remove = cx.listener(move |this, _, _, cx| {
                            this.request(json!({"type": "agent_remove", "agent": id}), cx);
                        });
                        let remove = ui::icon_button(
                            gpui::ElementId::Name(format!("remove {}", agent.id).into()),
                            "close",
                            &theme,
                        )
                        .hint("Remove it. Its chats stay")
                        .on_click(remove);
                        div().flex().items_center().gap(px(8.)).child(control).child(remove).into_any_element()
                    }
                };
                let update = updates.iter().find(|update| update.agent == agent.id);
                let detail = update.map_or(detail, |update| update.says.clone().into());
                row(ui::agent_icon(&agent.id, &theme), agent.name, detail, control, ready, theme)
            })
            .collect();
        let accounts = self.transcript.read(cx).replica.accounts.clone().into_iter().enumerate().map(|(at, one)| {
            let replica = &self.transcript.read(cx).replica;
            let left =
                replica.plan_of(&one.agent, Some(&one.id)).and_then(|p| p.left(chrono::Utc::now().timestamp_millis()));
            let sure = self.deleting.as_ref() == Some(&one.id);
            let (login, gone) = (one.id.clone(), one.id.clone());
            let tools = div()
                .flex()
                .gap_2()
                .child(ui::button(("account-login", at), "Sign in", &theme).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.command("account_login", json!({"account": login}), cx);
                        this.show_toast("It asks in a terminal of the open project".into(), cx);
                    },
                )))
                .child(
                    ui::button(("account-gone", at), if sure { "Click again" } else { "Remove" }, &theme)
                        .when(sure, |d| d.text_color(theme.removed))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.deleting.as_ref() == Some(&gone) {
                                this.deleting = None;
                                this.request(json!({"type": "account_remove", "account": gone}), cx);
                            } else {
                                this.deleting = Some(gone.clone());
                            }
                            cx.notify();
                        })),
                );
            row(
                ui::agent_icon(&one.agent, &theme),
                one.name,
                left.unwrap_or_default(),
                tools.into_any_element(),
                true,
                theme,
            )
        });
        let accounts: Vec<_> = accounts.collect();
        let browses = ui::setting(
            "Agents may use the browser",
            Some("In tabs beside the chat, with the logins you have there. Each chat asks before it clicks or types, unless it has full access".into()),
            ui::toggle("agents-browse", cx.global::<Prefs>().agents_browse, &theme).on_click(cx.listener(
                |this, _, _, cx| {
                    Prefs::change(cx, |prefs| prefs.agents_browse = !prefs.agents_browse);
                    this.offer_browser(cx);
                },
            )),
            &theme,
        )
        .into_any_element();
        let others: Vec<_> = missing.into_iter().map(|agent| agent.name).collect();
        ui::page("Agents", &theme)
            .child(div().mt(px(-8.)).mb(px(14.)).text_color(theme.muted).child(match self.is_here() {
                true => {
                    "Tive runs the agents installed on this computer, with the sign-ins they already have.".to_owned()
                }
                false => {
                    format!("The agents installed on {}, with the sign-ins they have there.", self.computer_name(cx))
                }
            }))
            .child(ui::card(rows, &theme))
            .child(
                div()
                    .mt(px(14.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_size(ui::words(12.)).text_color(theme.faint).child(
                        match others.is_empty() {
                            true => String::new(),
                            false => format!("Also works with {}, once installed", others.join(" and ")),
                        },
                    ))
                    .child(
                        ui::button("add-agent", "Add an agent", &theme)
                            .on_click(cx.listener(|this, _, window, cx| this.add_agents(window, cx))),
                    )
                    .child(
                        ui::button("update-agents", if updating { "Updating…" } else { "Update all" }, &theme)
                            .on_click(cx.listener(|this, _, _, cx| this.request(json!({"type": "agents_update"}), cx))),
                    )
                    .when(self.has_others(cx), |d| {
                        d.child(
                            ui::button("update-everywhere", "Update everywhere", &theme)
                                .on_click(cx.listener(|this, _, _, cx| this.update_everywhere(cx))),
                        )
                    })
                    .child(ui::button("check-agents", "Check again", &theme).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.request(serde_json::json!({"type": "models", "refresh": true}), cx);
                            this.show_toast("Asking your agents what they offer…".into(), cx);
                        },
                    ))),
            )
            .when(!accounts.is_empty(), |d| {
                d.child(ui::section("Further accounts", &theme)).child(ui::card(accounts, &theme))
            })
            .child(div().h(px(14.)))
            .child(ui::card([browses], &theme))
            .children(self.render_kit(theme, cx))
    }

    pub fn stop_pairing(&mut self, cx: &mut Context<Self>) {
        let offered = self.transcript.update(cx, |t, _| t.replica.pairing.take());
        if offered.is_some() {
            self.request(serde_json::json!({"type": "unpair"}), cx);
        }
    }

    /// The phones and other computers that may look at this one.
    pub fn render_paired(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let replica = &self.transcript.read(cx).replica;
        let (devices, pairing) = (replica.devices.clone(), replica.pairing.clone());
        let pair = match pairing {
            Some(link) => div().id("pair-code").flex().items_center().gap(px(26.)).p(px(20.)).child(qr(&link, 190.)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(ui::words(15.)).font_weight(FontWeight::MEDIUM).child(tr("Scan this with Tive")))
                    .child(
                        div()
                            .text_color(theme.muted)
                            .child(tr("Open Tive on your phone and point it here, or copy the link for another computer. It works once, for five minutes. It can do everything you can do on this computer, unless you let it do less afterwards, so only connect your own.")),
                    )
                    .children(key_start(&link).map(|start| {
                        div()
                            .text_size(ui::words(12.))
                            .text_color(theme.faint)
                            .child(tr(format!("The other one should show {start}")))
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .mt(px(6.))
                            .child(ui::button("copy-link", "Copy link", &theme).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
                                    this.show_toast("Copied".into(), cx);
                                },
                            )))
                            .child(ui::button("stop-pairing", "Cancel", &theme).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.stop_pairing(cx);
                                    cx.notify();
                                },
                            ))),
                    ),
            ),
            None => ui::setting(
                if devices.is_empty() { "Connect a phone or a computer" } else { "Connect another one" },
                devices.is_empty().then(|| "Until you do, nothing outside this computer can reach it".into()),
                ui::primary("pair", "Show code", &theme).on_click(cx.listener(|this, _, _, cx| {
                    this.request(serde_json::json!({"type": "pair"}), cx);
                })),
                &theme,
            ),
        };
        let pair = ui::card([pair.into_any_element()], &theme);
        if devices.is_empty() {
            return div().child(pair);
        }
        let rows = devices.into_iter().map(|device| {
            let detail = match device.online {
                true => "Connected now".to_owned(),
                false => {
                    format!("Last here {} ago", crate::sidebar::ago(device.seen_at)).replace("now ago", "just now")
                }
            };
            // A paired phone can do everything the user can, so this asks twice
            // as the other destructive actions do.
            let id = device.id.clone();
            let confirming = self.removing_phone.as_deref() == Some(&*id);
            let first = id.clone();
            let element = gpui::ElementId::Name(format!("remove {id}").into());
            let label = if confirming { "Click again to remove" } else { "Remove" };
            let remove = ui::button(element, label, &theme).text_color(theme.removed).on_click(cx.listener(
                move |this, _, _, cx| match confirming {
                    true => {
                        this.removing_phone = None;
                        this.request(serde_json::json!({"type": "remove_device", "device": id.clone()}), cx);
                    }
                    false => {
                        this.removing_phone = Some(first.clone());
                        cx.notify();
                    }
                },
            ));
            let (this, of) = (cx.entity().downgrade(), device.id.clone());
            let rights = segments(
                format!("rights {}", device.id).into(),
                &[("Everything", ""), ("Only chats", "chats"), ("Only look", "looks")],
                match &*device.rights {
                    "chats" => "chats",
                    "looks" => "looks",
                    _ => "",
                },
                theme,
                move |rights, cx| {
                    let rights = Some(rights).filter(|rights| !rights.is_empty());
                    let command = serde_json::json!({"type": "device_rights", "device": of, "rights": rights});
                    this.update(cx, |this, cx| this.request(command, cx)).ok();
                },
            );
            let remove = div().flex().items_center().gap(px(10.)).child(rights).child(remove);
            let icon = if device.kind == "computer" { "laptop" } else { "phone" };
            row(ui::icon(icon, &theme), device.name, detail, remove.into_any_element(), device.online, theme)
        });
        let rows: Vec<_> = rows.collect();
        div().child(pair).child(div().h(px(14.))).child(ui::card(rows, &theme))
    }

    fn render_shortcuts(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let prefs = cx.global::<Prefs>().clone();
        let mut page = ui::page("Shortcuts", &theme)
            .child(div().mt(px(-8.)).text_color(theme.muted).child(tr("Click one, then press the new keys.")));
        let file = cx.try_global::<crate::key_file::KeyFile>().cloned().unwrap_or_default();
        let detail = match (file.lines.len(), file.problems.is_empty()) {
            (_, false) => file.problems.join("\n"),
            (0, _) => {
                "For several keys in a row, as in tmux, and to take your keys along. Used as soon as it is saved".into()
            }
            (1, _) => "1 is set there, and goes before those here".into(),
            (count, _) => format!("{count} are set there, and go before those here"),
        };
        let row = ui::setting(
            "Keys in a file",
            Some(detail),
            ui::button("key-file", "Edit", &theme).on_click(cx.listener(|this, _, _, cx| this.edit_key_file(cx))),
            &theme,
        );
        let quick = crate::quick::IS_THERE.then(|| {
            let recording = self.recording == Some(QUICK_KEY);
            let label = match () {
                () if recording => "Press keys…".to_owned(),
                () if prefs.quick_key.is_empty() => "None".to_owned(),
                () => gpui::Keystroke::parse_with_os(&prefs.quick_key, keys::HERE)
                    .map_or_else(|_| prefs.quick_key.clone(), |keystroke| keys::printed(&keystroke)),
            };
            let control = div()
                .flex()
                .items_center()
                .gap_2()
                .when(!prefs.quick_key.is_empty() && !recording, |d| {
                    d.child(ui::button("quick-off", "Off", &theme).on_click(cx.listener(|_, _, _, cx| {
                        crate::quick::clear(cx);
                        cx.notify();
                    })))
                })
                .child(ui::button("quick-key", label, &theme).min_w(px(72.)).justify_center().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.recording = if this.recording == Some(QUICK_KEY) { None } else { Some(QUICK_KEY) };
                        cx.notify();
                    },
                )));
            ui::setting(
                "Quick window",
                Some("One key brings a small Tive over any app, and puts it away again. Such as ⌥Space".into()),
                control,
                &theme,
            )
            .into_any_element()
        });
        let over = cx.try_global::<crate::setup::Overrides>().cloned().unwrap_or_default();
        let detail = match (over.count(), over.problems.is_empty()) {
            (_, false) => over.problems.join("\n"),
            (0, _) => {
                "Such as text-size = 15. Used as soon as it is saved, and goes before what you choose here".into()
            }
            (1, _) => "1 is set there, and goes before what you choose here".into(),
            (count, _) => format!("{count} are set there, and go before what you choose here"),
        };
        let settings = ui::setting(
            "Settings in a file",
            Some(detail),
            ui::button("settings-file", "Edit", &theme)
                .on_click(cx.listener(|this, _, _, cx| this.edit_settings_file(cx))),
            &theme,
        );
        let share = ui::setting(
            "Your setup",
            Some(
                "Keys and settings, to take along or give away. Also brings over those of Ghostty, iTerm, kitty and tmux".into(),
            ),
            div()
                .flex()
                .gap_2()
                .child(
                    ui::button("save-setup", "Save", &theme)
                        .on_click(cx.listener(|this, _, _, cx| this.save_setup(cx))),
                )
                .child(
                    ui::button("bring-setup", "Bring over", &theme)
                        .on_click(cx.listener(|this, _, window, cx| this.choose_setup(window, cx))),
                ),
            &theme,
        );
        let rows =
            [Some(row.into_any_element()), Some(settings.into_any_element()), Some(share.into_any_element()), quick];
        let rows: Vec<_> = rows.into_iter().flatten().collect();
        page = page.child(div().h(px(14.))).child(ui::card(rows, &theme));
        for (title, ids) in GROUPS {
            let shortcuts = ids.iter().filter_map(|id| keys::find(id));
            let rows: Vec<_> =
                shortcuts.map(|shortcut| self.render_shortcut(shortcut, &prefs, &file, theme, cx)).collect();
            page = page.child(ui::section(title, &theme)).child(ui::card(rows, &theme));
        }
        page
    }

    pub fn render_accents(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
        let chosen = cx.global::<Prefs>().accent;
        div().flex().gap(px(6.)).children(ACCENTS.iter().enumerate().map(|(ix, (name, ..))| {
            let color = Theme::accent_of(ix, theme.dark);
            div()
                .id(("colour", ix))
                .reachable(&theme)
                .aria_label(*name)
                .size(px(24.))
                .p(px(3.))
                .rounded_full()
                .border_2()
                .border_color(if ix == chosen { color } else { gpui::transparent_black() })
                .cursor_pointer()
                .hint(*name)
                .child(div().size_full().rounded_full().bg(color))
                .on_click(cx.listener(move |_, _, _, cx| Self::choose_accent(ix, cx)))
        }))
    }

    fn render_bridge(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        if !self.is_here() {
            let there = self.computer_name(cx);
            let back = ui::setting(
                "You are using another computer",
                Some(format!("The bridge of {there} is looked after there")),
                ui::button("back-here", "Switch to this computer", &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.look_at_computer(None, window, cx))),
                &theme,
            );
            return ui::page("Bridge", &theme).child(ui::card([back.into_any_element()], &theme));
        }
        let connected = self.transcript.read(cx).replica.connected;
        let working = self.progress == Progress::Working;
        let (color, status) = match () {
            () if working => (theme.working, "One moment…"),
            () if connected => (theme.added, "Running"),
            () if self.bridge_stopped => (theme.faint, "Stopped"),
            () => (theme.removed, "Does not answer"),
        };
        let button =
            |id: &'static str, label: &'static str| ui::button(id, label, &theme).when(working, |d| d.opacity(0.5));
        let restart = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| this.restart_bridge(cx));
        let controls = div().flex().gap_2().map(|d| match connected {
            true => d.child(button("restart-bridge", "Restart").on_click(restart)).child(
                button(
                    "stop-bridge",
                    if self.stopping_bridge { "Click again: chats and phones lose it" } else { "Stop" },
                )
                .text_color(theme.removed)
                .on_click(cx.listener(|this, _, _, cx| {
                    let confirmed = this.stopping_bridge;
                    this.stopping_bridge = !confirmed;
                    if confirmed {
                        this.stop_bridge(cx);
                    }
                    cx.notify();
                })),
            ),
            false => d.child(ui::primary("start-bridge", "Start", &theme).on_click(restart)),
        });
        let problem = match &self.progress {
            Progress::Failed(why) => Some(why.clone()),
            _ => None,
        };
        let rows = [
            ui::setting(
                "Status",
                Some(crate::endpoint().url),
                div().flex().items_center().gap_2().text_color(theme.muted).child(ui::dot(color)).child(status),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                if connected { "Stop or restart" } else { "Start" },
                Some(problem.unwrap_or_else(|| match connected {
                    true => "Ends the terminals, and whatever agents are doing. Chats are kept".into(),
                    false => "Until then no agent works, and your phone cannot connect".into(),
                })),
                controls,
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Log",
                Some("What it has been doing".into()),
                ui::button("open-log", "Open", &theme).on_click(|_, _, cx| {
                    cx.open_with_system(&crate::service::Service::of_this_mac().log());
                }),
                &theme,
            )
            .into_any_element(),
        ];
        ui::page("Bridge", &theme)
            .child(div().mt(px(-8.)).mb(px(14.)).text_color(theme.muted).child(tr(
                "The helper that runs your agents, also while this window is closed. It starts with your computer.",
            )))
            .child(ui::card(rows, &theme))
            .children(self.render_permits(theme, cx))
    }

    /// What macOS lets the bridge do, as all agents and terminals are its own.
    fn render_permits(&self, theme: Theme, cx: &Context<Self>) -> Option<gpui::Div> {
        let permits = &self.transcript.read(cx).replica.permits;
        if permits.is_empty() || !self.is_here() {
            return None;
        }
        let rows = permits.iter().filter_map(|permit| {
            let (name, about, pane) = match &*permit.what {
                "files" => (
                    "All files",
                    "Without it, macOS asks about Desktop, Documents, Downloads and other disks one by one",
                    "AllFiles",
                ),
                "accessibility" => (
                    "Control of this Mac",
                    "For what clicks and types in other apps, such as tools that test one",
                    "Accessibility",
                ),
                "screen" => {
                    ("Pictures of the screen", "For agents and programs that look at other apps", "ScreenCapture")
                }
                "microphone" => {
                    ("Microphone", "For programs in a terminal; dictation is asked for by itself", "Microphone")
                }
                "camera" => ("Camera", "For programs in a terminal", "Camera"),
                _ => return None,
            };
            let state = match permit.allowed {
                Some(true) => "Allowed",
                Some(false) => "Not allowed",
                None => "Asks when needed",
            };
            // The user drags the program in, or turns it on where it is listed already.
            let shows_program = permit.allowed == Some(false) && !matches!(&*permit.what, "microphone" | "camera");
            let open = ui::button(gpui::ElementId::Name(format!("permit {pane}").into()), "Open", &theme).on_click(
                move |_, _, cx| {
                    if shows_program {
                        let program = crate::service::Service::of_this_mac().program();
                        std::process::Command::new("open").arg("-R").arg(program).spawn().ok();
                    }
                    cx.open_url(&format!("x-apple.systempreferences:com.apple.preference.security?Privacy_{pane}"));
                },
            );
            let color = if permit.allowed == Some(true) { theme.added } else { theme.muted };
            let control =
                div().flex().items_center().gap(px(10.)).child(div().text_color(color).child(tr(state))).child(open);
            Some(ui::setting(name, Some(about.into()), control, &theme).into_any_element())
        });
        let rows: Vec<_> = rows.collect();
        Some(div().child(ui::section("What macOS allows agents and terminals", &theme)).child(ui::card(rows, &theme)).child(
            div().mt(px(8.)).text_size(ui::words(12.)).text_color(theme.muted).child(tr(
                "To allow something, turn on tive-bridge in the list that opens, or drag it there from the folder that opens beside it.",
            )),
        ))
    }

    fn choose_accent(accent: usize, cx: &mut Context<Self>) {
        Prefs::change(cx, |prefs| prefs.accent = accent);
        cx.refresh_windows();
    }

    fn render_about(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let head =
            div().pt_4().pb_6().flex().items_center().gap_4().child(gpui::img(ui::app_icon()).size(px(64.))).child(
                div()
                    .child(
                        div()
                            .text_size(ui::words(20.))
                            .line_height(ui::words(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("Tive")),
                    )
                    .child(div().text_color(theme.muted).child(concat!("Version ", env!("CARGO_PKG_VERSION")))),
            );
        let rows = [
            ui::setting(
                "Something is wrong",
                Some("Copies what helps to find out: versions, what runs, and the end of the log. No keys, and nothing from your chats".into()),
                ui::button("copy-report", "Copy a report", &theme)
                    .on_click(cx.listener(|this, _, _, cx| this.request(json!({"type": "report"}), cx))),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "How to use Tive",
                Some("A guide, with every key, setting and command".into()),
                ui::button("guide", "Read", &theme).on_click(|_, _, cx| cx.open_url(GUIDE)),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "What Tive talks to",
                Some("Every address, why, and how to turn it off. Nothing about what you do is counted or sent".into()),
                ui::button("network", "Read", &theme).on_click(|_, _, cx| cx.open_url(NETWORK)),
                &theme,
            )
            .into_any_element(),
        ];
        let rows = self.render_updates(theme, cx).into_iter().chain(rows);
        ui::column(&theme).child(head).child(ui::card(rows, &theme))
    }

    fn render_shortcut(
        &self,
        shortcut: &'static keys::Shortcut,
        prefs: &Prefs,
        file: &crate::key_file::KeyFile,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let id = shortcut.id;
        let recording = self.recording == Some(id);
        let changed = prefs.keys.contains_key(id);
        let keys = shortcut.display(prefs);
        // What the file says goes first.
        let taken = file.takes(&shortcut.keys(prefs));
        let elsewhere: Vec<_> =
            file.keys_of(id).map(|(keys, line)| format!("{keys}, line {line} of the file")).collect();
        let label = match keys.as_str() {
            _ if taken && !recording => "Taken by the file".to_owned(),
            _ if recording => "Press keys…".to_owned(),
            "" => "None".to_owned(),
            keys => keys.to_owned(),
        };
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .children((!elsewhere.is_empty()).then(|| {
                div().flex_none().text_size(ui::words(12.)).text_color(theme.faint).child(elsewhere.join(", "))
            }))
            .when(changed, |d| {
                d.child(ui::button(("reset", id.len() * 31 + id.as_bytes()[0] as usize), "Reset", &theme).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.recording = None;
                        if let Some(message) = keys::reset(id, cx) {
                            this.show_toast(message, cx);
                        }
                        cx.notify();
                    }),
                ))
            })
            .child(
                ui::button(id, label, &theme)
                    .min_w(px(72.))
                    .justify_center()
                    .when(recording, |d| d.border_color(theme.accent))
                    .when(keys.is_empty() && !recording, |d| d.text_color(theme.faint))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.recording = if this.recording == Some(id) { None } else { Some(id) };
                        this.focus_main(window, cx);
                        cx.notify();
                    })),
            );
        div()
            .px_4()
            .h(px(42.))
            .flex()
            .items_center()
            .child(div().flex_1().child(tr(shortcut.label)))
            .child(control)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_in_one_group() {
        let grouped: Vec<_> = GROUPS.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
        for shortcut in keys::SHORTCUTS {
            assert_eq!(grouped.iter().filter(|id| **id == shortcut.id).count(), 1, "{}", shortcut.id);
        }
        assert_eq!(grouped.len(), keys::SHORTCUTS.len());
    }
}
