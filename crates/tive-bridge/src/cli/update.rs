//! `tive update`: a newer bridge, for a computer without the app, which otherwise
//! brings it along.

use std::path::PathBuf;

use anyhow::{bail, ensure};
use serde_json::json;
use tive_core::update::{self, Channel, Feed};

use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

/// The program that is replaced: the one that Tive put in place itself.
fn place() -> anyhow::Result<PathBuf> {
    let ours = crate::config::real(&std::env::current_exe()?)?;
    let folder = crate::config::real(&super::state().join("bin")).unwrap_or_default();
    if cfg!(windows) || ours.parent() != Some(&*folder) {
        let why = Failure::new(Code::Conflict, format!("{} was not put there by Tive", ours.display()));
        return Err(why.with_next("update it the way it was installed").into());
    }
    Ok(ours)
}

pub async fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let (checks, back, preview) = (words.flag("--check"), words.flag("--back"), words.flag("--preview"));
    words.nothing_left("help update")?;
    if super::far::is_agent() && !checks {
        bail!(Failure::new(Code::NotAllowed, "only the user updates Tive"));
    }
    let channel = if preview { Channel::Preview } else { Channel::Stable };
    let done = tokio::task::spawn_blocking(move || change(checks, back, channel)).await??;
    out.value(&json!({"version": done.version, "newer": done.newer, "done": done.done}));
    out.line(done.said);
    Ok(())
}

struct Done {
    version: String,
    newer: bool,
    done: bool,
    said: String,
}

fn change(checks: bool, back: bool, channel: Channel) -> anyhow::Result<Done> {
    let failed = |why: String| anyhow::Error::from(Failure::new(Code::Failed, why));
    let updates = super::state().join("updates");
    let before = updates.join("before/tive-bridge");
    if back {
        update::go_back(&place()?, &before).map_err(failed)?;
        let said = super::service::start_newer()?;
        return Ok(Done {
            version: String::new(),
            newer: false,
            done: true,
            said: format!("The one before is back. {said}"),
        });
    }
    let feed = Feed::ours().ok_or_else(|| {
        Failure::new(Code::Conflict, "this build was not told where to look for newer ones")
            .with_next("update it the way it was installed")
    })?;
    let current = env!("CARGO_PKG_VERSION");
    let Some(newer) = update::look(&feed, channel, &update::kind(true), current).map_err(failed)? else {
        return Ok(Done {
            version: current.into(),
            newer: false,
            done: false,
            said: format!("{current} is the newest"),
        });
    };
    let version = newer.version.clone();
    if checks {
        let said = format!("{version} is there: tive update\n{}", newer.news);
        return Ok(Done { version, newer: true, done: false, said });
    }
    let place = place()?;
    let file = update::get(&newer, &updates.join("files")).map_err(failed)?;
    #[cfg(unix)]
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    // One that does not even start here must not take the place of one that does.
    let says = std::process::Command::new(&file).arg("help").output();
    ensure!(says.is_ok_and(|says| says.status.success()), "the new one does not run on this computer");
    update::replace(&file, &place, &before).map_err(failed)?;
    let said = super::service::start_newer()?;
    Ok(Done { version: version.clone(), newer: true, done: true, said: format!("{version} is in place. {said}") })
}
