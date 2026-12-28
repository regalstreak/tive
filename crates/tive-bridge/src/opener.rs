//! `open` (`xdg-open` on Linux) as agents and their commands find it: what they open lands
//! in Tive, where the user is, instead of in some other window of the computer.
//!
//! It is the bridge's program under one more name, in the folder of `tive`, which is first on
//! their `PATH`; `BROWSER` leads here as well. Web addresses and files go to Tive. Whatever
//! has options, as `open -a Safari`, is meant for another app and goes to the real one, and
//! so does all that Tive cannot show, or if there is no Tive to ask.

use std::path::{Path, PathBuf};

/// What the system calls it. Windows opens things without a command of that kind.
pub const NAME: Option<&str> = if cfg!(target_os = "macos") {
    Some("open")
} else if cfg!(target_os = "linux") {
    Some("xdg-open")
} else {
    None
};

/// They install or start something rather than show it.
const FOR_THE_SYSTEM: [&str; 10] =
    ["dmg", "pkg", "command", "tool", "terminal", "workflow", "mobileconfig", "webloc", "desktop", "appimage"];

#[derive(Debug, PartialEq)]
pub enum Lead {
    /// An address of the web.
    Page(String),
    File(PathBuf),
}

/// Whether this process was started as it.
pub fn is_wanted() -> bool {
    let name = std::env::args_os().next().map(PathBuf::from);
    NAME.is_some() && name.as_deref().and_then(Path::file_name).and_then(|name| name.to_str()) == NAME
}

/// The file that a word means, if there is one: a path, or a `file://` address.
pub fn file(word: &str) -> Option<PathBuf> {
    let path = match word.strip_prefix("file://") {
        Some(rest) => {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            let rest = rest.split(['?', '#']).next().unwrap_or_default();
            PathBuf::from(percent_encoding::percent_decode_str(rest).decode_utf8().ok()?.into_owned())
        }
        None => PathBuf::from(word),
    };
    crate::config::real(&path).ok().filter(|path| path.exists())
}

pub fn is_page(path: &Path) -> bool {
    let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase());
    matches!(ending.as_deref(), Some("html" | "htm"))
}

/// Where words lead. None if they are for the real one.
fn leads(words: &[String]) -> Option<Vec<Lead>> {
    let words = match words {
        // Programs that go by `BROWSER` ask for "the app of that name", which is this one.
        [flag, app, rest @ ..] if flag == "-a" && NAME == Path::new(app).file_name().and_then(|n| n.to_str()) => rest,
        words => words,
    };
    let lead = |word: &String| {
        let lower = word.to_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return Some(Lead::Page(word.clone()));
        }
        let path = file(word).filter(|path| !word.starts_with('-') && path.is_file())?;
        let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default();
        (!FOR_THE_SYSTEM.contains(&&*ending)).then_some(Lead::File(path))
    };
    words.iter().map(lead).collect::<Option<Vec<_>>>().filter(|leads| !leads.is_empty())
}

/// The one of the system, never this one again.
fn real() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some("/usr/bin/open".into());
    }
    let own = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let all = std::env::split_paths(&path).map(|folder| folder.join(NAME.unwrap_or_default()));
    all.filter(|at| at.is_file()).find(|at| std::fs::canonicalize(at).ok() != own)
}

fn by_the_system(words: &[String]) -> i32 {
    let Some(real) = real() else {
        eprintln!("there is nothing here to open that with");
        return 1;
    };
    // It may start something that opens more, which again is for the system.
    let ran = std::process::Command::new(&real).args(words).env_remove("BROWSER").status();
    ran.ok().and_then(|status| status.code()).unwrap_or(1)
}

/// Returns what to exit with.
pub async fn run() -> i32 {
    let words: Vec<String> = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    let Some(leads) = leads(&words) else { return by_the_system(&words) };
    for lead in leads {
        match crate::cli::lead(lead).await {
            Ok(Some(said)) => eprintln!("Opened in Tive: {said}"),
            // Nobody there to show it.
            Ok(None) => return by_the_system(&words),
            Err(why) => {
                let real = real().unwrap_or_default();
                eprintln!("Tive did not open it: {why:#}");
                eprintln!("Only if the user wants it in another app: {} …", real.display());
                return 1;
            }
        }
    }
    0
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn of(words: &[&str]) -> Option<Vec<Lead>> {
        leads(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn pages_and_files_lead_here_and_the_rest_to_the_system() {
        let folder = std::env::temp_dir().join(format!("tive-opener-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let folder = crate::config::real(&folder).unwrap();
        let at = |name: &str| {
            std::fs::write(folder.join(name), "x").unwrap();
            folder.join(name)
        };
        let (page, app) = (at("a b.html"), at("Setup.dmg"));
        let text = |path: &Path| path.to_str().unwrap().to_owned();
        let address = "http://localhost:3000/?a=1";
        assert_eq!(of(&[address]), Some(vec![Lead::Page(address.into())]));
        assert_eq!(of(&[&text(&page)]), Some(vec![Lead::File(page.clone())]));
        let as_address = format!("file://{}#top", text(&page).replace(' ', "%20"));
        assert_eq!(of(&[&as_address]), Some(vec![Lead::File(page.clone())]));
        // As `open` of npm does with a `BROWSER`.
        if let Some(name) = NAME {
            assert_eq!(of(&["-a", &format!("/x/bin/{name}"), address]), Some(vec![Lead::Page(address.into())]));
        }
        for real in [&["-a", "Safari", address][..], &["-R", &text(&page)], &[&text(&app)], &[&text(&folder)]] {
            assert_eq!(of(real), None, "{real:?}");
        }
        for real in [&["mailto:a@b.c"][..], &["vscode://file/x"], &["/not/there"], &[]] {
            assert_eq!(of(real), None, "{real:?}");
        }
        std::fs::remove_dir_all(folder).ok();
    }
}
