//! Newer versions of the app: looks a few times a day, gets one, and puts it in
//! place while nobody uses the app and no agent works, or when it is quit. The one
//! before is kept, to go back to.
//!
//! Where the app cannot replace itself, as when the system installed it, it only
//! says that there is a newer one.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use gpui::{App, Context, Global, div, prelude::*};
use tive_core::update::{self, Channel, Feed, How, Newer};

use crate::prefs::Prefs;
use crate::settings::choices;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

const EVERY: Duration = Duration::from_secs(6 * 3600);
/// Nobody looked at the app for so long, so nobody minds that it starts over.
const RESTS: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
enum State {
    #[default]
    Nothing,
    Looking,
    /// There is one, which has to be fetched by the user or is about to be.
    Newer(Newer),
    Getting(Newer),
    /// Unpacked, and waits to be put in place.
    Ready(Newer, PathBuf),
    Failed(String),
}

pub struct Updates {
    feed: Option<Feed>,
    state: State,
    /// What is to be replaced; see [`place`].
    place: Option<PathBuf>,
    /// Since when no window of the app was in front.
    rests: Option<Instant>,
}

impl Global for Updates {}

fn folder() -> PathBuf {
    crate::prefs::path().with_file_name("updates")
}

/// The app as a whole: the bundle on a Mac, the folder it was unpacked to on Linux.
/// None if it may not be changed by this user, or was not installed at all.
fn place() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let place = match () {
        () if cfg!(target_os = "macos") => program.ancestors().find(|at| at.extension().is_some_and(|e| e == "app"))?,
        () if cfg!(target_os = "linux") => program.parent().filter(|at| at.join("tive-bridge").is_file())?,
        () => return None,
    };
    // Only trying tells whether one may.
    let probe = place.parent()?.join(format!(".tive-{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&probe, "").ok()?;
    std::fs::remove_file(probe).ok()?;
    Some(place.to_owned())
}

fn before(place: &Path) -> PathBuf {
    folder().join("before").join(place.file_name().unwrap_or_default())
}

/// Unpacks what was fetched. Returns what goes in the place of the app.
fn unpack(file: &Path) -> Result<PathBuf, String> {
    let into = folder().join("ready");
    std::fs::remove_dir_all(&into).ok();
    std::fs::create_dir_all(&into).map_err(|error| error.to_string())?;
    let mut command = match file.extension().is_some_and(|end| end == "zip") {
        true => Command::new("ditto"),
        false => Command::new("tar"),
    };
    match file.extension().is_some_and(|end| end == "zip") {
        true => command.args(["-x", "-k"]).arg(file).arg(&into),
        false => command.arg("-xzf").arg(file).arg("-C").arg(&into),
    };
    let ran = command.output().map_err(|error| error.to_string())?;
    if !ran.status.success() {
        return Err(String::from_utf8_lossy(&ran.stderr).trim().to_owned());
    }
    let inside = std::fs::read_dir(&into).map_err(|error| error.to_string())?.flatten().next();
    inside.map(|inside| inside.path()).ok_or_else(|| "there was nothing in it".into())
}

pub fn start(cx: &mut App) {
    let feed = Feed::ours();
    let place = feed.as_ref().and_then(|_| place());
    cx.set_global(Updates { feed, state: State::Nothing, place, rests: None });
    // Tests, and builds that do not look.
    let is_test = std::env::var_os("TIVE_BACKGROUND").is_some() && std::env::var_os("TIVE_UPDATES").is_none();
    if cx.global::<Updates>().feed.is_none() || is_test {
        return;
    }
    cx.on_app_quit(|cx| {
        put_in_place(cx);
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        let mut looked = None::<Instant>;
        loop {
            cx.update(|cx| {
                if looked.is_none_or(|last| last.elapsed() > EVERY) {
                    looked = Some(Instant::now());
                    look(false, cx);
                }
                let is_used = cx.active_window().is_some();
                let updates = cx.global_mut::<Updates>();
                updates.rests = if is_used { None } else { Some(updates.rests.unwrap_or_else(Instant::now)) };
                let rests = updates.rests.is_some_and(|since| since.elapsed() > RESTS);
                if rests && matches!(updates.state, State::Ready(..)) && !is_busy(cx) {
                    start_anew(true, cx);
                }
            });
            cx.background_executor().timer(Duration::from_secs(60)).await;
        }
    })
    .detach();
}

/// Whether anything in any window would be cut off.
fn is_busy(cx: &App) -> bool {
    let windows = cx.windows().into_iter().filter_map(|window| window.downcast::<Workspace>());
    windows.filter_map(|window| window.read(cx).ok()).any(|workspace| workspace.is_at_work(cx))
}

fn set(state: State, cx: &mut App) {
    cx.global_mut::<Updates>().state = state;
    cx.refresh_windows();
}

/// Looks for one. Asked by the user, it also gets it whatever the settings say.
pub fn look(asked: bool, cx: &mut App) {
    let (how, channel) = (cx.global::<Prefs>().updates, cx.global::<Prefs>().update_channel);
    let updates = cx.global::<Updates>();
    let Some(feed) = updates.feed.clone().filter(|_| asked || how != How::Never) else { return };
    if matches!(updates.state, State::Looking | State::Getting(_) | State::Ready(..)) {
        return;
    }
    set(State::Looking, cx);
    let looking = cx
        .background_executor()
        .spawn(async move { update::look(&feed, channel, &update::kind(false), env!("CARGO_PKG_VERSION")) });
    cx.spawn(async move |cx| {
        let found = looking.await;
        cx.update(|cx| match found {
            Ok(None) => set(State::Nothing, cx),
            Ok(Some(newer)) => {
                set(State::Newer(newer), cx);
                if how == How::Itself {
                    get(cx);
                }
            }
            // Without a network there is nothing to say, unless someone asked.
            Err(why) if asked => set(State::Failed(why), cx),
            Err(why) => {
                eprintln!("could not look for a newer version: {why}");
                set(State::Nothing, cx);
            }
        });
    })
    .detach();
}

fn get(cx: &mut App) {
    let State::Newer(newer) = cx.global::<Updates>().state.clone() else { return };
    if cx.global::<Updates>().place.is_none() {
        return;
    }
    set(State::Getting(newer.clone()), cx);
    let wanted = newer.clone();
    let getting = cx
        .background_executor()
        .spawn(async move { update::get(&wanted, &folder().join("files")).and_then(|file| unpack(&file)) });
    cx.spawn(async move |cx| {
        let got = getting.await;
        cx.update(|cx| set(got.map_or_else(State::Failed, |app| State::Ready(newer, app)), cx));
    })
    .detach();
}

/// Puts the one that waits in place, for the next start.
fn put_in_place(cx: &mut App) -> bool {
    let State::Ready(_, app) = cx.global::<Updates>().state.clone() else { return false };
    let Some(place) = cx.global::<Updates>().place.clone() else { return false };
    let done = update::replace(&app, &place, &before(&place));
    let state = match &done {
        Ok(()) => State::Nothing,
        Err(why) => State::Failed(why.clone()),
    };
    cx.global_mut::<Updates>().state = state;
    done.is_ok()
}

/// Ends this app, and starts the one that is in its place then.
fn start_anew(quietly: bool, cx: &mut App) {
    if !put_in_place(cx) {
        return cx.refresh_windows();
    }
    reopen(quietly, cx);
}

fn reopen(quietly: bool, cx: &mut App) {
    let Some(place) = cx.global::<Updates>().place.clone() else { return };
    let mut command = Command::new("/bin/sh");
    // Once this one is gone, as it holds the windows and the keys.
    let wait = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; shift; exec \"$@\"";
    command.args(["-c", wait, "sh", &std::process::id().to_string()]);
    match cfg!(target_os = "macos") {
        true => command.arg("open").args(quietly.then_some("-g")).arg(&place),
        false => command.arg(place.join("tive-app")),
    };
    match command.spawn() {
        Ok(_) => cx.quit(),
        Err(error) => set(State::Failed(error.to_string()), cx),
    }
}

fn go_back(cx: &mut App) {
    let Some(place) = cx.global::<Updates>().place.clone() else { return };
    match update::go_back(&place, &before(&place)) {
        Ok(()) => {
            // Or it would be there again tomorrow.
            Prefs::change(cx, |prefs| prefs.updates = How::Tells);
            cx.global_mut::<Updates>().state = State::Nothing;
            reopen(false, cx);
        }
        Err(why) => set(State::Failed(why), cx),
    }
}

impl Workspace {
    /// Rows about this for the page about the app.
    pub fn render_updates(&self, theme: Theme, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let updates = cx.global::<Updates>();
        if updates.feed.is_none() {
            let why = "This build was not told where to look for newer ones";
            return vec![ui::setting("Updates", Some(why.into()), div(), &theme).into_any_element()];
        }
        let place = updates.place.clone();
        let button = |id: &'static str, label: &'static str| ui::button(id, label, &theme);
        let main = |id: &'static str, label: &'static str| ui::primary(id, label, &theme);
        let (said, control) = match &updates.state {
            State::Nothing => (
                "This is the newest one that is known".to_owned(),
                button("look-for-updates", "Look now").on_click(|_, _, cx| look(true, cx)).into_any_element(),
            ),
            State::Looking => ("Looking…".into(), div().into_any_element()),
            State::Newer(newer) if place.is_none() => {
                let address = newer.address.clone();
                (
                    format!("{} is there. {}", newer.version, newer.news),
                    main("get-update", "Download").on_click(move |_, _, cx| cx.open_url(&address)).into_any_element(),
                )
            }
            State::Newer(newer) => (
                format!("{} is there. {}", newer.version, newer.news),
                main("get-update", "Get it").on_click(|_, _, cx| get(cx)).into_any_element(),
            ),
            State::Getting(newer) => (format!("Getting {}…", newer.version), div().into_any_element()),
            State::Ready(newer, _) => (
                format!("{} is put in place once you leave the app alone and no agent works", newer.version),
                main("use-update", "Start over now").on_click(|_, _, cx| start_anew(false, cx)).into_any_element(),
            ),
            State::Failed(why) => (
                why.clone(),
                button("look-for-updates", "Try again").on_click(|_, _, cx| look(true, cx)).into_any_element(),
            ),
        };
        let prefs = cx.global::<Prefs>();
        let hows = [("By itself", How::Itself), ("Tell me", How::Tells), ("Never", How::Never)];
        let channels = [("Stable", Channel::Stable), ("Preview", Channel::Preview)];
        let mut rows = vec![
            ui::setting("Updates", Some(said), control, &theme).into_any_element(),
            ui::setting(
                "New versions",
                Some("Your chats and terminals go on meanwhile".into()),
                choices("updates", &hows, prefs.updates, theme, |how, prefs| prefs.updates = how),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Which ones",
                Some("Preview is what comes next, with more mistakes in it".into()),
                choices("update-channel", &channels, prefs.update_channel, theme, |channel, prefs| {
                    prefs.update_channel = channel;
                }),
                &theme,
            )
            .into_any_element(),
        ];
        if place.is_some_and(|place| before(&place).exists()) {
            let back = button("go-back", "Go back").on_click(|_, _, cx| go_back(cx));
            let about = "If this one does not work for you. New versions then wait until you say so";
            rows.push(ui::setting("The version before", Some(about.into()), back, &theme).into_any_element());
        }
        rows
    }

    /// Whether there is one to be told of.
    pub fn has_update(&self, cx: &gpui::App) -> bool {
        matches!(cx.global::<Updates>().state, State::Newer(_) | State::Ready(..))
    }
}
