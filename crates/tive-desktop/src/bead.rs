//! The button that sends: a drop of black glass, whose rim catches light from
//! above and lets a little of it out at the other side. Drawn once as a picture,
//! as neither GPUI nor a layer of AppKit has a rim that changes on its way around.

use std::io::Cursor;
use std::sync::OnceLock;

use image::{ImageFormat, Rgba, RgbaImage};

/// Enough for a button of 32 points on the sharpest screens.
const SIDE: u32 = 128;

fn between(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t.clamp(0., 1.)
}

fn draw() -> RgbaImage {
    let middle = SIDE as f32 / 2.;
    let point = middle / 16.;
    RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
        let out = dx.hypot(dy);
        let inside = (middle - out).clamp(0., 1.);
        let down = (dy / middle + 1.) / 2.;
        // Towards the light, from -1 to 1.
        let lit = (dx * -0.5 + dy * -0.866) / out.max(1.);
        let depth = middle - out;
        let line = (1. - (depth - 0.5 * point).abs() / (0.62 * point)).clamp(0., 1.);
        let rim = if lit > 0. { 0.1 + 0.62 * lit.powi(2) } else { 0.1 + 0.26 * lit.powi(4) };
        let glow = (1. - depth / (5. * point)).clamp(0., 1.).powi(2) * lit.max(0.) * 0.16;
        let light = (between(0.165, 0.02, down * 1.25) + glow + line * rim).min(1.);
        let level = |tint: f32| ((light + tint).min(1.) * 255.) as u8;
        Rgba([level(0.), level(0.), level(0.008), (inside * 255.) as u8])
    })
}

pub fn png() -> &'static [u8] {
    static PICTURE: OnceLock<Vec<u8>> = OnceLock::new();
    PICTURE.get_or_init(|| {
        let mut png = Cursor::new(Vec::new());
        draw().write_to(&mut png, ImageFormat::Png).expect("memory can be written to");
        png.into_inner()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_dark_and_round_with_light_on_top() {
        let bead = draw();
        let (middle, last) = (SIDE / 2, SIDE - 1);
        assert_eq!(bead.get_pixel(0, 0)[3], 0);
        assert!(bead.get_pixel(middle, middle)[0] < 40);
        let brightest = |rows: std::ops::Range<u32>| rows.map(|y| bead.get_pixel(middle, y)[0]).max().unwrap();
        assert!(brightest(0..8) > brightest(last - 8..last) && brightest(last - 8..last) > 40);
    }
}
