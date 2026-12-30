//! The icon of every project: its own logo where its folder has one, otherwise
//! a coloured tile with its initials, until someone chooses something else.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Entity, FontWeight, ObjectFit, PathPromptOptions, Pixels, Point, RenderImage, Rgba,
    Subscription, SvgRenderer, Window, div, img, prelude::*, px, rgb,
};
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::prefs::Prefs;
use crate::sidebar::project;
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};
use crate::workspace::{Page, Workspace};

/// Top and bottom of a tile. New projects take the first colour used least, so
/// neighbours differ.
const COLORS: [(u32, u32); 12] = [
    (0x5aa9ff, 0x1f6feb),
    (0xffa94d, 0xec6a13),
    (0x56cf78, 0x1f9d45),
    (0xbf86ff, 0x8240e0),
    (0xff82ac, 0xe0356d),
    (0x4fcfc9, 0x12908f),
    (0xffcc4d, 0xd99400),
    (0xff7d72, 0xd4342c),
    (0x8b90ff, 0x4d4ed6),
    (0xabd152, 0x65941a),
    (0xc49b76, 0x87603d),
    (0x94949e, 0x565660),
];
/// The color of a project as it is picked.
pub fn ink(color: usize, dark: bool) -> gpui::Hsla {
    let (light, deep) = COLORS[color.min(GREY)];
    rgb(if dark { light } else { deep }).into()
}

/// So much of `other` in `color`.
fn mixed(color: u32, other: u32, share: f32) -> gpui::Rgba {
    let (a, b) = (rgb(color), rgb(other));
    let mix = |a: f32, b: f32| a + (b - a) * share;
    gpui::Rgba { r: mix(a.r, b.r), g: mix(a.g, b.g), b: mix(a.b, b.b), a: 1. }
}

/// So high is the card of an icon, for each point it is wide; and so much of the
/// one behind it shows.
const CARD: (f32, f32) = (0.75, 0.15);

/// A folder: a black card, wider than high, with a little of its color rising from
/// below. A brighter one shows behind it while a terminal is open there.
fn cards(color: usize, wide: f32, plate: Option<gpui::Hsla>, more: bool, dark: bool) -> impl IntoElement + use<> {
    let (light, deep) = COLORS[color.min(GREY)];
    let stop = gpui::linear_color_stop;
    let falling = |top: gpui::Hsla, bottom: gpui::Hsla| gpui::linear_gradient(180., stop(top, 0.), stop(bottom, 1.));
    let (high, behind) = (wide * CARD.0, wide * CARD.1);
    let round = px(high * 0.33);
    let white = |alpha: f32| gpui::hsla(0., 0., 1., alpha);
    let black = |alpha: f32| gpui::hsla(0., 0., 0., alpha);
    let (back, face, rims) = match dark {
        true => (
            falling(mixed(0x77777e, light, 0.45).into(), rgb(0x2a2a2e).into()),
            falling(rgb(0x19191c).into(), mixed(0x111113, deep, 0.27).into()),
            (gpui::Hsla::from(mixed(light, 0xffffff, 0.5)).opacity(0.5), white(0.15)),
        ),
        false => (
            falling(mixed(0xc4c4ca, light, 0.55).into(), white(1.)),
            falling(white(1.), mixed(0xffffff, light, 0.26).into()),
            (gpui::Hsla::from(rgb(deep)).opacity(0.3), black(0.14)),
        ),
    };
    let page = if dark { black(1.) } else { white(1.) };
    let card =
        |fill: gpui::Background, rim: gpui::Hsla| div().absolute().rounded(round).border_1().border_color(rim).bg(fill);
    div()
        .absolute()
        .inset_0()
        .when(more, |d| {
            d.child(card(back, rims.0).top_0().left(px(wide * 0.12)).right(px(wide * 0.12)).h(px(high)))
                .child(div().absolute().top(px(behind - 1.)).left_0().right_0().h(px(high)).rounded(round).bg(page))
        })
        .child(
            card(plate.map_or(face, Into::into), rims.1)
                .top(px(if more { behind } else { behind / 2. }))
                .left_0()
                .right_0()
                .h(px(high)),
        )
}

/// For what is no project of its own.
const GREY: usize = COLORS.len() - 1;
const SYMBOLS: [&str; 14] = [
    "code", "terminal", "globe", "home", "chat", "chart", "cart", "camera", "music", "star", "heart", "bolt", "spark",
    "tool",
];
/// Pixels on a side that a logo is kept at.
const LOGO: u32 = 128;
const PANEL: (f32, f32) = (268., 330.);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Face {
    /// The project's own logo, or its initials.
    #[default]
    Auto,
    /// Letters or an emoji.
    Text(String),
    /// One of `SYMBOLS`.
    Symbol(String),
    /// A picture kept by `keep_picture`.
    Picture(PathBuf),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub color: usize,
    pub face: Face,
}

#[derive(Clone)]
pub struct Logo {
    image: Arc<RenderImage>,
    /// What makes a see-through logo readable on any background.
    plate: Option<Rgba>,
}

/// Logos by where they come from: a project, or a picture someone chose.
/// `None` while looking, and when there is none.
#[derive(Default)]
pub struct Logos(HashMap<String, Option<Logo>>);

/// Changes the icon of one project.
#[derive(Clone)]
pub struct IconPanel {
    path: String,
    at: Point<Pixels>,
    text: Entity<TextInput>,
    _typed: std::rc::Rc<Subscription>,
}

/// What a project goes by in the settings.
pub fn key(path: &str) -> &str {
    if project(path) == "Scratch" { "Scratch" } else { path }
}

/// "refix-lp" is RL, "tivecode" is T.
pub fn initials(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric()).filter_map(|word| word.chars().next());
    let letters: String = words.take(2).flat_map(char::to_uppercase).collect();
    if letters.is_empty() { "#".into() } else { letters }
}

/// As much of what was typed as fits: one emoji, or two letters.
fn fitting(text: &str) -> String {
    let text = text.trim();
    let most = if text.graphemes(true).next().is_some_and(|g| g.is_ascii()) { 2 } else { 1 };
    text.graphemes(true).take(most).collect()
}

fn least_used(looks: impl Iterator<Item = usize>) -> usize {
    let mut used = [0; GREY];
    looks.filter(|color| *color < GREY).for_each(|color| used[color] += 1);
    (0..GREY).min_by_key(|color| used[*color]).unwrap_or(0)
}

/// Looking into some folders makes macOS ask the user for permission, which a
/// logo is not worth.
fn is_private(path: &Path) -> bool {
    let Some(home) = std::env::home_dir() else { return true };
    let Ok(inside) = path.strip_prefix(&home) else { return !path.starts_with("/tmp") };
    let private = ["Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures"];
    inside.components().next().is_none_or(|first| private.iter().any(|name| first.as_os_str() == *name))
}

/// Where projects tend to keep their logo, best first.
fn find_logo(folder: &Path, svg: &SvgRenderer) -> Option<Logo> {
    const PLACES: [&str; 9] =
        ["", "public", "static", "assets", "app", "src/app", "src/assets", "website/public", "website/assets"];
    const NAMES: [&str; 13] = [
        "apple-touch-icon.png",
        "apple-touch-icon-180x180.png",
        "icon-512.png",
        "icon-512x512.png",
        "app-icon.png",
        "icon.png",
        "icon.svg",
        "favicon.svg",
        "favicon.png",
        "logo.svg",
        "logo.png",
        "favicon.ico",
        "favicon-32x32.png",
    ];
    if is_private(folder) {
        return None;
    }
    let mut places: Vec<_> = PLACES.iter().map(|place| folder.join(place)).collect();
    // One repository, several apps.
    for group in ["apps", "packages", "crates"] {
        let Ok(entries) = std::fs::read_dir(folder.join(group)) else { continue };
        let mut apps: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        apps.sort();
        places.extend(apps.iter().flat_map(|app| ["public", "assets", "src/app"].map(|place| app.join(place))));
    }
    places.retain(|place| place.is_dir());
    let files = places.iter().flat_map(|place| NAMES.map(|name| place.join(name)));
    files.filter(|file| file.is_file()).find_map(|file| read_logo(&file, svg))
}

fn read_logo(path: &Path, svg: &SvgRenderer) -> Option<Logo> {
    let bytes = std::fs::read(path).ok()?;
    // Blue first, as GPUI wants it.
    let pixels = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let small = svg.render_single_frame(&bytes, 1.).ok()?;
        let width = small.size(0).width.0.max(1) as f32;
        let sharp = svg.render_single_frame(&bytes, (LOGO as f32 / width).clamp(0.05, 16.)).ok()?;
        let size = sharp.size(0);
        image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, sharp.as_bytes(0)?.to_vec())?
    } else {
        let mut pixels = image::load_from_memory(&bytes).ok()?.into_rgba8();
        pixels.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
        pixels
    };
    // A wordmark is unreadable this small.
    let (width, height) = (pixels.width() as f32, pixels.height() as f32);
    if width.max(height) > width.min(height) * 1.3 {
        return None;
    }
    let pixels = image::DynamicImage::from(pixels);
    let shrinks = pixels.width() > LOGO || pixels.height() > LOGO;
    let pixels = if shrinks { pixels.resize(LOGO, LOGO, FilterType::Triangle) } else { pixels }.into_rgba8();
    let plate = plate(&pixels)?;
    Some(Logo { image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])), plate })
}

/// White behind a dark see-through logo and black behind a light one. Nothing
/// at all when there is nothing to see.
fn plate(pixels: &image::RgbaImage) -> Option<Option<Rgba>> {
    let solid: Vec<_> = pixels.pixels().filter(|pixel| pixel.0[3] > 128).collect();
    if solid.is_empty() {
        return None;
    }
    let light = |pixel: &&image::Rgba<u8>| {
        let [blue, green, red, _] = pixel.0.map(f32::from);
        (0.2 * red + 0.7 * green + 0.1 * blue) / 255.
    };
    // Rounded corners alone leave more than this.
    let has_plate = solid.len() as f32 <= 0.74 * (pixels.width() * pixels.height()) as f32;
    // Black on black is a hole in the sidebar.
    if !has_plate && solid.iter().filter(|pixel| light(pixel) > 0.4).count() * 50 < solid.len() {
        return None;
    }
    if !has_plate {
        return Some(None);
    }
    let light = solid.iter().map(light).sum::<f32>() / solid.len() as f32;
    Some(Some(if light > 0.7 { rgb(0x1c1c1f) } else { rgb(0xffffff) }))
}

fn pictures_folder() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".tivecode/icons")
}

/// Keeps a small copy, so that the original can go.
fn keep_picture(from: &Path, svg: &SvgRenderer) -> Option<(PathBuf, Logo)> {
    let logo = read_logo(from, svg)?;
    let size = logo.image.size(0);
    let mut pixels =
        image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, logo.image.as_bytes(0)?.to_vec())?;
    pixels.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    std::fs::create_dir_all(pictures_folder()).ok()?;
    let to = pictures_folder().join(format!("{}.png", chrono::Local::now().timestamp_millis()));
    pixels.save(&to).ok()?;
    Some((to, logo))
}

impl Workspace {
    /// Gives new projects a colour, and looks for their logos.
    pub fn meet_projects(&mut self, window: &Window, cx: &mut Context<Self>) {
        let sessions = &self.transcript.read(cx).replica.sessions;
        let mut keys: Vec<String> = Vec::new();
        for path in sessions.iter().filter_map(|session| session.cwd.as_deref()) {
            let key = key(path);
            if !self.logos.0.contains_key(key) && !keys.iter().any(|known| known == key) {
                keys.push(key.to_owned());
            }
        }
        if keys.is_empty() {
            return;
        }
        let looks = &cx.global::<Prefs>().projects;
        if keys.iter().any(|key| !looks.contains_key(key)) {
            let keys = keys.clone();
            Prefs::change(cx, |prefs| {
                for key in keys.into_iter().filter(|key| key != "Scratch") {
                    let color = least_used(prefs.projects.values().map(|look| look.color));
                    prefs.projects.entry(key).or_insert(Look { color, face: Face::Auto });
                }
                prefs.projects.entry("Scratch".into()).or_insert(Look { color: GREY, face: Face::Auto });
            });
        }
        let looks = &cx.global::<Prefs>().projects;
        let pictures = looks.values().filter_map(|look| match &look.face {
            Face::Picture(path) => Some(path.to_string_lossy().into_owned()),
            _ => None,
        });
        let pictures: Vec<_> = pictures.filter(|path| !self.logos.0.contains_key(path)).collect();
        self.logos.0.extend(keys.iter().chain(&pictures).map(|key| (key.clone(), None)));
        let svg = cx.svg_renderer();
        // A folder of the same name here would be another project.
        let keys = if self.is_here() { keys } else { Vec::new() };
        let looking = cx.background_executor().spawn(async move {
            let own = keys.into_iter().filter_map(|key| Some((find_logo(Path::new(&key), &svg)?, key)));
            let own: Vec<_> = own.collect();
            let chosen = pictures.into_iter().filter_map(|path| Some((read_logo(Path::new(&path), &svg)?, path)));
            own.into_iter().chain(chosen).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = looking.await;
            this.update(cx, |this, cx| {
                this.logos.0.extend(found.into_iter().map(|(logo, key)| (key, Some(logo))));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The icon of the project in this folder, `size` points on a side.
    pub fn project_icon(&self, path: &str, size: f32, theme: &Theme, cx: &gpui::App) -> AnyElement {
        self.project_card(path, size, false, theme, cx)
    }

    /// The same, and whether `more` is going on there.
    pub fn project_card(&self, path: &str, size: f32, more: bool, theme: &Theme, cx: &gpui::App) -> AnyElement {
        let key = key(path);
        let look = cx.global::<Prefs>().projects.get(key).cloned();
        let look = look.unwrap_or(Look { color: GREY, face: Face::Auto });
        let wide = size * 1.1;
        let high = wide * CARD.0;
        let tile = |plate| {
            div()
                .relative()
                .flex_none()
                .w(px(wide))
                .h(px(high + wide * CARD.1))
                .when(more, |d| d.pt(px(wide * CARD.1)))
                .flex()
                .items_center()
                .justify_center()
                .child(cards(look.color, wide, plate, more, theme.dark))
        };
        let logo = match &look.face {
            Face::Auto => self.logos.0.get(key),
            Face::Picture(path) => self.logos.0.get(&*path.to_string_lossy()),
            _ => None,
        };
        if let Some(Some(logo)) = logo {
            let picture =
                img(logo.image.clone()).size(px(high * 0.8)).object_fit(ObjectFit::Contain).rounded(px(high * 0.2));
            return tile(logo.plate.map(Into::into)).child(picture).into_any_element();
        }
        let ink: gpui::Hsla = rgb(if theme.dark { 0xe9e9ec } else { 0x2a2a2d }).into();
        let tile = tile(None).text_color(ink);
        if let Face::Symbol(name) = &look.face
            && let Some(name) = SYMBOLS.iter().find(|symbol| *symbol == name)
        {
            let symbol = gpui::svg().path(*name).size(px(high * 0.72)).text_color(ink);
            return tile.child(symbol).into_any_element();
        }
        let text = match look.face {
            Face::Text(text) if !text.is_empty() => text,
            _ => initials(project(path)),
        };
        let share = match text.chars().filter(|c| c.is_alphanumeric()).count() {
            0 => 0.78,
            1 => 0.66,
            _ => 0.52,
        };
        tile.text_size(px(high * share))
            .line_height(px(high))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text)
            .into_any_element()
    }

    fn change_look(path: &str, cx: &mut Context<Self>, change: impl FnOnce(&mut Look)) {
        let key = key(path).to_owned();
        Prefs::change(cx, |prefs| {
            let look = prefs.projects.entry(key).or_default();
            let before = look.face.clone();
            change(look);
            // The copy was only for this.
            if let Face::Picture(old) = before
                && look.face != Face::Picture(old.clone())
                && old.starts_with(pictures_folder())
            {
                std::fs::remove_file(old).ok();
            }
        });
    }

    pub fn show_icon_panel(&mut self, path: String, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let typed = match cx.global::<Prefs>().projects.get(key(&path)).map(|look| &look.face) {
            Some(Face::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let text = cx.new(|cx| TextInput::new("Letters or an emoji", &typed, cx));
        let subscription = cx.subscribe_in(&text, window, |this, text, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                let Some(panel) = &this.icon_panel else { return };
                let typed = fitting(text.read(cx).text());
                Self::change_look(&panel.path.clone(), cx, |look| {
                    if !typed.is_empty() {
                        look.face = Face::Text(typed);
                    } else if matches!(look.face, Face::Text(_)) {
                        look.face = Face::Auto;
                    }
                });
            }
            InputEvent::Submit | InputEvent::Cancel => {
                this.icon_panel = None;
                this.focus_main(window, cx);
                cx.notify();
            }
            _ => {}
        });
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        window.focus(&gpui::Focusable::focus_handle(text.read(cx), cx), cx);
        self.row_menu = None;
        self.icon_panel = Some(IconPanel { path, at, text, _typed: subscription.into() });
        cx.notify();
    }

    fn choose_picture(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use as icon".into()) };
        let chosen = cx.prompt_for_paths(options);
        let svg = cx.svg_renderer();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            let kept = cx.background_executor().spawn(async move { keep_picture(&file, &svg) }).await;
            this.update(cx, |this, cx| match kept {
                Some((file, logo)) => {
                    this.logos.0.insert(file.to_string_lossy().into_owned(), Some(logo));
                    Self::change_look(&path, cx, |look| look.face = Face::Picture(file));
                }
                None => this.show_toast("That did not work as an icon. Choose a square picture.".into(), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn render_icon_panel(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let panel = self.icon_panel.as_ref()?;
        let look = cx.global::<Prefs>().projects.get(key(&panel.path)).cloned().unwrap_or_default();
        // The composer is always on top, so stay clear of it.
        let mut floor = f32::from(window.viewport_size().height) - 8.;
        if self.page == Page::Chat && f32::from(panel.at.x) + PANEL.0 > self.composer_at.left {
            floor = self.composer_at.top - 8.;
        }
        let top = f32::from(panel.at.y).min(floor - PANEL.1).max(8.);
        let left = f32::from(panel.at.x).min(f32::from(window.viewport_size().width) - PANEL.0 - 8.).max(8.);

        let colors = (0..COLORS.len()).map(|ix| {
            let path = panel.path.clone();
            let fill = ink(ix, theme.dark);
            div()
                .id(("color", ix))
                .reachable(&theme)
                .aria_label(format!("Colour {}", ix + 1))
                .size(px(32.))
                .p(px(3.))
                .rounded_full()
                .border_2()
                .border_color(if look.color == ix { theme.text } else { gpui::transparent_black() })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let shows_logo = this.logos.0.get(key(&path)).is_some_and(Option::is_some);
                    Self::change_look(&path, cx, |look| {
                        look.color = ix;
                        // A logo has no use for a colour, so this asks for a tile.
                        if matches!(look.face, Face::Picture(_)) || (shows_logo && look.face == Face::Auto) {
                            look.face = Face::Text(initials(project(&path)));
                        }
                    });
                }))
                .child(div().size_full().rounded_full().bg(fill))
        });
        let symbols = SYMBOLS.iter().enumerate().map(|(ix, name)| {
            let path = panel.path.clone();
            let chosen = look.face == Face::Symbol((*name).into());
            ui::icon_button(("symbol", ix), name, &theme).size(px(32.)).when(chosen, |d| d.bg(theme.active)).on_click(
                cx.listener(move |_, _, _, cx| {
                    Self::change_look(&path, cx, |look| look.face = Face::Symbol((*name).into()));
                }),
            )
        });
        let [picture, reset, closes] = [(); 3].map(|()| panel.path.clone());
        let head =
            div().flex().items_center().gap(px(12.)).child(self.project_icon(&panel.path, 44., &theme, cx)).child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(project(&panel.path).to_owned()))
                    .child(div().text_size(ui::words(12.)).text_color(theme.faint).child(tr("Project icon"))),
            );
        Some(
            div()
                .id("icon-panel")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(PANEL.0))
                .h(px(PANEL.1))
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .occlude()
                .glass(Glass::Menu, 14., &theme)
                .text_size(ui::words(13.))
                .text_color(theme.text)
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    this.icon_panel = None;
                    this.focus_main(window, cx);
                    cx.notify();
                }))
                .child(head)
                .child(ui::field(&panel.text, &theme))
                .child(div().flex().flex_wrap().gap(px(9.)).children(colors))
                .child(div().flex().flex_wrap().gap(px(2.)).children(symbols))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(ui::button("icon-picture", "Choose picture…", &theme).on_click(
                            cx.listener(move |this, _, window, cx| this.choose_picture(picture.clone(), window, cx)),
                        ))
                        .when(look.face != Face::Auto, |d| {
                            d.child(ui::button("icon-reset", "Reset", &theme).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    Self::change_look(&reset, cx, |look| look.face = Face::Auto);
                                    if let Some(panel) = &this.icon_panel {
                                        panel.text.clone().update(cx, |text, cx| text.set_text("", cx));
                                    }
                                },
                            )))
                        })
                        .child(div().flex_1())
                        .child(ui::button("close-project", "Close project", &theme).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.icon_panel = None;
                                this.request(serde_json::json!({"type": "project_close", "folder": closes}), cx);
                                cx.notify();
                            },
                        ))),
                )
                .map(|panel| crate::motion::opens("icon-panel-in", panel)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{COLORS, GREY, fitting, initials, is_private, least_used, plate};

    #[test]
    fn initials_tell_related_projects_apart() {
        assert_eq!(initials("tivecode"), "T");
        assert_eq!(initials("refix-lp"), "RL");
        assert_eq!(initials("tivecode.feat-mac"), "TF");
        assert_eq!(initials("--"), "#");
    }

    #[test]
    fn typed_icons_fit() {
        assert_eq!(fitting(" abc"), "ab");
        assert_eq!(fitting("\u{1f468}\u{200d}\u{1f4bb}\u{1f680}"), "\u{1f468}\u{200d}\u{1f4bb}");
    }

    #[test]
    fn colours_repeat_only_once_all_are_used() {
        let mut used = vec![GREY];
        for _ in 0..COLORS.len() - 1 {
            let next = least_used(used.iter().copied());
            assert!(!used.contains(&next));
            used.push(next);
        }
        assert_eq!(least_used(used.into_iter()), 0);
    }

    #[test]
    fn looking_for_logos_never_asks_for_permission() {
        let home = std::env::home_dir().unwrap();
        assert!(is_private(&home));
        assert!(is_private(&home.join("Downloads/site")));
        assert!(is_private("/Volumes/disk/site".as_ref()));
        assert!(!is_private(&home.join("dev/site")));
    }

    #[test]
    fn see_through_logos_get_a_background() {
        let filled = |color: [u8; 4], share: u32| {
            image::RgbaImage::from_fn(10, 10, |_, y| image::Rgba(if y < share { color } else { [0; 4] }))
        };
        assert_eq!(plate(&filled([0; 4], 10)), None);
        assert_eq!(plate(&filled([9, 9, 9, 255], 10)), None);
        assert_eq!(plate(&filled([9, 200, 9, 255], 10)), Some(None));
        assert_eq!(plate(&filled([9, 9, 9, 255], 4)).unwrap(), Some(gpui::rgb(0xffffff)));
        assert_eq!(plate(&filled([255; 4], 4)).unwrap(), Some(gpui::rgb(0x1c1c1f)));
    }
}
