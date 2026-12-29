//! Pictures of a view for whoever makes it: an agent sees what it built before the user does,
//! wide and as narrow as on a phone, in the dark and in the light. They are drawn in a window
//! that nobody sees, by the same code as on the page.

use std::io::Cursor;
use std::time::{Duration, Instant};

use base64::Engine as _;
use gpui::{
    AnyWindowHandle, AsyncApp, Bounds, Context, Entity, Render, WeakEntity, Window, WindowAppearance, WindowBounds,
    WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use serde_json::{Value, json};

use crate::parts::Parts;
use crate::theme::{SANS, Theme};
use crate::workspace::Workspace;

/// A plugin that starts, and pictures in it, take a moment.
const PATIENCE: Duration = Duration::from_secs(12);
const STEP: Duration = Duration::from_millis(60);
/// It has not changed for so long, so it is what it wants to be.
const RESTS: Duration = Duration::from_millis(350);

struct Pose {
    parts: Entity<Parts>,
    width: f32,
}

impl Render for Pose {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        self.parts.update(cx, |parts, _| parts.width = self.width - 2. * crate::panel::EDGE);
        let page = div().size_full().bg(theme.canvas).font_family(SANS).p(px(crate::panel::EDGE));
        page.child(self.parts.clone())
    }
}

fn on_page<R>(
    page: &WeakEntity<Workspace>,
    own: AnyWindowHandle,
    cx: &mut AsyncApp,
    work: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> Option<R> {
    let page = page.upgrade()?;
    own.update(cx, |_, window, cx| page.update(cx, |page, cx| work(page, window, cx))).ok()
}

impl Workspace {
    pub fn picture_asked(&mut self, ask: Value, window: &mut Window, cx: &mut Context<Self>) {
        let view = ask["view"].as_str().unwrap_or_default().to_owned();
        let (wide, dark) = (ask["wide"] == true, ask["dark"] == true);
        let side = |key: &str, usual: f64| ask[key].as_f64().unwrap_or(usual).clamp(200., 2000.) as f32;
        let (width, height) =
            (side("width", if wide { 900. } else { 390. }), side("height", if wide { 640. } else { 760. }));
        self.views.posing.insert(view.clone(), wide);
        self.look_at_views(window, cx);
        let (transcript, gate, page) = (self.transcript.clone(), self.gate(), cx.entity().downgrade());
        let seen_by = view.clone();
        let bounds = Bounds::new(point(px(-8000.), px(0.)), size(px(width), px(height)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            ..Default::default()
        };
        let parts = cx.new(|cx| Parts::new(seen_by, transcript, gate, page, cx));
        let posed = parts.clone();
        let opened = cx.open_window(options, move |window, cx| {
            cx.keep_unseen(window.window_handle());
            window.pretend_appearance(if dark { WindowAppearance::Dark } else { WindowAppearance::Light });
            cx.new(|_| Pose { parts: posed, width })
        });
        // What a window draws belongs to it for as long as it is there, so the page is asked by way of its own.
        let own = window.window_handle();
        cx.spawn(async move |this, cx| {
            // Not by what it is of: that must be free to be drawn.
            let opened = opened.await.map(AnyWindowHandle::from);
            let drawn = match &opened {
                Ok(pose) => {
                    let start = Instant::now();
                    let (mut since, mut before) = (Instant::now(), 0);
                    loop {
                        cx.background_executor().timer(STEP).await;
                        let changes = on_page(&this, own, cx, |this, window, cx| {
                            // It may hold others by now.
                            this.look_at_views(window, cx);
                            // What it asked for while it was drawn, such as the rows of a long table.
                            this.flush(cx);
                            let seen = &this.transcript.read(cx).replica.seen;
                            let changes =
                                |id: &String| seen.get(id).filter(|one| !one.tree.is_null()).map(|one| one.changes);
                            let own = changes(&view)?;
                            // Those that lie in it are there only once it is.
                            let within: Vec<_> = this.held.views([&view].into_iter()).iter().map(changes).collect();
                            let is_whole =
                                !within.contains(&None) && seen.get(&view).is_some_and(|seen| !seen.is_waiting());
                            Some((own + within.into_iter().flatten().sum::<u64>(), is_whole))
                        });
                        let (changes, is_whole) = changes.flatten().unwrap_or_default();
                        if changes != before {
                            (before, since) = (changes, Instant::now());
                        }
                        let waits = pose.update(cx, |_, window, cx| {
                            parts.update(cx, Parts::refresh);
                            window.draw(cx).clear(cx);
                            parts.read(cx).waits_for_pictures()
                        });
                        let rests = before > 0 && is_whole && since.elapsed() > RESTS && !waits.unwrap_or(false);
                        if rests || start.elapsed() > PATIENCE {
                            break;
                        }
                    }
                    match before {
                        0 => Err("it shows nothing yet; see: tive block log".to_owned()),
                        _ => pose
                            .update(cx, |_, window, cx| {
                                // A list measures its rows on the first try, a drawing its room.
                                for _ in 0..3 {
                                    window.draw(cx).clear(cx);
                                }
                                let picture = window.render_to_image().map_err(|why| format!("no picture: {why:#}"))?;
                                let mut png = Vec::new();
                                let written = picture.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png);
                                written.map_err(|why| why.to_string())?;
                                Ok(base64::engine::general_purpose::STANDARD.encode(png))
                            })
                            .unwrap_or_else(|_| Err("the window was closed".into())),
                    }
                }
                Err(why) => Err(format!("no picture: {why:#}")),
            };
            if let Ok(pose) = opened {
                pose.update(cx, |_, window, _| window.remove_window()).ok();
            }
            let mut frame = json!({"type": "picture_answer", "ask": ask["ask"]});
            match drawn {
                Ok(data) => frame["data"] = data.into(),
                Err(why) => frame["problem"] = why.into(),
            }
            on_page(&this, own, cx, |this, window, cx| {
                this.views.posing.remove(&view);
                this.look_at_views(window, cx);
                this.request_home(frame);
            });
        })
        .detach();
    }
}
