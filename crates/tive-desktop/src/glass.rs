//! What the app is made of: near-black glass under light from above. The message box,
//! what floats and the button to press catch most of it. What is chosen stands out only
//! a little, with a dim rim. What is typed into is carved in: dark inside, and the light
//! falls on its lower lip.

use gpui::{
    App, Background, BorderStyle, Bounds, BoxShadow, ContentMask, Corners, Edges, Entity, Focusable as _, Hsla,
    ParentElement, Pixels, Styled, UniformListScrollHandle, Window, canvas, hsla, linear_color_stop, linear_gradient,
    point, px, quad,
};

use crate::input::TextInput;
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq)]
pub enum Glass {
    /// Floats above everything: menus, toasts, panels.
    Menu,
    /// Lies on the page: strips, cards, chips.
    Card,
    /// Can be typed into: carved in, and lit while it is.
    Well { typing: bool },
    /// The one that is chosen, among others.
    Chosen,
    /// Chosen in a list or among tabs, the brightest of what is dim.
    Row,
    /// Can be pressed, beside what matters more.
    Quiet,
    /// Can be pressed.
    Button,
}

struct Look {
    fill: Background,
    /// How bright the rim is at the top, and further down.
    rim: (Hsla, Hsla),
}

fn falling(top: impl Into<Hsla>, bottom: impl Into<Hsla>) -> Background {
    linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(bottom, 1.))
}

impl Glass {
    fn look(self, theme: &Theme) -> Look {
        let white = |alpha| hsla(0., 0., 1., alpha);
        let gray = |gray| theme.gray(gray);
        let black = |alpha| hsla(0., 0., 0., alpha);
        if theme.dark {
            let (fill, top, side) = match self {
                Glass::Menu => (falling(gray(0x161618), gray(0x0b0b0d)), 0.22, 0.07),
                Glass::Card => (falling(gray(0x111113), gray(0x09090b)), 0.16, 0.055),
                Glass::Well { typing: false } => (falling(gray(0x060607), gray(0x0f0f11)), 0.03, 0.1),
                Glass::Well { typing: true } => (falling(gray(0x08080a), gray(0x131316)), 0.09, 0.3),
                Glass::Chosen => (falling(gray(0x1f1f22), gray(0x0e0e10)), 0.27, 0.06),
                Glass::Row => (falling(white(0.114), white(0.055)), 0.17, 0.05),
                Glass::Quiet => (falling(white(0.06), white(0.03)), 0.1, 0.035),
                Glass::Button => (falling(gray(0x1c1c1f), gray(0x101012)), 0.2, 0.06),
            };
            Look { fill, rim: (white(top), white(side)) }
        } else {
            let (fill, top, side) = match self {
                Glass::Menu => (falling(gray(0xffffff), gray(0xfbfbfc)), 0.07, 0.11),
                Glass::Card => (falling(gray(0xffffff), gray(0xfafafb)), 0.06, 0.1),
                Glass::Well { typing: false } => (falling(black(0.063), black(0.027)), 0.11, 0.04),
                Glass::Well { typing: true } => (falling(black(0.047), black(0.016)), 0.28, 0.18),
                Glass::Chosen => (falling(gray(0xffffff), gray(0xf7f7f9)), 0.05, 0.11),
                Glass::Row => (falling(black(0.04), black(0.07)), 0.04, 0.12),
                Glass::Quiet => (falling(black(0.02), black(0.043)), 0.04, 0.09),
                Glass::Button => (falling(gray(0xffffff), gray(0xf6f6f8)), 0.08, 0.15),
            };
            Look { fill, rim: (black(top), black(side)) }
        }
    }

    fn shadow(self, theme: &Theme) -> Vec<BoxShadow> {
        let one = |y: f32, blur: f32, alpha: f32| BoxShadow {
            color: hsla(0., 0., 0., alpha),
            offset: point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        };
        match (self, theme.dark) {
            (Glass::Menu, true) => vec![one(18., 48., 0.6), one(2., 8., 0.4)],
            (Glass::Menu, false) => vec![one(14., 40., 0.16), one(1., 4., 0.08)],
            (Glass::Chosen | Glass::Button, false) => vec![one(1., 3., 0.07)],
            _ => Vec::new(),
        }
    }
}

/// What goes on below the edge of a list in a menu is hinted at, not cut off.
pub fn more_below(list: &UniformListScrollHandle, theme: &Theme) -> gpui::Div {
    let scroll = list.0.borrow().base_handle.clone();
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    // Nothing is known of a list that was not drawn yet.
    if f32::from(scroll.bounds().size.height) > 0. && left < 2. {
        return gpui::div();
    }
    let end = theme.gray(if theme.dark { 0x0c0c0e } else { 0xfbfbfc });
    let fade = linear_gradient(180., linear_color_stop(end.opacity(0.), 0.), linear_color_stop(end, 1.));
    gpui::div().absolute().left_0().right_0().bottom_0().h(crate::ui::row(34.)).rounded_b(px(12.)).bg(fade)
}

/// Paints a rim whose light falls off from `top` to `side` on its way down.
fn paint_rim(bounds: Bounds<Pixels>, radius: Pixels, (top, side): (Hsla, Hsla), window: &mut Window) {
    // Most of a long page is out of sight.
    if !window.content_mask().bounds.intersects(&bounds) {
        return;
    }
    let height = f32::from(bounds.size.height);
    // A border has one color, so it is painted in slices, each a little darker.
    // They meet between two pixels of the screen: in the middle of one, both
    // would paint a part of it, which shows as a seam.
    let scale = window.scale_factor();
    let whole = |y: Pixels| px((f32::from(y) * scale).round() / scale);
    let lit = (height * 0.7).min(56.);
    let slices = (lit / 3.).clamp(4., 14.).round();
    let mut from = bounds.top();
    for slice in 0..=slices as usize {
        let until = if slice as f32 == slices {
            bounds.bottom()
        } else {
            whole(bounds.top() + px(lit * (slice + 1) as f32 / slices))
        };
        // Light fades quickly at first.
        let left = (1. - slice as f32 / slices).powi(2);
        let color = side.opacity(1.).alpha(side.a + (top.a - side.a) * left);
        let part = Bounds::from_corners(point(bounds.left(), from), point(bounds.right(), until));
        window.with_content_mask(Some(ContentMask { bounds: part }), |window| {
            let clear = gpui::transparent_black();
            let corners = Corners::all(radius);
            window.paint_quad(quad(bounds, corners, clear, Edges::all(px(1.)), color, BorderStyle::Solid));
        });
        from = until;
    }
}

pub trait Material: Styled + ParentElement + Sized {
    /// Makes this a piece of glass with corners of that radius.
    fn glass(self, glass: Glass, radius: f32, theme: &Theme) -> Self {
        let Look { fill, rim } = glass.look(theme);
        let shadow = glass.shadow(theme);
        self.lit(fill, move |_, _| rim, radius).when_shadow(shadow)
    }

    /// Where something is typed: it lights up while the keyboard is there.
    fn well(self, input: &Entity<TextInput>, radius: f32, theme: &Theme) -> Self {
        let [still, typing] = [false, true].map(|typing| Glass::Well { typing }.look(theme));
        let (input, rims) = (input.clone(), (still.rim, typing.rim));
        let rim = move |window: &Window, cx: &App| {
            let is_typing = input.read(cx).focus_handle(cx).is_focused(window);
            if is_typing { rims.1 } else { rims.0 }
        };
        self.lit(still.fill, rim, radius)
    }

    /// The same in a color of its own.
    fn glass_of(self, color: Hsla, radius: f32) -> Self {
        let lighter = Hsla { l: (color.l + 0.06).min(0.95), ..color };
        let white = |alpha| hsla(0., 0., 1., alpha);
        self.lit(falling(lighter, color), move |_, _| (white(0.42), white(0.06)), radius)
    }

    fn lit(self, fill: Background, rim: impl Fn(&Window, &App) -> (Hsla, Hsla) + 'static, radius: f32) -> Self {
        let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
            let rim = rim(window, cx);
            paint_rim(bounds, px(radius), rim, window);
        };
        let edge = canvas(|_, _, _| (), paint);
        // The border takes its place, and the light is painted over it.
        self.rounded(px(radius))
            .bg(fill)
            .border_1()
            .border_color(gpui::transparent_black())
            .child(edge.absolute().top(px(-1.)).left(px(-1.)).right(px(-1.)).bottom(px(-1.)))
    }

    fn when_shadow(self, shadow: Vec<BoxShadow>) -> Self {
        if shadow.is_empty() { self } else { self.shadow(shadow) }
    }
}

impl<T: Styled + ParentElement + Sized> Material for T {}
