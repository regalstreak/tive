//! Says when what is on the screen first is there, and each time something moves
//! after that, for `scripts/numbers.sh` (`TIVE_CLOCK`, with when the app was started).

use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// In milliseconds since 1970, by whoever started us.
static STARTED: LazyLock<Option<f64>> =
    LazyLock::new(|| std::env::var("TIVE_CLOCK").ok().and_then(|at| at.parse().ok()));
static LAST: Mutex<String> = Mutex::new(String::new());

/// Tells how it looks now, if that is not how it was.
pub fn note(looks: impl FnOnce() -> String) {
    let Some(started) = *STARTED else { return };
    let looks = looks();
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last != looks {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.;
        eprintln!("clock {:.0} {looks}", now - started);
        *last = looks;
    }
}
