//! The first minutes: a few scenes over a glow in the user's own colour, while
//! the bridge is put in place behind them.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, BoxShadow, Context, FontWeight, Hsla, Keystroke, MouseButton, PathPromptOptions, Pixels,
    Window, canvas, div, fill, hsla, img, point, prelude::*, px, size,
};

use crate::keys;
use crate::mac;
use crate::prefs::{Appearance, Prefs};
use crate::service::{self, Service};
use crate::settings::choices;
use crate::sidebar::drag_window;
use crate::theme::{ACCENTS, Theme};
use crate::transcript::Transcript;
use crate::ui;
use crate::welcome::Progress;
use crate::workspace::{HEADER, Workspace};

/// From one colour to the next.
const RECOLOUR: f32 = 0.7;
/// How long the app takes to show through, and paper to fall.
const REVEAL: f32 = 0.9;
const FALL: f32 = 2.8;
const PIECES: usize = 170;
/// The shortcuts worth knowing on the first day, and what they do.
const TAUGHT: [(&str, &str); 3] =
    [("new-chat", "Start a chat"), ("beside", "Put one beside it"), ("search", "Find any chat")];

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Scene {
    Hello,
    Colour,
    Agents,
    Keys,
    Project,
}

const SCENES: [Scene; 5] = [Scene::Hello, Scene::Colour, Scene::Agents, Scene::Keys, Scene::Project];

pub struct Onboarding {
    scene: Scene,
    started: Instant,
    /// When this scene came up.
    since: Instant,
    /// What the glow was before the colour changed, and when it did.
    before: (usize, Instant),
    /// Shortcuts that were tried, and when.
    tried: Vec<(&'static str, Instant)>,
    /// The bridge answers, since then.
    ready: Option<Instant>,
    /// The app shows through.
    leaving: Option<Instant>,
}

impl Onboarding {
    pub fn new(cx: &gpui::App) -> Self {
        let now = Instant::now();
        let accent = cx.global::<Prefs>().accent;
        Self {
            scene: Scene::Hello,
            started: now,
            since: now,
            before: (accent, now),
            tried: Vec::new(),
            ready: None,
            leaving: None,
        }
    }
}

/// 0 before `from` seconds, 1 after another `takes`, and quick at first.
fn rise(at: f32, from: f32, takes: f32) -> f32 {
    1. - (1. - ((at - from) / takes).clamp(0., 1.)).powi(3)
}

/// Like `rise`, but goes a little too far and comes back.
fn pop(at: f32, from: f32, takes: f32) -> f32 {
    let t = ((at - from) / takes).clamp(0., 1.) - 1.;
    1. + 2.7 * t.powi(3) + 1.7 * t.powi(2)
}

/// The short way around the circle of hues.
fn blend(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let turn = (to.h - from.h + 1.5).rem_euclid(1.) - 0.5;
    let mix = |a: f32, b: f32| a + (b - a) * t;
    hsla((from.h + turn * t).rem_euclid(1.), mix(from.s, to.s), mix(from.l, to.l), 1.)
}

/// Looks random, and is the same every time.
fn chance(seed: usize) -> f32 {
    let x = (seed as f32 * 12.9898 + 4.1414).sin() * 43_758.547;
    x - x.floor()
}

/// Large soft lights that drift.
fn glow(color: Hsla, at: f32, strength: f32, theme: &Theme) -> gpui::Div {
    let lights = [
        // Across, down, size, hue beside the colour, pace.
        (0.22, 0.28, 330., -0.07, 0.31),
        (0.78, 0.22, 280., 0.09, 0.23),
        (0.66, 0.84, 380., 0., 0.19),
        (0.16, 0.88, 260., 0.16, 0.27),
    ];
    let alpha = if theme.dark { 0.85 } else { 0.5 } * strength;
    div().absolute().inset_0().overflow_hidden().children(lights.into_iter().enumerate().map(
        move |(ix, (x, y, across, hue, pace))| {
            let turn = at * pace + ix as f32 * 1.7;
            let light = hsla((color.h + hue).rem_euclid(1.), color.s, color.l, alpha);
            let (dx, dy) = (turn.sin() * 70., (turn * 1.3).cos() * 50.);
            let across = across * (1. + 0.08 * (turn * 1.9).sin());
            div()
                .absolute()
                .left(gpui::relative(x))
                .top(gpui::relative(y))
                .ml(px(dx - across / 2.))
                .mt(px(dy - across / 2.))
                .size(px(across))
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color: light,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(130.),
                    spread_radius: px(-20.),
                    inset: false,
                }])
        },
    ))
}

/// Words that come up one after another.
fn words(text: &str, across: f32, at: f32, from: f32) -> gpui::Div {
    div().flex().flex_wrap().justify_center().children(text.split_inclusive(' ').enumerate().map(|(ix, word)| {
        let shown = rise(at, from + ix as f32 * 0.075, 0.55);
        // A space at the end of an element would be lost.
        let gap = if word.ends_with(' ') { 0.26 } else { 0. };
        div().opacity(shown).mt(px(22. * (1. - shown))).mr(px(gap * across)).child(word.trim_end().to_owned())
    }))
}

/// Paper thrown up from below the middle, falling.
fn paper(at: f32, colors: Vec<Hsla>) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        for piece in 0..PIECES {
            let [a, b, c, d] = [0, 1, 2, 3].map(|n| chance(piece * 4 + n));
            let angle = -std::f32::consts::FRAC_PI_2 + (a - 0.5) * 2.1;
            let speed = 500. + 900. * b;
            // The air slows it down, and then it sinks.
            let flown = (1. - (-2.2 * at).exp()) / 2.2;
            let x = width / 2. + angle.cos() * speed * flown + (at * (2. + 3. * c) + d * 6.).sin() * 14.;
            let y = height * 0.62 + angle.sin() * speed * flown + 210. * at * at * (0.5 + 0.5 * c);
            // Seen from the side it is narrow.
            let turned = (at * (5. + 7. * d) + a * 6.).cos().abs().max(0.12);
            let (across, tall) = ((6. + 5. * c) * turned, 9. + 5. * a);
            let color = colors[piece % colors.len()].opacity((FALL - at).clamp(0., 0.6) / 0.6);
            let place = Bounds::new(bounds.origin + point(px(x), px(y)), size(px(across), px(tall)));
            window.paint_quad(fill(place, color).corner_radii(px(2.)));
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

impl Workspace {
    pub fn start_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding = Some(Onboarding::new(cx));
        cx.notify();
    }

    /// The app cannot be used yet: all there is to see is this.
    pub fn is_onboarding(&self) -> bool {
        self.onboarding.as_ref().is_some_and(|onboarding| onboarding.leaving.is_none())
    }

    /// Puts the bridge in place, unless this Mac has one.
    pub fn set_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let elsewhere = std::env::var_os("TIVE_URL").is_some();
        if self.progress == Progress::Working || elsewhere || Service::of_this_mac().is_set_up() {
            return;
        }
        self.install(window, cx);
    }

    /// The connection of this window was made before there was a bridge.
    fn connect_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.progress = Progress::Idle;
        self.lost_since = None;
        let transcript = cx.new(Transcript::new);
        self.columns_made += 1;
        let id = self.columns_made;
        let client = crate::connect(crate::endpoint());
        let column = Self::new_column(id, transcript.clone(), client, window, cx);
        (self.active, self.home, self.transcript) = (id, id, transcript);
        self.columns = vec![column];
    }

    fn go_to(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        if scene > Scene::Hello {
            self.set_up(window, cx);
        }
        if let Some(onboarding) = &mut self.onboarding {
            (onboarding.scene, onboarding.since) = (scene, Instant::now());
        }
        cx.notify();
    }

    fn next_scene(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(onboarding) = &self.onboarding else { return };
        let at = SCENES.iter().position(|scene| *scene == onboarding.scene).unwrap_or(0);
        match SCENES.get(at + 1) {
            // Nothing after this works without the bridge.
            Some(Scene::Keys) if onboarding.ready.is_none() => {}
            Some(scene) => self.go_to(*scene, window, cx),
            None => self.choose_first_project(window, cx),
        }
    }

    fn choose_first_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Start here".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned())
            {
                this.update_in(cx, |this, window, cx| this.leave_onboarding(Some(path), window, cx)).ok();
            }
        })
        .detach();
    }

    fn leave_onboarding(&mut self, folder: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.page = crate::workspace::Page::Chat;
        self.new_chat(folder, window, cx);
        mac::play("Hero");
        if let Some(onboarding) = &mut self.onboarding {
            onboarding.leaving = Some(Instant::now());
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f32(FALL)).await;
            this.update(cx, |this, cx| {
                this.onboarding.take_if(|onboarding| onboarding.leaving.is_some());
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Keys pressed meanwhile. True if they are not for anything else.
    pub fn onboarding_key(&mut self, pressed: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.is_onboarding() {
            return false;
        }
        let keys = pressed.unparse(keys::HERE);
        // Quitting, hiding and closing go on working.
        if ["cmd-q", "cmd-h", "cmd-m", "cmd-w"].contains(&keys.as_str()) {
            return false;
        }
        if pressed.key == "enter" {
            self.next_scene(window, cx);
        }
        let prefs = cx.global::<Prefs>();
        let taught = TAUGHT.iter().find(|(id, _)| keys::find(id).is_some_and(|s| s.keys(prefs) == keys));
        if let Some(onboarding) = self.onboarding.as_mut().filter(|onboarding| onboarding.scene == Scene::Keys)
            && let Some((id, _)) = taught
            && !onboarding.tried.iter().any(|(tried, _)| tried == id)
        {
            onboarding.tried.push((id, Instant::now()));
            mac::play(if onboarding.tried.len() == TAUGHT.len() { "Glass" } else { "Pop" });
        }
        cx.notify();
        true
    }

    /// Changes the colour of the app, and lets the glow follow.
    pub fn choose_accent(&mut self, accent: usize, cx: &mut Context<Self>) {
        let before = cx.global::<Prefs>().accent;
        if before == accent {
            return;
        }
        if let Some(onboarding) = &mut self.onboarding {
            onboarding.before = (before, Instant::now());
        }
        Prefs::change(cx, |prefs| prefs.accent = accent);
        crate::theme::set_accent(accent);
        cx.refresh_windows();
    }

    /// Everything there is to see until the app shows through, and then what
    /// is still in the air.
    pub fn render_onboarding(&mut self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let connected = self.transcript.read(cx).replica.connected && self.progress != Progress::Working;
        let onboarding = self.onboarding.as_mut()?;
        if connected && onboarding.ready.is_none() {
            onboarding.ready = Some(Instant::now());
        }
        let still = cx.reduce_motion();
        if !still {
            window.request_animation_frame();
        }
        // Without motion everything is where it ends up.
        let after = |since: Instant| if still { 60. } else { since.elapsed().as_secs_f32() };
        let accents = |ix: usize| Theme::accent_of(ix, theme.dark);
        let (before, changed) = onboarding.before;
        let color = blend(accents(before), theme.accent, rise(after(changed), 0., RECOLOUR));
        let at = after(onboarding.since);
        let started = onboarding.started.elapsed().as_secs_f32();
        let glow = glow(color, if still { 0. } else { started }, rise(after(onboarding.started), 0., 1.6), &theme);

        if let Some(leaving) = onboarding.leaving {
            let at = after(leaving);
            let veil = 1. - rise(at, 0.1, REVEAL);
            let colors = (0..ACCENTS.len()).map(accents).collect();
            let sheet = div()
                .absolute()
                .inset_0()
                // The app can be used while paper still falls.
                .when(veil > 0.01, |d| d.child(div().absolute().inset_0().opacity(veil).bg(theme.canvas).child(glow)))
                .when(!still, |d| d.child(paper(at, colors)));
            return Some(sheet.into_any_element());
        }

        let scene = onboarding.scene;
        let content = match scene {
            Scene::Hello => self.render_hello(at, started, color, &theme, cx),
            Scene::Colour => self.render_colour(at, theme, cx),
            Scene::Agents => self.render_agents_found(at, still, &theme, cx),
            Scene::Keys => self.render_keys(at, still, &theme, cx),
            Scene::Project => self.render_project(at, &theme, cx),
        };
        let reached = SCENES.iter().position(|other| *other == scene).unwrap_or(0);
        let dots = SCENES.into_iter().enumerate().map(|(ix, other)| {
            let dot = div()
                .id(("scene", ix))
                .h(px(6.))
                .w(px(if ix == reached { 22. } else { 6. }))
                .rounded_full()
                .bg(if ix == reached { color } else { theme.text.opacity(0.2) });
            // Only back: ahead there may be nothing to see yet.
            dot.when(ix < reached, |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| this.go_to(other, window, cx)))
            })
        });
        let row =
            div().absolute().bottom(px(30.)).left_0().right_0().flex().justify_center().gap(px(8.)).children(dots);
        let drag = div().absolute().top_0().left_0().right_0().h(px(HEADER));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(theme.canvas)
                .text_color(theme.text)
                .child(glow)
                .child(div().absolute().inset_0().flex().items_center().justify_center().child(content))
                .child(row)
                .child(drag.on_mouse_down(MouseButton::Left, drag_window))
                .into_any_element(),
        )
    }

    fn go_on(&self, label: &'static str, at: f32, from: f32, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let shown = rise(at, from, 0.5);
        div().opacity(shown).mt(px(12. * (1. - shown))).child(
            ui::primary("go-on", label, theme)
                .h(px(42.))
                .px(px(30.))
                .rounded(px(21.))
                .text_size(px(15.))
                .shadow(halo(theme.accent, 26., 0.45))
                .on_click(cx.listener(|this, _, window, cx| this.next_scene(window, cx))),
        )
    }

    fn render_hello(&self, at: f32, started: f32, color: Hsla, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let come = pop(at, 0.15, 0.7).max(0.);
        let breath = (started * 1.6).sin();
        scene(34.)
            .child(
                div().h(px(132.)).flex().items_center().justify_center().child(
                    div()
                        .rounded(px(28.))
                        .opacity(come.min(1.))
                        .shadow(halo(color, 60. + 14. * breath, 0.55))
                        .child(img(ui::app_icon()).size(px((116. + 2. * breath) * come))),
                ),
            )
            .child(headline("Hello.", 68., at, 0.55))
            .child(detail("Every coding agent you have, in one calm place.", at, 0.9, theme))
            .child(self.go_on("Begin", at, 1.7, theme, cx))
            .into_any_element()
    }

    fn render_colour(&self, at: f32, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let chosen = cx.global::<Prefs>().accent;
        let swatches = (0..ACCENTS.len()).map(|ix| {
            let color = Theme::accent_of(ix, theme.dark);
            let come = pop(at, 0.35 + ix as f32 * 0.07, 0.5).max(0.);
            let is_chosen = ix == chosen;
            let across = if is_chosen { 58. } else { 46. } * come;
            div().size(px(74.)).flex().items_center().justify_center().child(
                div()
                    .id(("accent", ix))
                    .size(px(across))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(gpui::linear_gradient(
                        160.,
                        gpui::linear_color_stop(hsla(color.h, color.s, (color.l + 0.16).min(0.92), 1.), 0.),
                        gpui::linear_color_stop(color, 0.75),
                    ))
                    .border_2()
                    .border_color(gpui::white().opacity(if is_chosen { 0.95 } else { 0.18 }))
                    .shadow(halo(color, if is_chosen { 34. } else { 12. }, if is_chosen { 0.75 } else { 0.35 }))
                    .hover(|s| s.border_color(gpui::white().opacity(0.6)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        mac::play("Pop");
                        this.choose_accent(ix, cx);
                    })),
            )
        });
        let swatches = div().flex().gap(px(6.)).children(swatches.collect::<Vec<_>>());
        let options = [("System", Appearance::System), ("Dark", Appearance::Dark), ("Light", Appearance::Light)];
        let current = cx.global::<Prefs>().appearance;
        let light = choices("first-appearance", &options, current, theme, |value, prefs| {
            prefs.appearance = value;
            prefs.show_appearance();
        });
        scene(30.)
            .child(headline("Make it yours.", 46., at, 0.05))
            .child(detail("Pick a colour. It goes everywhere.", at, 0.3, &theme))
            .child(swatches)
            .child(div().opacity(rise(at, 1., 0.5)).child(light))
            .child(self.go_on("That's the one", at, 1.2, &theme, cx))
            .into_any_element()
    }

    fn render_agents_found(&self, at: f32, still: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let replica = &self.transcript.read(cx).replica;
        let ready = self.onboarding.as_ref().and_then(|onboarding| onboarding.ready);
        let ready = ready.filter(|_| !replica.agents.is_empty() || !replica.missing.is_empty());
        let here = replica.agents.iter().map(|agent| (agent, true));
        let all: Vec<_> = here.chain(replica.missing.iter().map(|agent| (agent, false))).collect();
        let count = replica.agents.len();
        // From when both the scene and the bridge are there.
        let found = ready.map_or(0., |ready| if still { 60. } else { at.min(ready.elapsed().as_secs_f32()) });
        let cards = all.iter().enumerate().map(|(ix, (agent, is_here))| {
            let come = pop(found, 0.4 + ix as f32 * 0.16, 0.5);
            let state = match () {
                () if !is_here => "Not on this computer",
                () if agent.problem.is_some() => "Needs a sign-in",
                () => "Ready",
            };
            let is_ready = *is_here && agent.problem.is_none();
            let face = if is_ready { gpui::white() } else { theme.muted };
            div()
                .w(px(122.))
                .h(px(138.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .opacity(come.clamp(0., if *is_here { 1. } else { 0.5 }))
                .mt(px(46. * (1. - come)))
                .rounded(px(20.))
                .bg(theme.popover.opacity(if theme.dark { 0.72 } else { 0.8 }))
                .border_1()
                .border_color(if is_ready { theme.accent.opacity(0.45) } else { theme.hairline })
                .when(is_ready, |d| d.shadow(halo(theme.accent, 22., 0.22)))
                .child(
                    div()
                        .size(px(48.))
                        .mb(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(15.))
                        .bg(if is_ready { theme.accent } else { theme.raised })
                        .child(ui::agent_icon(&agent.id, theme).size(px(25.)).text_color(face)),
                )
                .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(agent.name.clone()))
                .child(
                    div().text_size(px(11.5)).text_color(if is_ready { theme.added } else { theme.faint }).child(state),
                )
        });
        let cards: Vec<_> = cards.collect();
        let failed = match &self.progress {
            Progress::Failed(why) => Some(why.clone()),
            _ => None,
        };
        let (title, text) = match (ready.is_some(), count) {
            _ if failed.is_some() => ("That did not work.", failed.clone().unwrap_or_default()),
            (false, _) => ("Looking around…", "Finding the agents you already have.".into()),
            (true, 0) => ("Nobody here yet.", "Install any of these, and it shows up by itself.".into()),
            (true, 1) => ("Meet your agent.", "It keeps the sign-in it already has.".into()),
            (true, _) => ("Meet your crew.", "They keep the sign-ins they already have.".into()),
        };
        let button = match (ready.is_some(), failed.is_some()) {
            (_, true) => ui::primary("try-again", "Try again", theme)
                .h(px(42.))
                .px(px(30.))
                .rounded(px(21.))
                .text_size(px(15.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.install(window, cx);
                }))
                .into_any_element(),
            (true, _) => self.go_on("Lovely", found, 0.7 + cards.len() as f32 * 0.16, theme, cx).into_any_element(),
            _ => div().h(px(42.)).flex().items_center().child(ui::working("looking", theme)).into_any_element(),
        };
        let rows = cards.into_iter().fold(Vec::<Vec<gpui::Div>>::new(), |mut rows, card| {
            match rows.last_mut().filter(|row| row.len() < 5) {
                Some(row) => row.push(card),
                None => rows.push(vec![card]),
            }
            rows
        });
        let since = if ready.is_some() { found } else { at };
        scene(28.)
            .child(headline(title, 46., since, 0.05))
            .child(detail(&text, since, 0.25, theme))
            .child(
                div()
                    .min_h(px(138.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(rows.into_iter().map(|row| div().flex().justify_center().gap(px(12.)).children(row))),
            )
            .child(button)
            .into_any_element()
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.progress = Progress::Working;
        let installing = cx.background_executor().spawn(async move {
            let bundled = service::bundled().ok_or("the app is incomplete; download it again")?;
            Service::of_this_mac().install(&bundled)
        });
        cx.spawn_in(window, async move |this, cx| {
            let installed = installing.await;
            this.update_in(cx, |this, window, cx| {
                match installed {
                    Ok(()) => this.connect_anew(window, cx),
                    Err(error) => this.progress = Progress::Failed(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_keys(&self, at: f32, still: bool, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let prefs = cx.global::<Prefs>();
        let tried = self.onboarding.as_ref().map(|onboarding| onboarding.tried.clone()).unwrap_or_default();
        let is_done = tried.len() == TAUGHT.len();
        let rows = TAUGHT.iter().enumerate().map(|(ix, (id, does))| {
            let since = tried.iter().find(|(tried, _)| tried == id);
            let since = since.map(|(_, when)| if still { 60. } else { when.elapsed().as_secs_f32() });
            let come = pop(at, 0.4 + ix as f32 * 0.12, 0.5);
            // Down with the finger, and back with a jump.
            let press = since.map_or(0., |since| (1. - rise(since, 0., 0.45)) * 7.);
            let keys = keys::find(id).map(|shortcut| shortcut.display(prefs)).unwrap_or_default();
            // On a Mac each is a sign; elsewhere they have names.
            let caps = match cfg!(target_os = "macos") {
                true => keys.chars().map(String::from).collect::<Vec<_>>(),
                false => keys.split('+').map(str::to_owned).collect(),
            };
            let caps = caps.into_iter().map(|key| {
                let is_name = key.chars().count() > 1;
                let lit = since.is_some();
                div()
                    .min_w(px(62.))
                    .h(px(62.))
                    .mt(px(press))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(15.))
                    .when(is_name, |d| d.px(px(14.)))
                    .text_size(px(if is_name { 18. } else { 25. }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if lit { gpui::white() } else { theme.text })
                    .bg(if lit { theme.accent } else { theme.popover })
                    .border_1()
                    .border_b_4()
                    .border_color(if lit { theme.accent.opacity(0.6) } else { theme.hairline })
                    .when(lit, |d| d.shadow(halo(theme.accent, 30., 0.6)))
                    .child(key)
            });
            div()
                .w(px(210.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.))
                .opacity(come.clamp(0., 1.))
                .mt(px(40. * (1. - come)))
                .child(div().h(px(72.)).flex().gap(px(8.)).children(caps.collect::<Vec<_>>()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .text_color(if since.is_some() { theme.text } else { theme.muted })
                        .when(since.is_some(), |d| {
                            d.child(ui::icon("check", theme).size(px(14.)).text_color(theme.added))
                        })
                        .child(*does),
                )
        });
        let rows = div().flex().children(rows.collect::<Vec<_>>());
        let (title, text) = match is_done {
            true => ("You're a natural.", "The rest is in Settings, and all of it can be changed."),
            false => ("Three to remember.", "Go on, press them."),
        };
        let since = tried.last().filter(|_| is_done);
        let since = since.map_or(at, |(_, when)| if still { 60. } else { when.elapsed().as_secs_f32() });
        scene(32.)
            .child(headline(title, 46., since, 0.05))
            .child(detail(text, since, 0.25, theme))
            .child(rows)
            .child(self.go_on(if is_done { "Onwards" } else { "Continue" }, at, 1.1, theme, cx))
            .into_any_element()
    }

    fn render_project(&self, at: f32, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let later = rise(at, 1.1, 0.5);
        scene(30.)
            .child(headline("What are you building?", 50., at, 0.05))
            .child(detail("Choose a project, and say what you want in plain words.", at, 0.3, theme))
            .child(self.go_on("Choose a project", at, 0.8, theme, cx))
            .child(
                div()
                    .id("look-around")
                    .opacity(later)
                    .text_size(px(13.5))
                    .text_color(theme.muted)
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.text))
                    .child("Just look around")
                    .on_click(cx.listener(|this, _, window, cx| this.leave_onboarding(None, window, cx))),
            )
            .into_any_element()
    }
}

fn scene(gap: f32) -> gpui::Div {
    div().max_w(px(700.)).flex().flex_col().items_center().gap(px(gap))
}

fn headline(text: &str, across: f32, at: f32, from: f32) -> gpui::Div {
    words(text, across, at, from).text_size(px(across)).line_height(px(across * 1.15)).font_weight(FontWeight::BOLD)
}

fn detail(text: &str, at: f32, from: f32, theme: &Theme) -> gpui::Div {
    words(text, 17., at, from).text_size(px(17.)).line_height(px(25.)).text_color(theme.muted)
}

fn halo(color: Hsla, blur: f32, alpha: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: color.opacity(alpha),
        offset: point(px(0.), px(4.)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_end_up_where_they_belong() {
        assert_eq!((rise(0., 0.2, 0.5), rise(9., 0.2, 0.5)), (0., 1.));
        assert!((pop(9., 0.2, 0.5) - 1.).abs() < 1e-5 && pop(0., 0.2, 0.5).abs() < 1e-5);
        assert!(pop(0.5, 0.2, 0.5) > 1., "it goes a little too far");
    }

    #[test]
    fn colours_take_the_short_way() {
        let half = blend(hsla(0.95, 1., 0.5, 1.), hsla(0.05, 1., 0.5, 1.), 0.5);
        assert!(half.h < 0.01 || half.h > 0.99, "{}", half.h);
        assert_eq!(blend(hsla(0.2, 0.4, 0.5, 1.), hsla(0.6, 0.8, 0.7, 1.), 1.).s, 0.8);
    }

    #[test]
    fn what_is_taught_exists() {
        assert!(TAUGHT.iter().all(|(id, _)| keys::find(id).is_some()));
    }
}
