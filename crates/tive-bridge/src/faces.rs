//! What the people look like who committed something. GitHub knows whose an address of a
//! commit is, asked by the user's own `gh`; their pictures are kept for a month.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

use crate::transcript::string;

/// GitHub tells as many at once as the history does.
const PAGE: u64 = 50;
const MONTH: Duration = Duration::from_secs(30 * 24 * 3600);
/// Asked for small, so nothing honest is larger.
const MOST: usize = 256 * 1024;
const PICTURES: &str = "https://avatars.githubusercontent.com/";

#[derive(Debug, PartialEq)]
struct Person {
    email: String,
    login: String,
    picture: Option<String>,
}

/// Everybody once, from what GitHub says about commits.
fn people(commits: &[Value]) -> Vec<Person> {
    let mut all = BTreeMap::new();
    for one in commits {
        let Some(email) = string(&one["commit"]["author"], "email") else { continue };
        let Some(login) = string(&one["author"], "login") else { continue };
        // Only from where GitHub has them, whatever it says.
        let picture = string(&one["author"], "avatar_url").filter(|url| url.starts_with(PICTURES)).map(str::to_owned);
        all.entry(email.to_owned()).or_insert_with(|| (login.to_owned(), picture));
    }
    all.into_iter().map(|(email, (login, picture))| Person { email, login, picture }).collect()
}

fn kept_as(state: &Path, url: &str) -> PathBuf {
    let name: String = url[PICTURES.len()..].chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    state.join("faces").join(name.chars().take(80).collect::<String>())
}

async fn picture(state: &Path, url: &str) -> Option<Vec<u8>> {
    let kept = kept_as(state, url);
    let age = std::fs::metadata(&kept).ok().and_then(|meta| meta.modified().ok()?.elapsed().ok());
    if age.is_some_and(|age| age < MONTH) {
        return std::fs::read(&kept).ok();
    }
    let sized = format!("{url}{}s=64", if url.contains('?') { '&' } else { '?' });
    let asked = crate::speech::http().ok()?.get(sized).timeout(Duration::from_secs(10)).send();
    let told = asked.await.ok().filter(|told| told.status().is_success());
    let bytes = match told {
        Some(told) if told.content_length().is_none_or(|long| long <= MOST as u64) => told.bytes().await.ok(),
        _ => None,
    };
    let Some(bytes) = bytes.filter(|bytes| bytes.len() <= MOST) else {
        // An old one is better than none.
        return std::fs::read(&kept).ok();
    };
    std::fs::create_dir_all(state.join("faces")).ok();
    std::fs::write(&kept, &bytes).ok();
    Some(bytes.to_vec())
}

/// The people behind a part of the history. Nobody, if it is not on GitHub or `gh` is not
/// signed in: then their names have to do. Not for the thread of the hub.
pub fn of_history(root: &Path, state: &Path, skip: u64) -> Value {
    let asks = format!("repos/{{owner}}/{{repo}}/commits?per_page={PAGE}&page={}", skip / PAGE + 1);
    let told = crate::pulls::gh(root, &["api", &asks]).unwrap_or_default();
    let commits: Vec<Value> = serde_json::from_str(&told).unwrap_or_default();
    let runtime = tokio::runtime::Handle::current();
    let all = people(&commits).into_iter().map(|person| {
        let picture = person.picture.and_then(|url| runtime.block_on(picture(state, &url)));
        let picture = picture.map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes));
        json!({"email": person.email, "login": person.login, "picture": picture})
    });
    json!({"type": "faces", "people": all.collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_is_there_once_and_only_pictures_of_github_are_fetched() {
        let one = |email: &str, login: &str, url: &str| json!({"commit": {"author": {"email": email}}, "author": {"login": login, "avatar_url": url}});
        let (good, bad) = (format!("{PICTURES}u/1?v=4"), "https://avatars.githubusercontent.com.evil.example/u/1");
        let mut commits = vec![one("a@a", "ann", &good), one("a@a", "ann", &good), one("b@b", "bob", bad)];
        // Nobody at GitHub has this address.
        commits.push(json!({"commit": {"author": {"email": "c@c"}}, "author": null}));
        let all = people(&commits);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].login.as_str(), all[0].picture.as_ref()), ("ann", Some(&good)));
        assert_eq!((all[1].login.as_str(), &all[1].picture), ("bob", &None));
        assert!(kept_as(Path::new("/s"), &format!("{PICTURES}../../x")).starts_with("/s/faces"));
        assert!(!kept_as(Path::new("/s"), &format!("{PICTURES}../../x")).to_string_lossy().contains(".."));
    }
}
