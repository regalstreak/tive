use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::{Hsla, WindowAppearance, hsla, rgb, rgba};
use tive_core::highlight::Token;

/// What everything but code is written in.
pub const SANS: &str = if cfg!(target_os = "macos") {
    ".SystemUIFont"
} else if cfg!(windows) {
    "Segoe UI"
} else {
    "Inter Variable"
};
#[cfg(target_os = "macos")]
pub const MONO: &str = "Menlo";
#[cfg(windows)]
pub const MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", windows)))]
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

/// What the user chose instead of following the system: 1 for light, 2 for dark.
/// On a Mac the whole app is told, so that windows say the same.
#[cfg(not(target_os = "macos"))]
static CHOSEN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(not(target_os = "macos"))]
pub fn choose(dark: Option<bool>) {
    CHOSEN.store(dark.map_or(0, |dark| 1 + u8::from(dark)), Ordering::Relaxed);
}

#[cfg(not(target_os = "macos"))]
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
    #[cfg(not(target_os = "macos"))]
    pub fn new(appearance: WindowAppearance) -> Self {
        let theme = Self::of(chosen(appearance));
        // There is no glass behind it to let through.
        Self { frame: Hsla { a: 1., ..theme.frame }, ..theme }
    }

    #[cfg(target_os = "macos")]
    pub fn new(appearance: WindowAppearance) -> Self {
        Self::of(appearance)
    }

    fn of(appearance: WindowAppearance) -> Self {
        if matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark) {
            Self {
                dark: true,
                canvas: rgb(0x000000).into(),
                frame: rgba(0x0a0a0be6).into(),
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
                working: rgb(0xf0713f).into(),
                selection: Self::accent_of(ACCENT.load(Ordering::Relaxed), true).opacity(0.35),
                added: rgb(0x5fd38d).into(),
                removed: rgb(0xff7b7b).into(),
            }
        } else {
            Self {
                dark: false,
                canvas: rgb(0xffffff).into(),
                frame: rgba(0xf4f4f6e6).into(),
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
                working: rgb(0xe5602c).into(),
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
