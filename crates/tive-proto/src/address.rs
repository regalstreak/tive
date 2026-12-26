//! Addresses as people type them.

/// What was typed, as an address: `3000`, `localhost:3000/x`, `example.com`, or
/// else something to search for.
pub fn of(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    if typed.parse::<u16>().is_ok() {
        return Some(format!("http://localhost:{typed}"));
    }
    // By way of its redirect, Google answers with a page for old browsers.
    let bare = typed.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    if bare.eq_ignore_ascii_case("google.com") {
        return Some("https://www.google.com".into());
    }
    if typed.contains("://") {
        return (typed.starts_with("http://") || typed.starts_with("https://")).then(|| typed.to_owned());
    }
    let host = typed.split(['/', ':', '?']).next().unwrap_or_default();
    let is_local = host == "localhost" || host.ends_with(".local") || host.parse::<std::net::Ipv4Addr>().is_ok();
    let is_host = is_local || (host.contains('.') && !typed.contains(char::is_whitespace) && !host.ends_with('.'));
    if is_host {
        return Some(format!("{}://{typed}", if is_local { "http" } else { "https" }));
    }
    let query: String = typed
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect();
    Some(format!("https://duckduckgo.com/?q={query}"))
}
