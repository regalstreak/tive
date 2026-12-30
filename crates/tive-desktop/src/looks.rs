//! How Tive looks and moves: the page of the settings about it, colors of one's
//! own, and the icon in the Dock.

use gpui::{App, Context, Entity, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use serde_json::json;
use tive_core::look::{Look, hex};

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::prefs::{Appearance, Prefs};
use crate::settings::choices;
use crate::terminal::Looks;
use crate::theme::{ACCENTS, MONO, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

/// Still if the user wants that, here or in all of the system; and the colors of all.
pub fn follow(prefs: &Prefs, cx: &mut App) {
    cx.set_reduce_motion(prefs.motion == "off" || crate::mac::wants_stillness());
    if let Some(looks) = cx.try_global::<Looks>() {
        show_everywhere(prefs.looks_everywhere, looks);
    }
}

/// The colors of the terminals for all of the app, or not.
pub fn show_everywhere(everywhere: bool, looks: &Looks) {
    match everywhere {
        true => crate::theme::set_looks(looks.dark.clone(), looks.light.clone()),
        false => crate::theme::set_looks(None, None),
    }
}

/// The icon in another dress: dark and light turned around, or its blue in the user's color.
fn dressed(kind: &str, accent: usize) -> Option<Vec<u8>> {
    let mut picture = image::load_from_memory(include_bytes!("../assets/app-icon.png")).ok()?.into_rgba8();
    let (_, color, _) = ACCENTS[accent.min(ACCENTS.len() - 1)];
    let color = [16, 8, 0].map(|shift| (color >> shift & 255) as f32);
    for pixel in picture.pixels_mut() {
        let [r, g, b, _] = pixel.0.map(f32::from);
        let is_blue = b - r > 60.;
        let new = match (kind, is_blue) {
            ("light", false) => [255. - r, 255. - g, 255. - b],
            ("colour", true) => {
                // As bright as it was there.
                let light = b / 255.;
                color.map(|part| part * light)
            }
            _ => continue,
        };
        for (part, new) in pixel.0.iter_mut().zip(new) {
            *part = new.clamp(0., 255.) as u8;
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

pub fn show_icon(prefs: &Prefs) {
    let png = if prefs.app_icon == "usual" { None } else { dressed(&prefs.app_icon, prefs.accent) };
    crate::mac::set_icon(png.as_deref());
}

/// Colors that are being made.
pub struct Making {
    look: Look,
    /// Which of them is in the field: the four that are not numbered, then the sixteen.
    chosen: usize,
    field: Entity<TextInput>,
    dark: bool,
}

const NAMES: [&str; 4] = ["Behind the text", "Text", "Cursor", "What is selected"];
const NUMBERED: [&str; 8] = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];

fn color_name(at: usize) -> String {
    match at.checked_sub(NAMES.len()) {
        None => NAMES[at].into(),
        Some(at) if at < 8 => NUMBERED[at].into(),
        Some(at) => format!("Bright {}", NUMBERED[at % 8].to_lowercase()),
    }
}

fn color_at(look: &mut Look, at: usize) -> &mut u32 {
    match at {
        0 => &mut look.background,
        1 => &mut look.foreground,
        2 => &mut look.cursor,
        3 => &mut look.selection,
        at => &mut look.ansi[at - NAMES.len()],
    }
}

/// What to begin with where nothing was chosen: ours.
fn usual(dark: bool) -> Look {
    let known = tive_core::look::known();
    let look = known.into_iter().find(|look| look.is_dark() == dark && (!dark || look.name == "Dracula"));
    look.unwrap_or_default()
}

impl Workspace {
    fn make_look(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let used = if dark { &replica.look_dark } else { &replica.look_light };
        let mut look = used.clone().unwrap_or_else(|| usual(dark));
        // The one that is used stays as it is.
        if !look.name.starts_with("My ") {
            look.name = format!("My {}", if look.name.is_empty() { "colours" } else { &look.name });
        }
        let field = cx.new(|cx| TextInput::new("#1a2b3c", &format!("#{:06x}", look.background), cx));
        cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Changed | InputEvent::Submit) {
                let color = hex(field.read(cx).text()).filter(|_| field.read(cx).text().trim().len() >= 6);
                if let Some((making, color)) = this.making.as_mut().zip(color) {
                    let at = making.chosen;
                    if std::mem::replace(color_at(&mut making.look, at), color) != color {
                        this.keep_look(cx);
                    }
                }
            }
        })
        .detach();
        self.making = Some(Making { look, chosen: 0, field, dark });
        cx.notify();
    }

    /// The bridge keeps it, and every device shows it.
    fn keep_look(&mut self, cx: &mut Context<Self>) {
        let Some(making) = &self.making else { return };
        // A dot in its name would be taken for an ending.
        let (name, text) = (format!("{}.conf", making.look.name), making.look.written());
        self.request(json!({"type": "look_import", "name": name, "text": text}), cx);
        cx.notify();
    }

    fn render_making(&self, making: &Making, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let mut look = making.look.clone();
        let swatches = (0..NAMES.len() + 16).map(|at| {
            let color = *color_at(&mut look, at);
            let chosen = at == making.chosen;
            div()
                .id(("own-colour", at))
                .reachable(&theme)
                .aria_label(color_name(at))
                .size(px(30.))
                .p(px(3.))
                .rounded(px(9.))
                .border_2()
                .border_color(if chosen { theme.text } else { gpui::transparent_black() })
                .cursor_pointer()
                .hint(color_name(at))
                .child(div().size_full().rounded(px(5.)).border_1().border_color(theme.hairline).bg(rgb(color)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(making) = &mut this.making {
                        making.chosen = at;
                        let color = *color_at(&mut making.look, at);
                        making.field.update(cx, |field, cx| field.set_text(&format!("#{color:06x}"), cx));
                    }
                    cx.notify();
                }))
        });
        let words = [("$ cargo test", 1), ("error", 5), ("ok", 6), ("warning", 7), ("note", 8), ("note", 9)];
        let mut sample = making.look.clone();
        let sample = div()
            .px(px(14.))
            .py(px(10.))
            .rounded(px(9.))
            .border_1()
            .border_color(theme.hairline)
            .bg(rgb(making.look.background))
            .flex()
            .gap(px(12.))
            .font_family(MONO)
            .text_size(ui::words(12.))
            .children(words.map(|(word, at)| div().text_color(rgb(*color_at(&mut sample, at))).child(word)));
        let done = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.making = None;
            cx.notify();
        });
        div()
            .p(px(16.))
            .glass(Glass::Card, 14., &theme)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .child(SharedString::from(making.look.name.clone())),
                    )
                    .child(ui::button("own-done", "Done", &theme).on_click(done)),
            )
            .child(sample)
            .child(div().flex().flex_wrap().gap(px(2.)).children(swatches))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().w(px(150.)).text_color(theme.muted).child(color_name(making.chosen)))
                    .child(ui::field(&making.field, &theme).w(px(130.))),
            )
            .children((making.look.is_dark() != making.dark).then(|| {
                let other = if making.dark { "light" } else { "dark" };
                let says = format!("With this behind the text, it is used in the {other}");
                div().text_size(ui::words(12.)).text_color(theme.working).child(says)
            }))
    }

    /// A number in the settings: a step down, what it is, a step up.
    fn step_setting(
        id: &'static str,
        shown: String,
        theme: Theme,
        change: fn(&mut Prefs, f32),
    ) -> impl IntoElement + use<> {
        let step = |side: &'static str, icon: &'static str, by: f32| {
            ui::icon_button(gpui::ElementId::Name(format!("{id}-{side}").into()), icon, &theme)
                .on_click(move |_, _, cx| Prefs::change(cx, |prefs| change(prefs, by)))
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(step("less", "minimize", -1.))
            .child(div().w(px(52.)).text_center().child(shown))
            .child(step("more", "plus", 1.))
    }

    pub fn render_languages(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = cx.global::<Prefs>().language.clone();
        let choose = |name: String, cx: &mut App| {
            Prefs::change(cx, |prefs| prefs.language = if name == "English" { String::new() } else { name });
            crate::lang::choose(&cx.global::<Prefs>().language);
            // The menu bar is made of words as well.
            crate::keys::apply(cx);
        };
        let all = crate::lang::all().into_iter().enumerate().map(|(ix, name)| {
            let is_now = name == now || now.is_empty() && name == "English";
            ui::tab(("language", ix), name.clone(), is_now, &theme)
                .when(is_now, |d| d.relative().child(ui::chosen_here("language")))
                .on_click(move |_, _, cx| choose(name.clone(), cx))
        });
        let more = ui::icon_button("own-language", "plus", &theme)
            .hint("Make another language: a file with all there is to say")
            .on_click(cx.listener(|this, _, _, cx| match crate::lang::begin() {
                Ok(path) => crate::changes::open_file(&path, None, cx),
                Err(error) => this.show_toast(format!("Could not make the file: {error}"), cx),
            }));
        let all =
            div().relative().flex().gap(px(4.)).child(ui::gliding("language", Glass::Chosen, 8., &theme)).children(all);
        div().flex().items_center().gap(px(4.)).child(all).child(more)
    }

    pub fn render_looks(&self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let _ = window;
        let prefs = cx.global::<Prefs>().clone();
        let toggle = |id: &'static str, on: bool, change: fn(&mut Prefs)| {
            ui::toggle(id, on, &theme).on_click(move |_, _, cx| Prefs::change(cx, change)).into_any_element()
        };
        let row = |label: &'static str, about: &str, control: gpui::AnyElement| {
            let about = (!about.is_empty()).then(|| about.to_owned());
            ui::setting(label, about, control, &theme).into_any_element()
        };
        let appearance = [("System", Appearance::System), ("Dark", Appearance::Dark), ("Light", Appearance::Light)];
        let sizes = [("Small", 13.), ("Default", 14.), ("Large", 16.), ("Larger", 18.), ("Largest", 20.)];
        let motions = [("Natural", "natural"), ("Quick", "quick"), ("Off", "off")];
        let one_of = |all: &[(&'static str, &'static str)], now: &str| {
            all.iter().find(|(_, value)| *value == now).map_or(all[0].1, |(_, value)| *value)
        };
        let accents = self.render_accents(theme, cx).into_any_element();
        let first = [
            row(
                "Appearance",
                "",
                choices("appearance", &appearance, prefs.appearance, theme, |v, p| p.appearance = v).into_any_element(),
            ),
            row("Colour", "", accents),
            row(
                "Text size",
                "",
                choices("size", &sizes, prefs.text_size, theme, |v, p| p.text_size = v).into_any_element(),
            ),
            row("Language", "", self.render_languages(theme, cx).into_any_element()),
            row(
                "Movement",
                "It is off as well if your system is set to reduce motion",
                choices("motion", &motions, one_of(&motions, &prefs.motion), theme, |v, p| p.motion = v.to_owned())
                    .into_any_element(),
            ),
            row(
                "High contrast",
                "Text that recedes does so less, and lines are easier to see",
                toggle("high-contrast", prefs.high_contrast, |p| p.high_contrast = !p.high_contrast),
            ),
        ];
        let replica = &self.transcript.read(cx).replica;
        let names = [(true, &replica.look_dark), (false, &replica.look_light)].map(|(dark, look)| {
            let usual = if dark { "Dark: Tive" } else { "Light: Tive" };
            (dark, look.as_ref().map_or_else(|| usual.to_owned(), |look| look.name.clone()))
        });
        let themes = names.map(|(dark, name)| {
            let (id, edit) = if dark { ("look-dark", "own-dark") } else { ("look-light", "own-light") };
            div()
                .flex()
                .gap(px(2.))
                .child(
                    ui::button(id, name, &theme)
                        .on_click(cx.listener(move |this, _, window, cx| this.show_looks(dark, window, cx))),
                )
                .child(
                    ui::icon_button(edit, "edit", &theme)
                        .hint("Make one of your own from it")
                        .on_click(cx.listener(move |this, _, window, cx| this.make_look(dark, window, cx))),
                )
        });
        let colors = [
            row(
                "Terminal colours",
                "In the dark and in the light, on all your devices",
                div().flex().gap(px(10.)).children(themes).into_any_element(),
            ),
            row(
                "Use them for all of Tive",
                "Otherwise only for terminals",
                toggle("looks-everywhere", prefs.looks_everywhere, |p| p.looks_everywhere = !p.looks_everywhere),
            ),
        ];
        let percent = |share: f32| format!("{}%", (share * 100.).round());
        let blurs = crate::mac::BLURS;
        let glass = crate::mac::has_glass().then(|| {
            [
                row(
                    "Blur",
                    "Of what is behind the window. It shows once something can be seen through",
                    choices("blur", blurs, one_of(blurs, &prefs.blur), theme, |v, p| p.blur = v.to_owned())
                        .into_any_element(),
                ),
                row(
                    "See through the frame",
                    "How much of what is behind the window shows around the page",
                    Self::step_setting("see-through", percent(prefs.see_through), theme, |p, by| {
                        p.see_through = ((p.see_through * 10.).round() / 10. + by * 0.1).clamp(0., 1.);
                    })
                    .into_any_element(),
                ),
                row(
                    "See through the page",
                    "",
                    Self::step_setting("page-through", percent(prefs.page_see_through), theme, |p, by| {
                        p.page_see_through = (p.page_see_through + by * 0.1).clamp(0., 0.9);
                    })
                    .into_any_element(),
                ),
            ]
        });
        let icons = [("Usual", "usual"), ("Light", "light"), ("My colour", "colour")];
        let icon = cfg!(mac).then(|| {
            row(
                "Icon in the Dock",
                "While Tive runs",
                choices("app-icon", &icons, one_of(&icons, &prefs.app_icon), theme, |v, p| {
                    p.app_icon = v.to_owned();
                    show_icon(p);
                })
                .into_any_element(),
            )
        });
        let blocks = [
            row(
                "Room between blocks",
                "They are cards of their own then",
                choices("gap", &[("None", 0.), ("Some", 6.), ("More", 12.)], prefs.block_gap, theme, |v, p| {
                    p.block_gap = v;
                })
                .into_any_element(),
            ),
            row(
                "Dim what is not in use",
                "",
                choices("dim", &[("No", 0.), ("A little", 0.25), ("More", 0.5)], prefs.block_dim, theme, |v, p| {
                    p.block_dim = v;
                })
                .into_any_element(),
            ),
            row(
                "Hide the top of blocks",
                "It shows while the mouse is there. For blocks that are alone in their place",
                toggle("heads-hide", prefs.block_heads_hide, |p| p.block_heads_hide = !p.block_heads_hide),
            ),
        ];
        let sides = [("Top", "top"), ("Bottom", "bottom"), ("Left", "left"), ("Right", "right")];
        let bars = [
            row(
                "Tabs of a project",
                "Where they are, once there are several",
                choices("tabs-at", &sides, one_of(&sides, &prefs.tabs_at), theme, |v, p| p.tabs_at = v.to_owned())
                    .into_any_element(),
            ),
            row(
                "Hide the tabs",
                "They come while the mouse is at that edge",
                toggle("tabs-hide", prefs.tabs_hide, |p| p.tabs_hide = !p.tabs_hide),
            ),
            row(
                "List of chats",
                "It can also be a block among others: “List of chats as a block”",
                choices("sidebar-right", &[("Left", false), ("Right", true)], prefs.sidebar_right, theme, |v, p| {
                    p.sidebar_right = v;
                })
                .into_any_element(),
            ),
            row(
                "Bring it when it is hidden",
                "While the mouse is at its edge",
                toggle("sidebar-peeks", prefs.sidebar_peeks, |p| p.sidebar_peeks = !p.sidebar_peeks),
            ),
        ];
        let making = self.making.as_ref().map(|making| self.render_making(making, theme, cx));
        ui::page("Looks", &theme)
            .child(ui::card(first, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(colors, &theme))
            .children(making.map(|making| div().pt(px(14.)).child(making)))
            .child(div().h(px(14.)))
            .child(ui::card(bars, &theme))
            .child(div().h(px(14.)))
            .child(ui::card(blocks, &theme))
            .children((glass.is_some() || icon.is_some()).then(|| {
                let rows = glass.into_iter().flatten().chain(icon).collect::<Vec<_>>();
                div().pt(px(14.)).child(ui::card(rows, &theme))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_has_a_name_and_a_place() {
        let mut look = usual(true);
        for at in 0..20 {
            *color_at(&mut look, at) = at as u32;
        }
        assert_eq!((look.background, look.selection, look.ansi[0], look.ansi[15]), (0, 3, 4, 19));
        assert_eq!((color_name(5), color_name(13)), ("Red".into(), "Bright red".into()));
    }

    #[test]
    fn the_icon_keeps_its_shape_in_another_dress() {
        let read = |png: &[u8]| image::load_from_memory(png).unwrap().into_rgba8();
        let usual = read(include_bytes!("../assets/app-icon.png"));
        let (light, colour) = (read(&dressed("light", 0).unwrap()), read(&dressed("colour", 5).unwrap()));
        let at = |picture: &image::RgbaImage, x: u32, y: u32| {
            picture.get_pixel(x * picture.width() / 1024, y * picture.width() / 1024).0
        };
        assert!(at(&usual, 512, 150)[0] < 60 && at(&light, 512, 150)[0] > 190);
        assert_eq!(at(&usual, 512, 150), at(&colour, 512, 150));
        let bar = at(&colour, 660, 500);
        assert!(bar[1] > bar[2] && bar[1] > bar[0], "{bar:?}");
    }
}
