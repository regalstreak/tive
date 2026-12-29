use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use gpui::{Hsla, WindowAppearance, hsla, rgb, rgba};
use tive_core::highlight::Token;
use tive_core::look::{Look, mixed, readable};

/// What everything but code is written in.
pub const SANS: &str = if cfg!(mac) {
    ".SystemUIFont"
} else if cfg!(windows) {
    "Segoe UI"
} else {
    "Inter Variable"
};
#[cfg(mac)]
pub const MONO: &str = "Menlo";
#[cfg(windows)]
pub const MONO: &str = "Consolas";
#[cfg(not(any(mac, windows)))]
pub const MONO: &str = "DejaVu Sans Mono";
/// Reading measure of the transcript and the composer.
pub const COLUMN: f32 = 720.;

/// What the user can choose from: a name, and the colour in the dark and in the light.
pub const ACCENTS: [(&str, u32, u32); 7] = [
    ("Blue", 0x3b93ff, 0x0a6cff),
    ("Violet", 0x9b7bff, 0x7450f0),
    ("Pink", 0xff5fa8, 0xe0357f),
    ("Red", 0xff6259, 0xdf3b32),
    ("Orange", 0xff9433, 0xd96a00),
    ("Green", 0x35c879, 0x12924f),
    ("Teal", 0x27c3cf, 0x0b8a96),
];

/// The chosen one, as a theme is made in places that know no settings.
static ACCENT: AtomicUsize = AtomicUsize::new(0);

pub fn set_accent(accent: usize) {
    ACCENT.store(accent.min(ACCENTS.len() - 1), Ordering::Relaxed);
}

/// How much of the frame shows what is behind the window, in thousandths.
static SEE_THROUGH: AtomicU32 = AtomicU32::new(70);
static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);
/// Of the terminals, for all of the app: in the dark and in the light.
static LOOKS: RwLock<(Option<Look>, Option<Look>)> = RwLock::new((None, None));

pub fn set_glass(see_through: f32, high_contrast: bool) {
    SEE_THROUGH.store((see_through.clamp(0., 1.) * 1000.) as u32, Ordering::Relaxed);
    HIGH_CONTRAST.store(high_contrast, Ordering::Relaxed);
}

pub fn set_looks(dark: Option<Look>, light: Option<Look>) {
    if let Ok(mut looks) = LOOKS.write() {
        *looks = (dark, light);
    }
}

/// What the user chose instead of following the system: 1 for light, 2 for dark.
/// On a Mac the whole app is told, so that windows say the same.
#[cfg(not(mac))]
static CHOSEN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the system puts something behind the window that may shine through.
#[cfg(not(mac))]
static GLASS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(mac))]
pub fn set_backdrop(is_there: bool) {
    GLASS.store(is_there, Ordering::Relaxed);
}

#[cfg(not(mac))]
pub fn choose(dark: Option<bool>) {
    CHOSEN.store(dark.map_or(0, |dark| 1 + u8::from(dark)), Ordering::Relaxed);
}

#[cfg(not(mac))]
fn chosen(appearance: WindowAppearance) -> WindowAppearance {
    match CHOSEN.load(Ordering::Relaxed) {
        1 => WindowAppearance::Light,
        2 => WindowAppearance::Dark,
        _ => appearance,
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// It has colors of a look, which glass is mixed with.
    pub is_own: bool,
    pub canvas: Hsla,
    /// The frame around the page and behind the sidebar, over the window's glass.
    pub frame: Hsla,
    /// Menus and palettes floating over content.
    pub popover: Hsla,
    pub text: Hsla,
    /// Text that recedes a little, such as chats other than the open one.
    pub soft: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub hairline: Hsla,
    pub raised: Hsla,
    pub code: Hsla,
    pub hover: Hsla,
    pub active: Hsla,
    /// A control held down, a step past `active`.
    pub pressed: Hsla,
    pub accent: Hsla,
    /// An agent at work.
    pub working: Hsla,
    pub selection: Hsla,
    pub added: Hsla,
    pub removed: Hsla,
}

impl Theme {
    #[cfg(not(mac))]
    pub fn new(appearance: WindowAppearance) -> Self {
        let theme = Self::of(chosen(appearance));
        // What the system puts behind the window is light or dark as the system is.
        let is_glass = GLASS.load(Ordering::Relaxed) && Self::of(appearance).dark == theme.dark;
        if is_glass { theme } else { Self { frame: Hsla { a: 1., ..theme.frame }, ..theme } }
    }

    #[cfg(mac)]
    pub fn new(appearance: WindowAppearance) -> Self {
        Self::of(appearance)
    }

    fn of(appearance: WindowAppearance) -> Self {
        let usual = Self::usual(appearance);
        let looks = LOOKS.read().ok();
        let look = looks.as_ref().and_then(|looks| if usual.dark { looks.0.as_ref() } else { looks.1.as_ref() });
        let theme = look.map_or(usual, |look| usual.with(look));
        let theme = if HIGH_CONTRAST.load(Ordering::Relaxed) { theme.clearer() } else { theme };
        let through = SEE_THROUGH.load(Ordering::Relaxed) as f32 / 1000.;
        Self { frame: Hsla { a: 1. - through, ..theme.frame }, ..theme }
    }

    /// In the colors of a look: everything between its text and what is behind that.
    fn with(self, look: &Look) -> Self {
        let (back, front) = (look.background, look.foreground);
        let mix = |share: f32| -> Hsla { rgb(mixed(back, front, share)).into() };
        let of = |ix: usize| -> Hsla { rgb(readable(look.ansi[ix], back)).into() };
        Self {
            is_own: true,
            canvas: rgb(back).into(),
            frame: mix(0.05),
            popover: mix(0.06),
            text: rgb(readable(front, back)).into(),
            soft: rgb(readable(mixed(back, front, 0.78), back)).into(),
            muted: rgb(readable(mixed(back, front, 0.62), back)).into(),
            faint: rgb(readable(mixed(back, front, 0.52), back)).into(),
            raised: mix(0.09),
            code: mix(0.04),
            working: of(3),
            added: of(2),
            removed: of(1),
            ..self
        }
    }

    /// For eyes that need more: what recedes does so less, and lines are lines.
    fn clearer(self) -> Self {
        let near = |color: Hsla, share: f32| Hsla { l: color.l + (self.text.l - color.l) * share, ..color };
        let strong = |color: Hsla| Hsla { a: (color.a * 2.4).min(1.), ..color };
        Self {
            text: if self.dark { rgb(0xffffff) } else { rgb(0x000000) }.into(),
            soft: near(self.soft, 0.6),
            muted: near(self.muted, 0.55),
            faint: near(self.faint, 0.5),
            hairline: strong(self.hairline),
            hover: strong(self.hover),
            active: strong(self.active),
            ..self
        }
    }

    /// A gray of ours, or what it is on the colors of a look.
    pub fn gray(&self, gray: u32) -> Hsla {
        if !self.is_own {
            return rgb(gray).into();
        }
        let light = (gray & 255) as f32 / 255.;
        let over = if self.dark { hsla(0., 0., 1., light * 0.8) } else { hsla(0., 0., 0., 1. - light) };
        self.canvas.blend(over)
    }

    fn usual(appearance: WindowAppearance) -> Self {
        if matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark) {
            Self {
                dark: true,
                is_own: false,
                canvas: rgb(0x000000).into(),
                frame: rgba(0x111112ed).into(),
                popover: rgb(0x141416).into(),
                text: rgb(0xededf0).into(),
                soft: rgb(0xb8b8be).into(),
                muted: rgb(0x8e8e96).into(),
                faint: rgb(0x808089).into(),
                hairline: rgba(0xffffff1c).into(),
                raised: rgb(0x1a1a1c).into(),
                code: rgb(0x0c0c0e).into(),
                hover: rgba(0xffffff0d).into(),
                active: rgba(0xffffff1a).into(),
                pressed: rgba(0xffffff29).into(),
                accent: Self::accent_of(ACCENT.load(Ordering::Relaxed), true),
                working: rgb(0xe0a368).into(),
                selection: Self::accent_of(ACCENT.load(Ordering::Relaxed), true).opacity(0.35),
                added: rgb(0x5fd38d).into(),
                removed: rgb(0xff7b7b).into(),
            }
        } else {
            Self {
                dark: false,
                is_own: false,
                canvas: rgb(0xffffff).into(),
                frame: rgba(0xf4f4f6ed).into(),
                popover: rgb(0xffffff).into(),
                text: rgb(0x1d1d1f).into(),
                soft: rgb(0x48484d).into(),
                muted: rgb(0x6e6e73).into(),
                faint: rgb(0x82828a).into(),
                hairline: rgba(0x00000014).into(),
                raised: rgb(0xf2f2f4).into(),
                code: rgb(0xf6f6f8).into(),
                hover: rgba(0x0000000a).into(),
                active: rgba(0x00000014).into(),
                pressed: rgba(0x0000001f).into(),
                accent: Self::accent_of(ACCENT.load(Ordering::Relaxed), false),
                working: rgb(0xb86e2c).into(),
                selection: Self::accent_of(ACCENT.load(Ordering::Relaxed), false).opacity(0.25),
                added: rgb(0x1a8f4c).into(),
                removed: rgb(0xd1383d).into(),
            }
        }
    }

    pub fn accent_of(accent: usize, dark: bool) -> Hsla {
        let (_, in_dark, in_light) = ACCENTS[accent.min(ACCENTS.len() - 1)];
        rgb(if dark { in_dark } else { in_light }).into()
    }

    /// A color of `tive_core::kind`.
    pub fn tint(&self, name: &str) -> Hsla {
        let tint = tive_core::kind::TINTS.iter().find(|(each, ..)| *each == name);
        tint.map_or(self.muted, |(_, dark, light)| rgb(if self.dark { *dark } else { *light }).into())
    }

    pub fn token(&self, token: Token) -> Hsla {
        let lightness = if self.dark { 0.74 } else { 0.40 };
        match token {
            Token::Keyword => hsla(0.88, 0.62, lightness, 1.),
            Token::Type => hsla(0.50, 0.48, lightness - 0.04, 1.),
            Token::Function => hsla(0.60, 0.72, lightness, 1.),
            Token::String => hsla(0.05, 0.68, lightness, 1.),
            Token::Number => hsla(0.12, 0.62, lightness - 0.04, 1.),
            Token::Comment => self.faint,
        }
    }
}
