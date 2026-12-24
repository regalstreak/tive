//! How things move. One spring for everything that changes place, measured from
//! a recording of Rex: critically damped, there in about a fifth of a second,
//! never past its target. What appears fades in a few points off its place.

use std::time::{Duration, Instant};

use gpui::{Animation, App, SpringAnimation, SpringConfig, SpringState, Window};

/// Radians per second.
const PACE: f32 = 31.;
const SPRING: SpringConfig = SpringConfig::new(PACE * PACE, 2. * PACE, 1.);
/// How long something new takes to appear, and something gone to fade.
pub const FADE: Duration = Duration::from_millis(150);
/// How far from its place something new starts.
pub const SHIFT: f32 = 8.;

/// For `with_spring` on elements that move in points.
pub fn spring() -> SpringAnimation {
    SpringAnimation::new(SPRING).with_epsilon(0.2)
}

/// For `with_animation` on elements that appear or fade.
pub fn fade() -> Animation {
    Animation::new(FADE).with_easing(|t| 1. - (1. - t.clamp(0., 1.)).powi(3))
}

/// A number that glides to wherever it is told, for layout that no single
/// element owns, such as the width of the sidebar.
#[derive(Default)]
pub struct Glide {
    state: SpringState,
    /// The last frame while moving.
    last: Option<Instant>,
    placed: bool,
}

impl Glide {
    /// One that starts from somewhere, for what is new.
    pub fn from(position: f32) -> Self {
        Self { state: SpringState { position, velocity: 0. }, last: None, placed: true }
    }

    /// There at once, as what a hand drags.
    pub fn snap(&mut self, position: f32) {
        *self = Self::from(position);
    }

    /// The value for this frame. Asks for another frame until it arrives.
    pub fn to(&mut self, target: f32, window: &Window, cx: &App) -> f32 {
        let arrived = (self.state.position - target).abs() < 0.001 && self.state.velocity.abs() < 0.01;
        if !std::mem::replace(&mut self.placed, true) || arrived || cx.reduce_motion() {
            self.state = SpringState { position: target, velocity: 0. };
            self.last = None;
            return target;
        }
        let now = Instant::now();
        let elapsed = self.last.replace(now).map_or(1. / 120., |last| (now - last).as_secs_f32());
        self.state = SPRING.step(self.state, target, elapsed);
        window.request_animation_frame();
        self.state.position
    }
}

pub fn between(from: f32, to: f32, phase: f32) -> f32 {
    from + (to - from) * phase
}
