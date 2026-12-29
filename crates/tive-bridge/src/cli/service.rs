//! `tive service`: the bridge as a service of this computer, for one without the app.

use serde_json::json;
use tive_core::service::Service;

use super::help;
use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

pub fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "status".into() } else { words.0.remove(0) };
    words.nothing_left("help service")?;
    if super::far::is_agent() && action != "status" {
        anyhow::bail!(Failure::new(Code::NotAllowed, "only the user starts and stops Tive itself"));
    }
    let service = Service::of_this_mac();
    let failed = |why: String| anyhow::Error::from(Failure::new(Code::Failed, why));
    let ours = std::env::current_exe()?;
    let ours = crate::config::real(&ours).unwrap_or(ours);
    let on_demand = "It starts when someone connects or uses tive, and ends when nobody has needed it for half an hour";
    let said = match &*action {
        "status" => match service.is_installed() {
            true => "Tive is a service here: it runs whenever you are logged in".to_owned(),
            false => format!("Tive is no service here. {on_demand}"),
        },
        "install" => {
            service.install(&ours).map_err(failed)?;
            lingers();
            "Tive runs here from now on, also after a restart".into()
        }
        // As far as this computer lets us; for `tive computer setup`.
        "try" => match service.install(&ours) {
            Ok(()) => {
                lingers();
                "It runs from now on, also after a restart".into()
            }
            Err(why) => {
                let_go();
                format!("It cannot be a service there ({why}). {on_demand}")
            }
        },
        "none" => {
            let_go();
            on_demand.into()
        }
        "restart" => {
            service.restart().map_err(failed)?;
            "started again".into()
        }
        "stop" => {
            service.stop().map_err(failed)?;
            "stopped, until you log in again or say: tive service restart".into()
        }
        "remove" => {
            service.remove().map_err(failed)?;
            "Tive is no service any more. Your chats and settings are still in ~/.tivecode".into()
        }
        _ => return Err(help::no_such("service", &action)),
    };
    out.value(&json!({"installed": service.is_installed(), "said": said}));
    out.line(said);
    Ok(())
}

/// After its program was replaced. Agents and terminals go on meanwhile.
pub fn start_newer() -> anyhow::Result<&'static str> {
    let service = Service::of_this_mac();
    if service.is_installed() {
        service.restart().map_err(|why| Failure::new(Code::Failed, why))?;
        return Ok("It runs now");
    }
    let_go();
    Ok("It runs from the next connection on")
}

/// One that was started because someone connected makes way for a newer one, which
/// the next connection starts. What works goes on meanwhile; see `holder.rs`.
fn let_go() {
    let lock = std::fs::read(super::state().join("bridge.lock")).unwrap_or_default();
    let lock: serde_json::Value = serde_json::from_slice(&lock).unwrap_or_default();
    let is_alive = lock["heartbeatAt"].as_i64().is_some_and(|at| crate::now_ms() - at < 20_000);
    let pid = lock["pid"].as_i64().filter(|_| is_alive && lock["owner"] == "reach");
    #[cfg(unix)]
    if let Some(pid) = pid.and_then(|pid| libc::pid_t::try_from(pid).ok()) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
        for _ in 0..50 {
            if unsafe { libc::kill(pid, 0) } != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    #[cfg(windows)]
    let _ = pid;
}

/// On Linux, services of a user end when they log out, unless they ask for this.
fn lingers() {
    if cfg!(target_os = "linux") {
        std::process::Command::new("loginctl").arg("enable-linger").output().ok();
    }
}
