//! A picture of the chat over all of the window, as large as it fits.

use std::sync::Arc;

use gpui::{AnyElement, Context, RenderImage, Window, div, img, prelude::*, px};

use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

/// Nothing shows more of it than the largest screens do.
pub const MOST: (f32, f32) = (1920., 1200.);
const EDGE: f32 = 36.;

/// The one that is looked at, once it is here.
#[derive(Default)]
pub struct Large {
    pub blob: String,
    pub image: Option<Arc<RenderImage>>,
}

impl Workspace {
    pub fn shows_large(&self, cx: &gpui::App) -> bool {
        self.transcript.read(cx).large.is_some()
    }

    /// Whether there was one.
    pub fn close_large(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.transcript.update(cx, |transcript, _| transcript.large.take()).is_some();
        if had {
            cx.notify();
        }
        had
    }

    pub fn render_large(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let large = self.transcript.read(cx).large.as_ref()?;
        let room = window.viewport_size();
        let (wide, high) = (f32::from(room.width) - 2. * EDGE, f32::from(room.height) - 2. * EDGE);
        let shown = match &large.image {
            Some(image) => {
                let size = image.size(0);
                // As many pixels as it has, on a screen with two for each point.
                let (width, height) = (size.width.0 as f32 / 2., size.height.0 as f32 / 2.);
                // A small one is made larger, but not until it is only blocks.
                let scale = (wide / width).min(high / height).min(2.);
                img(image.clone()).w(px(width * scale)).h(px(height * scale)).rounded(px(10.)).into_any_element()
            }
            None => ui::working("large", &theme).into_any_element(),
        };
        let page = div()
            .id("large")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.86))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_large(cx);
                this.focus_main(window, cx);
            }))
            .child(shown);
        Some(page.into_any_element())
    }
}
