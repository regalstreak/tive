//! Drives a window in the background, for tests that must not take the keyboard
//! from whoever is typing.
//!
//! `TIVE_KEYS` is a list of steps: a keystroke for GPUI (`cmd-k`), a keystroke
//! through AppKit (`!cmd-k`), `=text_to_put` in the composer, `+/file/to/attach`,
//! `scroll@x,y,by`, `rest@x,y`, `pinch@x,y,by`, `swipe@x,y,by`, `wheel@x,y,steps`, `click@x,y` (or `,twice` or `,right`), `drag@x,y,to_x`, `glide@x,y,to_x,60` to measure one, `visit@address`, `link@of_another_computer`, `echo@40` and `draw@40` to measure the terminal and the window, `scrolls@x,y,120` to measure a page that is scrolled, `chats@20` to measure opening them, `drop@x,y,/file`, `js@script_for_the_page()`, `tap@x,y` and `type@some_text` by way of the system, `edit@text_of_the_open_file`, `page@/file.png` for a picture of the web page, `wait`, or with the `pictures` feature `shot@/file.png`.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Entity, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta,
    ScrollEvent, Window, point, px,
};

use crate::workspace::Workspace;

pub fn press_keys(workspace: Entity<Workspace>, window: &Window, cx: &mut App) {
    let Ok(script) = std::env::var("TIVE_KEYS") else { return };
    window
        .spawn(cx, async move |cx| {
            // A window in the background draws nothing by itself.
            #[cfg(feature = "pictures")]
            for _ in 0..if std::env::var_os("TIVE_CLOCK").is_some() { 400 } else { 0 } {
                cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                cx.background_executor().timer(Duration::from_millis(5)).await;
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
            for step in script.split_whitespace() {
                cx.background_executor().timer(Duration::from_millis(if step == "wait" { 1500 } else { 60 })).await;
                // Nothing is drawn while the screen is locked, and input needs a layout.
                #[cfg(feature = "pictures")]
                cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                let (kind, rest) = step.split_at(1);
                match kind {
                    _ if step == "wait" => {}
                    "!" => {
                        // AppKit calls back into GPUI, which must not be busy.
                        let keystroke = Keystroke::parse_with_os(rest, crate::keys::HERE).ok();
                        let press = cx.update(|_, cx| {
                            workspace.read(cx).composer.as_ref().zip(keystroke).map(|(c, key)| c.press(key))
                        });
                        let outcome = press.ok().flatten().map_or_else(|| "cannot press".into(), |press| press());
                        eprintln!("{step}: {outcome}");
                    }
                    "=" => {
                        let text = rest.replace('_', " ");
                        workspace.update(cx, |w, _| w.composer.iter().for_each(|c| c.set_text(&text)));
                    }
                    "+" => workspace.update(cx, |w, cx| w.attach(&[PathBuf::from(rest)], cx)),
                    _ if step.starts_with("scroll@") => {
                        let at = &step["scroll@".len()..];
                        let mut at = at.split(',').filter_map(|n| n.parse::<f64>().ok());
                        let (x, y, by) = (at.next().unwrap_or(0.), at.next().unwrap_or(0.), at.next().unwrap_or(-300.));
                        let view = cx.update(|_, cx| workspace.read(cx).composer.as_ref().map(|c| c.view_at(x, y)));
                        eprintln!("{step} goes to {}", view.ok().flatten().map_or_else(String::new, |view| view()));
                        let event = ScrollEvent {
                            position: point(px(x as f32), px(y as f32)),
                            delta: ScrollDelta::Pixels(point(px(0.), px(by as f32))),
                            ..Default::default()
                        };
                        cx.update(|window, cx| window.dispatch_event(PlatformInput::Scroll(event), cx)).ok();
                    }
                    // The mouse without a button, two fingers apart or together, and to the side.
                    _ if ["rest@", "pinch@", "swipe@"].iter().any(|kind| step.starts_with(kind)) => {
                        let (kind, at) = step.split_once('@').unwrap_or_default();
                        let mut at = at.split(',').filter_map(|n| n.parse::<f32>().ok());
                        let mut next = || at.next().unwrap_or(0.);
                        let (position, by) = (point(px(next()), px(next())), next());
                        let phase = gpui::TouchPhase::Started;
                        let event = match kind {
                            "rest" => PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }),
                            "pinch" => PlatformInput::Pinch(gpui::PinchEvent {
                                position,
                                delta: by,
                                modifiers: Default::default(),
                                phase,
                            }),
                            _ => PlatformInput::Scroll(ScrollEvent {
                                position,
                                delta: ScrollDelta::Pixels(point(px(by), px(0.))),
                                touch_phase: phase,
                                ..Default::default()
                            }),
                        };
                        cx.update(|window, cx| window.dispatch_event(event, cx)).ok();
                    }
                    // How long a frame takes us while something is looked at closer and closer: `frames@x,y,120`.
                    #[cfg(feature = "pictures")]
                    _ if step.starts_with("frames@") => {
                        let mut at = step["frames@".len()..].split(',').filter_map(|n| n.parse::<f32>().ok());
                        let mut next = || at.next().unwrap_or(0.);
                        let (position, count) = (point(px(next()), px(next())), next() as usize);
                        let mut took = Vec::new();
                        for ix in 0..count {
                            let delta = if ix % 40 < 20 { 0.03 } else { -0.03 };
                            let phase = gpui::TouchPhase::Moved;
                            let event = gpui::PinchEvent { position, delta, modifiers: Default::default(), phase };
                            let since = std::time::Instant::now();
                            // What changed is only known once the update is over.
                            cx.update(|window, cx| window.dispatch_event(PlatformInput::Pinch(event), cx)).ok();
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            took.push(since.elapsed().as_secs_f32() * 1000.);
                        }
                        took.sort_by(f32::total_cmp);
                        let at = |part: f32| took.get((took.len() as f32 * part) as usize).copied().unwrap_or(0.);
                        eprintln!("{step}: half in {:.1} ms, nearly all in {:.1} ms", at(0.5), at(0.95));
                    }
                    // How long a frame takes while a page is scrolled up and down: `scrolls@x,y,120`.
                    #[cfg(feature = "pictures")]
                    _ if step.starts_with("scrolls@") => {
                        let at: Vec<f32> = step["scrolls@".len()..].split(',').filter_map(|n| n.parse().ok()).collect();
                        let [x, y, count] = at[..] else { continue };
                        let position = point(px(x), px(y));
                        let mut took = Vec::new();
                        for ix in 0..count as usize {
                            cx.background_executor().timer(Duration::from_millis(7)).await;
                            let by = if ix % 80 < 40 { -12. } else { 12. };
                            let delta = ScrollDelta::Pixels(point(px(0.), px(by)));
                            let event = ScrollEvent { position, delta, ..Default::default() };
                            let since = std::time::Instant::now();
                            cx.update(|window, cx| window.dispatch_event(PlatformInput::Scroll(event), cx)).ok();
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            took.push(since.elapsed().as_secs_f32() * 1000.);
                        }
                        took.sort_by(f32::total_cmp);
                        let at = |part: f32| took.get((took.len() as f32 * part) as usize).copied().unwrap_or(0.);
                        eprintln!("{step}: half in {:.1} ms, nearly all in {:.1} ms", at(0.5), at(0.95));
                    }
                    // The same for the graphics chip, with the picture brought back: `paints@20`.
                    #[cfg(feature = "pictures")]
                    _ if step.starts_with("paints@") => {
                        let mut took = Vec::new();
                        for _ in 0..step["paints@".len()..].parse().unwrap_or(20) {
                            cx.update(|window, cx| {
                                window.draw(cx).clear(cx);
                                let since = std::time::Instant::now();
                                window.render_to_image().ok();
                                took.push(since.elapsed().as_secs_f32() * 1000.);
                            })
                            .ok();
                        }
                        took.sort_by(f32::total_cmp);
                        eprintln!("{step}: half in {:.1} ms", took.get(took.len() / 2).copied().unwrap_or(0.));
                    }
                    // The wheel of a mouse, by so many steps.
                    _ if step.starts_with("wheel@") => {
                        let mut at = step["wheel@".len()..].split(',').filter_map(|n| n.parse::<f32>().ok());
                        let (x, y, by) = (at.next().unwrap_or(0.), at.next().unwrap_or(0.), at.next().unwrap_or(3.));
                        let event = ScrollEvent {
                            position: point(px(x), px(y)),
                            delta: ScrollDelta::Lines(point(0., by)),
                            ..Default::default()
                        };
                        cx.update(|window, cx| window.dispatch_event(PlatformInput::Scroll(event), cx)).ok();
                    }
                    #[cfg(feature = "pictures")]
                    _ if step.starts_with("shot@") => {
                        let path = &step["shot@".len()..];
                        cx.update(|window, cx| {
                            // Twice: a list measures its rows on the first try.
                            window.draw(cx).clear(cx);
                            window.draw(cx).clear(cx);
                            match window.render_to_image() {
                                Ok(image) => image.save(path).expect("picture is writable"),
                                Err(error) => eprintln!("no picture: {error:#}"),
                            }
                            // AppKit draws the composer, so it is a picture of its own.
                            if let Some(composer) = &workspace.read(cx).composer {
                                eprintln!("composer {}", composer.picture(&format!("{path}.composer.png")));
                            }
                        })
                        .ok();
                    }
                    _ if step.starts_with("visit@") => {
                        cx.update(|window, cx| {
                            workspace.update(cx, |w, cx| w.visit(&step["visit@".len()..], window, cx));
                        })
                        .ok();
                    }
                    _ if step.starts_with("link@") => {
                        cx.update(|window, cx| {
                            workspace.update(cx, |w, cx| w.paste_link(&step["link@".len()..], window, cx));
                        })
                        .ok();
                    }
                    _ if step.starts_with("tap@") => {
                        let command = step.ends_with(",cmd");
                        let mut at = step["tap@".len()..].split(',').filter_map(|n| n.parse::<f64>().ok());
                        let (x, y) = (at.next().unwrap_or(0.), at.next().unwrap_or(0.));
                        let click = workspace.update(cx, |w, _| w.composer.as_ref().map(|c| c.click(x, y, command)));
                        if let Some(click) = click {
                            click();
                        }
                    }
                    _ if step.starts_with("type@") => {
                        let text = step["type@".len()..].replace('_', " ");
                        let typing = workspace.update(cx, |w, _| w.composer.as_ref().map(|c| c.type_text(text)));
                        eprintln!("{step} went to {}", typing.map_or_else(String::new, |typing| typing()));
                    }
                    _ if step.starts_with("draw@") => {
                        let mut times: Vec<f32> = Vec::new();
                        for _ in 0..step["draw@".len()..].parse().unwrap_or(20) {
                            // As often as a fast screen, so that what moves gets there.
                            cx.background_executor().timer(Duration::from_millis(7)).await;
                            let start = std::time::Instant::now();
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            times.push(start.elapsed().as_micros() as f32 / 1000.);
                        }
                        times.sort_by(f32::total_cmp);
                        eprintln!(
                            "drawing: median {} ms, slowest {} ms",
                            times[times.len() / 2],
                            times[times.len() - 1]
                        );
                    }
                    // A drag to the side in so many steps, and how long each takes until it is drawn: `glide@x,y,to_x,60`.
                    _ if step.starts_with("glide@") => {
                        let at: Vec<f32> = step["glide@".len()..].split(',').filter_map(|n| n.parse().ok()).collect();
                        let [from, y, to, count] = at[..] else { continue };
                        let button = MouseButton::Left;
                        let position = point(px(from), px(y));
                        let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
                        cx.update(|window, cx| {
                            window.dispatch_event(PlatformInput::MouseDown(down), cx);
                            window.draw(cx).clear(cx);
                        })
                        .ok();
                        let mut times: Vec<f32> = Vec::new();
                        for ix in 1..=count as usize {
                            cx.background_executor().timer(Duration::from_millis(7)).await;
                            let position = point(px(from + (to - from) * ix as f32 / count), px(y));
                            let moved = MouseMoveEvent { position, pressed_button: Some(button), ..Default::default() };
                            let start = std::time::Instant::now();
                            // What it changes is only known once the update is over.
                            cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseMove(moved), cx)).ok();
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            times.push(start.elapsed().as_micros() as f32 / 1000.);
                        }
                        let position = point(px(to), px(y));
                        let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
                        cx.update(|window, cx| window.dispatch_event(PlatformInput::MouseUp(up), cx)).ok();
                        times.sort_by(f32::total_cmp);
                        if let (Some(half), Some(slowest)) = (times.get(times.len() / 2), times.last()) {
                            eprintln!("dragging: median {half} ms, slowest {slowest} ms");
                        }
                    }
                    // Types that many letters into the terminal, quickly, and
                    // says how long each took to come back and to be drawn.
                    _ if step.starts_with("echo@") => {
                        let count = step["echo@".len()..].parse().unwrap_or(20);
                        let pieces = |cx: &mut gpui::AsyncWindowContext| {
                            workspace.update(cx, |w, cx| w.terminal().map_or(0, |t| t.read(cx).pieces))
                        };
                        let (mut back, mut drawn) = (Vec::new(), Vec::new());
                        for _ in 0..count {
                            let before = pieces(cx);
                            let start = std::time::Instant::now();
                            cx.update(|window, cx| {
                                window.dispatch_keystroke(Keystroke::parse("a").expect("a key"), cx);
                            })
                            .ok();
                            while pieces(cx) == before && start.elapsed().as_secs() < 2 {
                                cx.background_executor().timer(Duration::from_micros(300)).await;
                            }
                            back.push(start.elapsed().as_micros() as f32 / 1000.);
                            let start = std::time::Instant::now();
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            drawn.push(start.elapsed().as_micros() as f32 / 1000.);
                            cx.background_executor().timer(Duration::from_millis(25)).await;
                        }
                        for (what, mut times) in [("back", back), ("drawn", drawn)] {
                            times.sort_by(f32::total_cmp);
                            eprintln!(
                                "{what}: median {} ms, slowest {} ms",
                                times[times.len() / 2],
                                times[times.len() - 1]
                            );
                        }
                    }
                    // A file of this computer, let go of there.
                    _ if step.starts_with("drop@") => {
                        let mut parts = step["drop@".len()..].splitn(3, ',');
                        let mut number = || parts.next().and_then(|n| n.parse::<f32>().ok()).unwrap_or(0.);
                        let position = point(px(number()), px(number()));
                        let paths = vec![PathBuf::from(parts.next().unwrap_or_default())];
                        let paths = gpui::ExternalPaths(paths.into());
                        for event in [
                            gpui::FileDropEvent::Entered { position, paths },
                            gpui::FileDropEvent::Pending { position },
                            gpui::FileDropEvent::Submit { position },
                        ] {
                            cx.update(|window, cx| {
                                window.dispatch_event(PlatformInput::FileDrop(event), cx);
                                window.draw(cx).clear(cx);
                            })
                            .ok();
                        }
                    }
                    // Opens that many chats, one after the other, until each is drawn.
                    _ if step.starts_with("chats@") => {
                        let count = step["chats@".len()..].parse().unwrap_or(20);
                        let all: Vec<_> = workspace.update(cx, |w, cx| {
                            let sessions = &w.transcript.read(cx).replica.sessions;
                            sessions.iter().skip(1).take(count).map(|row| row.sid.clone()).collect()
                        });
                        let mut times: Vec<f32> = Vec::new();
                        for sid in all {
                            let start = std::time::Instant::now();
                            cx.update(|window, cx| workspace.update(cx, |w, cx| w.open(&sid, window, cx))).ok();
                            let is_there = |cx: &mut gpui::AsyncWindowContext| {
                                workspace.update(cx, |w, cx| {
                                    let replica = &w.transcript.read(cx).replica;
                                    !replica.is_loading() && !replica.messages.is_empty()
                                })
                            };
                            while !is_there(cx) && start.elapsed().as_secs() < 5 {
                                cx.background_executor().timer(Duration::from_micros(300)).await;
                            }
                            cx.update(|window, cx| window.draw(cx).clear(cx)).ok();
                            times.push(start.elapsed().as_micros() as f32 / 1000.);
                            cx.background_executor().timer(Duration::from_millis(60)).await;
                        }
                        times.sort_by(f32::total_cmp);
                        if let Some(slowest) = times.last() {
                            eprintln!("chats: median {} ms, slowest {slowest} ms", times[times.len() / 2]);
                        }
                    }
                    // How the pages stand that are blocks of their own.
                    // The quick window, as its key would do it, and how many windows there are then.
                    _ if step == "quick" => {
                        cx.update(|_, cx| crate::quick::toggle(cx)).ok();
                        cx.background_executor().timer(Duration::from_millis(1500)).await;
                        cx.update(|_, cx| {
                            eprintln!("windows {}, key: {:?}", cx.windows().len(), crate::quick::listen(cx))
                        })
                        .ok();
                    }
                    // What a screen reader is told, as JSON. Asked twice: the first time only wakes it.
                    #[cfg(mac)]
                    _ if step.starts_with("read@") => {
                        cx.update(|window, cx| {
                            crate::mac::ask_as_reader(window);
                            window.draw(cx).clear(cx);
                            window.draw(cx).clear(cx);
                            let tree = window.debug_a11y_tree_json().unwrap_or_default();
                            std::fs::write(&step["read@".len()..], tree).expect("it is writable");
                        })
                        .ok();
                    }
                    #[cfg(all(mac, feature = "pictures"))]
                    _ if step == "crash" => workspace.update(cx, |w, _| {
                        let pages =
                            w.browser.iter().flat_map(|browser| browser.tabs.values()).flat_map(|tabs| &tabs.all);
                        pages
                            .filter(|tab| tab.is_seen.get())
                            .filter_map(|tab| tab.web.as_ref())
                            .for_each(|web| web.crash());
                    }),
                    _ if step == "message" => {
                        workspace.update(cx, |w, _| eprintln!("message {}", w.describe_message()));
                    }
                    _ if step == "pages" => {
                        workspace.update(cx, |w, _| eprintln!("pages {}", w.describe_pages()));
                    }
                    _ if step.starts_with("js@") => {
                        let web = workspace.update(cx, |w, _| w.browser.as_ref().and_then(|b| b.web().cloned()));
                        web.iter().for_each(|web| web.run(&step["js@".len()..]));
                    }
                    _ if step.starts_with("edit@") => {
                        let text = step["edit@".len()..].replace('_', " ");
                        workspace.update(cx, |w, _| {
                            let editor = w.files.as_ref().and_then(crate::files::Files::editor);
                            let Some(editor) = editor else { return eprintln!("no editor") };
                            eprintln!("editor had {:?}, keyboard {}", editor.text(), editor.has_keyboard());
                            editor.set_text(&text);
                        });
                    }
                    _ if step.starts_with("page@") => {
                        let path = step["page@".len()..].to_owned();
                        workspace.update(cx, |w, _| {
                            if let Some(viewer) = w.files.as_ref().and_then(|files| files.viewer()) {
                                eprintln!("viewer {}", viewer.describe());
                                #[cfg(all(mac, feature = "pictures"))]
                                viewer
                                    .picture()
                                    .into_iter()
                                    .for_each(|png| std::fs::write(&path, png).expect("it is writable"));
                                return;
                            }
                            let Some(web) = w.browser.as_ref().and_then(|browser| browser.web()) else {
                                return eprintln!("no page");
                            };
                            eprintln!("page {:?} {}", web.visit(), web.describe());
                            web.picture(move |png| std::fs::write(&path, png).expect("it is writable"));
                        });
                    }
                    _ if step.starts_with("drag@") || step.starts_with("hold@") => {
                        let mut at = step["drag@".len()..].split(',').filter_map(|n| n.parse::<f32>().ok());
                        let mut next = || px(at.next().unwrap_or(0.));
                        let from = point(next(), next());
                        let (x, y) = (next(), next());
                        // Sideways, unless it says how far down.
                        let position = point(x, if y == px(0.) { from.y } else { y });
                        let button = MouseButton::Left;
                        let down = MouseDownEvent { button, position: from, click_count: 1, ..Default::default() };
                        let to = MouseMoveEvent { position, pressed_button: Some(button), ..Default::default() };
                        let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
                        // A hand moves on after the drag has begun.
                        let events = [
                            PlatformInput::MouseDown(down),
                            PlatformInput::MouseMove(to.clone()),
                            PlatformInput::MouseMove(to),
                            PlatformInput::MouseUp(up),
                        ];
                        // One that is held is not let go.
                        let count = if step.starts_with("hold@") { 3 } else { 4 };
                        for event in events.into_iter().take(count) {
                            // What a drag starts only listens once drawn.
                            cx.update(|window, cx| {
                                window.dispatch_event(event, cx);
                                window.draw(cx).clear(cx);
                            })
                            .ok();
                        }
                    }
                    _ if step.starts_with("click@") => {
                        let mut at = step["click@".len()..].split(',').filter_map(|n| n.parse::<f32>().ok());
                        let position = point(px(at.next().unwrap_or(0.)), px(at.next().unwrap_or(0.)));
                        let click_count = if step.ends_with(",twice") { 2 } else { 1 };
                        let button = if step.ends_with(",right") { MouseButton::Right } else { MouseButton::Left };
                        let modifiers = match step.ends_with(",cmd") {
                            true if cfg!(mac) => gpui::Modifiers::command(),
                            true => gpui::Modifiers::control(),
                            false => gpui::Modifiers::none(),
                        };
                        let down = MouseDownEvent { position, click_count, button, modifiers, ..Default::default() };
                        let up = MouseUpEvent { position, click_count, button, ..Default::default() };
                        cx.update(|window, cx| {
                            window.dispatch_event(PlatformInput::MouseDown(down), cx);
                            window.dispatch_event(PlatformInput::MouseUp(up), cx);
                        })
                        .ok();
                    }
                    _ => {
                        let handled = cx.update(|window, cx| {
                            let keystroke = Keystroke::parse_with_os(step, crate::keys::HERE);
                            keystroke.is_ok_and(|keystroke| {
                                // Buttons are pressed by letting go.
                                let lets_go = PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: keystroke.clone() });
                                let mut held = |modifiers| {
                                    let event = gpui::ModifiersChangedEvent { modifiers, capslock: Default::default() };
                                    window.dispatch_event(PlatformInput::ModifiersChanged(event), cx);
                                };
                                held(keystroke.modifiers);
                                let handled = window.dispatch_keystroke(keystroke, cx);
                                window.dispatch_event(lets_go, cx);
                                handled
                            })
                        });
                        cx.update(|window, cx| {
                            let event = gpui::ModifiersChangedEvent::default();
                            window.dispatch_event(PlatformInput::ModifiersChanged(event), cx);
                        })
                        .ok();
                        if !handled.unwrap_or(false) {
                            eprintln!("nothing handled {step}");
                        }
                    }
                }
            }
        })
        .detach();
}
