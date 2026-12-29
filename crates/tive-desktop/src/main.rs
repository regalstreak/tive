//! TiveCode for macOS, Windows and Linux.

// Without a console behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod agents;
mod aloud;
mod aside;
#[cfg(mac)]
mod asleep;
mod bead;
mod beside;
mod block_menu;
mod blocks;
mod bringing;
mod browser;
mod changes;
mod clock;
mod computers;
mod dragging;
mod drive;
mod everywhere;
mod files;
mod film;
mod find;
mod first;
mod follow;
mod frame;
mod glass;
mod guests;
mod held;
mod held_live;
mod history;
mod input;
mod kept;
mod key_file;
mod keys;
mod kit;
mod lang;
mod large;
mod looks;
#[cfg_attr(not(mac), path = "portable.rs")]
mod mac;
mod mic;
mod motion;
mod offer;
mod open_with;
mod outside;
mod palette;
mod panel;
#[cfg_attr(not(mac), path = "portable_panes.rs")]
mod panes;
mod parts;
mod plugins;
mod poses;
mod prefs;
mod projects;
mod pulls;
mod quick;
mod quick_look;
mod returns;
mod roster;
mod schedules;
use tive_core::service;
mod settings;
mod setup;
mod sidebar;
mod songs;
mod sound;
mod ssh_asks;
mod tab_card;
mod tabs;
mod talk;
mod terminal;
mod theme;
mod transcript;
mod ui;
mod updates;
mod voice;
mod waiting;
mod welcome;
mod workspace;

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Entity, ListOffset, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    point, prelude::*, px, size,
};
use serde_json::Value;
use tive_core::client::Endpoint;

use prefs::Prefs;
use workspace::Workspace;

/// The connections run on a thread of their own; GPUI has its own executor.
pub fn runtime() -> &'static tokio::runtime::Handle {
    static RUNTIME: LazyLock<tokio::runtime::Handle> = LazyLock::new(|| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let runtime = runtime.expect("the system can start a runtime");
        let handle = runtime.handle().clone();
        std::thread::spawn(move || runtime.block_on(std::future::pending::<()>()));
        handle
    });
    &RUNTIME
}

/// `TIVE_URL` and `TIVE_TOKEN`, or the bridge `tivecode setup` configured here.
fn endpoint() -> Endpoint {
    if let Ok(url) = std::env::var("TIVE_URL") {
        return Endpoint { url, token: std::env::var("TIVE_TOKEN").unwrap_or_default() };
    }
    let home = std::env::home_dir().unwrap_or_default();
    let config = std::fs::read(home.join(".tivecode/config.json")).unwrap_or_default();
    let config: Value = serde_json::from_slice(&config).unwrap_or_default();
    let port = config["port"].as_u64().unwrap_or(8787);
    let token = config["token"].as_str().unwrap_or_default().to_owned();
    Endpoint { url: format!("ws://127.0.0.1:{port}/ws"), token }
}

/// `TIVE_BENCH=1`: scrolls the open chat and reports the time between frames.
fn bench(workspace: Entity<Workspace>, window: &mut Window) {
    fn step(workspace: Entity<Workspace>, mut frames: Vec<Duration>, last: Instant, window: &mut Window) {
        window.on_next_frame(move |window, cx| {
            let now = Instant::now();
            frames.push(now - last);
            if frames.len() == 1200 {
                frames.drain(..60);
                frames.sort();
                let at = |q: f64| frames[(frames.len() as f64 * q) as usize];
                eprintln!("frames p50 {:?} p95 {:?} p99 {:?} max {:?}", at(0.5), at(0.95), at(0.99), frames.last());
                return;
            }
            let down = (frames.len() / 300) % 2 == 1;
            workspace.update(cx, |workspace, cx| {
                workspace.transcript.update(cx, |t, cx| {
                    if frames.len() == 1 {
                        t.list.scroll_to(ListOffset { item_ix: t.replica.messages.len() / 2, offset_in_item: px(0.) });
                    }
                    t.list.scroll_by(px(if down { 60. } else { -60. }));
                    cx.notify();
                });
            });
            step(workspace, frames, now, window);
        });
    }
    step(workspace, Vec::new(), Instant::now(), window);
}

/// Another window, with its own connection and its own open chat.
pub fn open_window(wanted: Option<String>, computer: Option<String>, cx: &mut App) {
    open_window_as(wanted, computer, None, cx, |_, _| {});
}

/// The same, to look at one tab of its project there.
pub fn open_window_at(wanted: Option<String>, computer: Option<String>, tab: usize, cx: &mut App) {
    open_window_as(wanted, computer, None, cx, move |window, cx| {
        window.update(cx, |workspace, _, _| workspace.tab_first = Some(tab)).ok();
    });
}

/// The same somewhere else and of another kind, and tells which one it is.
pub fn open_window_as(
    wanted: Option<String>,
    computer: Option<String>,
    place: Option<(Bounds<gpui::Pixels>, gpui::WindowKind)>,
    cx: &mut App,
    opened: impl FnOnce(gpui::WindowHandle<Workspace>, &mut App) + 'static,
) {
    let benching = std::env::var_os("TIVE_BENCH").is_some();
    // For tests, which must not take the keyboard from whoever is typing.
    let background = benching || std::env::var_os("TIVE_BACKGROUND").is_some();
    let mut bounds = Bounds::centered(None, size(px(1180.), px(800.)), cx);
    // Not exactly on top of the others.
    let others = px(cx.windows().len() as f32 * 28.);
    bounds.origin += point(others, others);
    if background && !benching {
        // Out of reach of the mouse of whoever is working.
        bounds.origin.x -= px(6000.);
    }
    let is_quick = place.is_some();
    let (bounds, kind) = place.unwrap_or((bounds, gpui::WindowKind::Normal));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(if is_quick { 480. } else { 720. }), px(if is_quick { 320. } else { 480. }))),
        kind,
        // Seen through on a Mac, where the sidebar is glass.
        window_background: match cfg!(mac) {
            true => WindowBackgroundAppearance::Transparent,
            false => WindowBackgroundAppearance::Opaque,
        },
        focus: !background,
        inactive_frame_interval: if background { None } else { WindowOptions::default().inactive_frame_interval },
        titlebar: Some(TitlebarOptions {
            title: Some("Tive".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(19.), px(19.))),
        }),
        ..Default::default()
    };
    let connected = computers::connect(computer.as_deref(), cx);
    let is_first = cx.windows().is_empty();
    let opening = cx.open_window(options, move |window, cx| {
        let workspace = cx.new(|cx| Workspace::new(connected, computer, wanted, window, cx));
        if benching {
            let workspace = workspace.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                cx.update(|cx| {
                    if let Some(handle) = cx.windows().first() {
                        handle.update(cx, |_, window, _| bench(workspace, window)).ok();
                    }
                });
            })
            .detach();
        }
        #[cfg(mac)]
        if background {
            mac::stay_out_of_the_way(window);
        }
        if is_first {
            drive::press_keys(workspace.clone(), window, cx);
        }
        workspace
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(handle) => cx.update(|cx| opened(handle, cx)),
        Err(error) => {
            eprintln!("could not open a window: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    if !background {
        cx.activate(true);
    }
}

/// Nobody sees what an app says that was started from the Dock, so why it ended is written down.
fn note_crashes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |why| {
        let at = chrono::Local::now().format("%F %T");
        let folder = tive_core::service::Service::of_this_mac().state();
        let file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("app-crashes.log"));
        if let Ok(mut file) = file {
            use std::io::Write as _;
            writeln!(file, "{at} {} {why}\n{}", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture())
                .ok();
        }
        usual(why);
    }));
}

fn main() {
    // `ssh` starts this program to ask for a passphrase, and the app that runs asks it.
    if tive_core::ssh::is_asking() {
        std::process::exit(tive_core::ssh::ask());
    }
    clock::note(|| "began".into());
    note_crashes();
    let app = gpui_platform::application().with_assets(ui::Icons);
    let asked = outside::hear_links(&app);
    app.run(|cx: &mut App| {
        // Linux has no font that is always there.
        #[cfg(target_os = "linux")]
        if let Err(error) = cx.text_system().add_fonts(vec![include_bytes!("../assets/fonts/InterVariable.ttf").into()])
        {
            eprintln!("could not add our font: {error:#}");
        }
        cx.set_global(Prefs::load());
        setup::follow(cx);
        looks::show_icon(cx.global::<Prefs>());
        let computers = computers::Computers::load();
        let computer = computers.current();
        cx.set_global(computers);
        ssh_asks::listen(cx);
        updates::start(cx);
        key_file::follow(cx);
        outside::follow(asked, cx);
        if let Err(why) = quick::listen(cx) {
            eprintln!("no key for the quick window: {why}");
        }
        keys::apply(cx);
        #[cfg(mac)]
        mac::text_views_go_first();
        cx.on_action(|_: &keys::Quit, cx| cx.quit());
        cx.on_action(|_: &keys::Hide, cx| cx.hide());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        open_window(None, computer, cx);
    });
}
