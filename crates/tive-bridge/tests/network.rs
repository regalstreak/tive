//! Every address in the code is in `docs/NETWORK.md`, so that the page stays true.

use std::path::Path;

/// Only shown, opened when asked, or a name rather than an address.
const FINE: [&str; 13] = [
    "localhost",
    "127.0.0.1",
    "aistudio.google.com",
    "duckduckgo.com",
    "www.googleapis.com",
    "github.com",
    "www.github.com",
    "www.google.com",
    "schemas.android.com",
    "www.w3.org",
    "www.apple.com",
    "a.dev",
    "json-schema.org",
];

fn sources(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|end| end == "rs" || end == "kt" || end == "swift") {
            found.push(path);
        }
    }
}

#[test]
fn no_address_is_missing_from_the_page_about_them() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = std::fs::read_to_string(root.join("docs/NETWORK.md")).unwrap();
    let mut files = Vec::new();
    for folder in [
        "crates/tive-bridge/src",
        "crates/tive-core/src",
        "crates/tive-desktop/src",
        "crates/tive-mobile/src",
        "crates/tive-proto/src",
        "crates/tive-push/src",
        "apps/android/app/src/main/java",
        "apps/ios/Sources",
    ] {
        sources(&root.join(folder), &mut files);
    }
    assert!(files.len() > 100, "the sources are elsewhere now");
    let mut missing = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        // What tests make up is no address of ours.
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        for (at, _) in text.match_indices("https://") {
            let host: String =
                text[at + 8..].chars().take_while(|c| c.is_ascii_alphanumeric() || ".-".contains(*c)).collect();
            let is_host = !host.ends_with(".example") && host.contains('.') && !host.ends_with('.') && host.len() > 4;
            if is_host && !FINE.contains(&&*host) && !page.contains(&host) {
                missing.push(format!("{host} in {}", file.display()));
            }
        }
    }
    assert!(missing.is_empty(), "say in docs/NETWORK.md why Tive talks to these:\n{}", missing.join("\n"));
}
