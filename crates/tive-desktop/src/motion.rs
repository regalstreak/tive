//! How things move. One spring for everything that changes place, measured from
//! a recording of Rex: critically damped, there in about a fifth of a second,
//! never past its target. What appears fades in a few points off its place.

use std::time::{Duration, Instant};

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    Animation, AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Size, SpringAnimation, SpringConfig, SpringState, Style, Window, px, size,
};

/// Radians per second.
const PACE: f32 = 31.;
/// So much faster for people who want it quick.
const QUICK: f32 = 1.9;

static IS_QUICK: AtomicBool = AtomicBool::new(false);

pub fn set_quick(quick: bool) {
    IS_QUICK.store(quick, Ordering::Relaxed);
}

/// Time runs faster then, which is the same for every spring.
fn pace() -> f32 {
    if IS_QUICK.load(Ordering::Relaxed) { QUICK } else { 1. }
}

const SPRING: SpringConfig = SpringConfig::new(PACE * PACE, 2. * PACE, 1.);
/// For what crosses half the window, which is a blur any faster.
const CALM: f32 = 21.;
const CALM_SPRING: SpringConfig = SpringConfig::new(CALM * CALM, 2. * CALM, 1.);
/// How long something new takes to appear, and something gone to fade.
pub const FADE: Duration = Duration::from_millis(150);
/// How far from its place something new starts.
pub const SHIFT: f32 = 8.;

/// For `with_spring` on elements that move in points.
pub fn spring() -> SpringAnimation {
    let pace = PACE * pace();
    SpringAnimation::new(SpringConfig::new(pace * pace, 2. * pace, 1.)).with_epsilon(0.2)
}

/// For `with_animation` on elements that appear or fade.
pub fn fade() -> Animation {
    Animation::new(FADE.div_f32(pace())).with_easing(|t| 1. - (1. - t.clamp(0., 1.)).powi(3))
}

/// A number that glides to wherever it is told, for layout that no single
/// element owns, such as the width of the sidebar.
#[derive(Default)]
pub struct Glide {
    state: SpringState,
    /// The last frame while moving.
    last: Option<Instant>,
    placed: bool,
    /// So close to its target that nobody sees the rest.
    near: f32,
    is_calm: bool,
}

impl Glide {
    /// One that starts from somewhere, for what is new.
    pub fn from(position: f32) -> Self {
        Self { state: SpringState { position, velocity: 0. }, last: None, placed: true, near: 0., is_calm: false }
    }

    /// One that takes its time, from 0 to 1.
    pub fn calm(position: f32) -> Self {
        Self { near: 0.0005, is_calm: true, ..Self::from(position) }
    }

    /// One of points on the screen, of which there is no telling a quarter.
    pub fn of_points(position: f32) -> Self {
        Self { near: 0.25, ..Self::from(position) }
    }

    /// There at once, as what a hand drags.
    pub fn snap(&mut self, position: f32) {
        *self = Self { near: self.near, is_calm: self.is_calm, ..Self::from(position) };
    }

    /// Where it was in the last frame.
    pub fn now(&self) -> f32 {
        self.state.position
    }

    pub fn is_there(&self) -> bool {
        self.last.is_none()
    }

    /// The value for this frame. Asks for another frame until it arrives.
    pub fn to(&mut self, target: f32, window: &Window, cx: &App) -> f32 {
        let arrived = has_arrived(self.state, target, self.near);
        if !std::mem::replace(&mut self.placed, true) || arrived || cx.reduce_motion() {
            self.state = SpringState { position: target, velocity: 0. };
            self.last = None;
            return target;
        }
        let now = Instant::now();
        let elapsed = self.last.replace(now).map_or(1. / 120., |last| (now - last).as_secs_f32());
        let spring = if self.is_calm { CALM_SPRING } else { SPRING };
        self.state = spring.step(self.state, target, elapsed * pace());
        window.request_animation_frame();
        self.state.position
    }
}

/// What is shown in one place, one after another: the next one comes in from the
/// side it is at, and fades in.
#[derive(Default)]
pub struct Turn {
    shown: Option<(String, usize)>,
    way: f32,
    phase: Glide,
}

/// So far away it starts.
const AWAY: f32 = 26.;

impl Turn {
    /// How much of it is there, from 0 to 1, and how far from its place it is. `rank` is where it
    /// is among the others.
    pub fn to(&mut self, shown: &str, rank: usize, window: &Window, cx: &App) -> (f32, f32) {
        if self.shown.as_ref().is_none_or(|(last, _)| last != shown) {
            if let Some((_, last)) = self.shown.replace((shown.to_owned(), rank)) {
                self.way = (rank as f32 - last as f32).clamp(-1., 1.);
                self.phase = Glide { near: 0.004, ..Glide::from(0.) };
            }
        }
        let phase = self.phase.to(1., window, cx).clamp(0., 1.);
        (phase, self.way * AWAY * (1. - phase))
    }

    /// It is the same under another name, as a terminal that has started.
    pub fn renamed(&mut self, shown: &str) {
        if let Some((last, _)) = &mut self.shown {
            shown.clone_into(last);
        }
    }

    pub fn shown(&self) -> Option<&str> {
        self.shown.as_ref().map(|(shown, _)| shown.as_str())
    }
}

/// A menu or a card that opens: it fades in and comes down a little.
pub fn opens<E: gpui::IntoElement + gpui::Styled + 'static>(id: impl Into<ElementId>, menu: E) -> AnyElement {
    use gpui::{AnimationExt as _, IntoElement as _};
    menu.with_animation(id, fade(), |d, t| d.opacity(t).mt(px(-6. * (1. - t)))).into_any_element()
}

/// What was just closed, which is drawn a moment longer while it fades.
pub struct Gone<T> {
    last: Option<T>,
    since: Option<Instant>,
}

impl<T> Default for Gone<T> {
    fn default() -> Self {
        Self { last: None, since: None }
    }
}

impl<T: Clone> Gone<T> {
    /// Told what is open in each frame. Once that is nothing: what it was, and how much of it still shows.
    pub fn after(&mut self, open: Option<&T>, window: &Window, cx: &App) -> Option<(T, f32)> {
        if open.is_some() {
            *self = Self { last: open.cloned(), since: None };
            return None;
        }
        let last = self.last.as_ref()?;
        let since = *self.since.get_or_insert_with(Instant::now);
        let left = 1. - since.elapsed().as_secs_f32() / (FADE.as_secs_f32() * 0.8 / pace());
        if left <= 0. || cx.reduce_motion() {
            *self = Self::default();
            return None;
        }
        window.request_animation_frame();
        Some((last.clone(), left))
    }
}

/// Far from zero, as at the end of a long answer, numbers are too coarse to get
/// any closer than this.
fn has_arrived(state: SpringState, target: f32, near: f32) -> bool {
    let near = (target.abs() * 1e-5).max(0.001).max(near);
    (state.position - target).abs() < near && state.velocity.abs() < near * 10.
}

pub fn between(from: f32, to: f32, phase: f32) -> f32 {
    from + (to - from) * phase
}

/// Something that grows without a jump: its height glides after what is in it,
/// from the top, and what is not reached yet is cut off.
pub struct Grows {
    content: AnyElement,
    height: Rc<RefCell<Glide>>,
    width: Pixels,
    /// This much of its height, from 0 to 1, instead of gliding.
    share: Option<(f32, f32)>,
}

/// `width` is what it will get, as its height has to be known before layout.
pub fn grows(height: Rc<RefCell<Glide>>, width: Pixels, content: AnyElement) -> Grows {
    Grows { content, height, width, share: None }
}

/// Something that opens or closes: only that share of what of it fits in the
/// room, from the top.
pub fn unfolds(share: f32, room: Size<Pixels>, content: AnyElement) -> Grows {
    Grows { content, height: Rc::default(), width: room.width, share: Some((share, f32::from(room.height))) }
}

impl Element for Grows {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let room = size(AvailableSpace::Definite(self.width), AvailableSpace::MinContent);
        let full = f32::from(self.content.layout_as_root(room, window, cx).height);
        let mut height = self.height.borrow_mut();
        // Only growing takes time.
        if full < height.state.position {
            height.snap(full);
        }
        let mut style = Style::default();
        let height = match self.share {
            Some((share, most)) => full.min(most) * share.clamp(0., 1.),
            None => height.to(full, window, cx),
        };
        style.size = size(self.width.into(), px(height).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.prepaint_at(bounds.origin, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| self.content.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_comes_to_rest() {
        for target in [1., 300., 9_000., 17_003.3, 40_001.7, 250_000.9] {
            for start in [0., 20.4, 60.7] {
                let mut state = SpringState { position: target - start, velocity: 0. };
                let steps = (0..240).take_while(|_| {
                    let moving = !has_arrived(state, target, 0.);
                    state = SPRING.step(state, target, 1. / 120.);
                    moving
                });
                let steps = steps.count();
                assert!(steps < 120, "{target} from {start} below still moves after {steps} steps");
            }
        }
    }
}
