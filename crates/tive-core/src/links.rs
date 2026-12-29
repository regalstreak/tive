//! What leads somewhere in a line of text, and whether it says where.

/// Something in a line that can be followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lead {
    /// An address of the web.
    Web(String),
    /// A file, and the line in it.
    File(String, Option<u32>),
}

/// The computer in an address, in small letters and without `www.`.
fn host(address: &str) -> Option<String> {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    // `github.com@evil.example` is at evil.example.
    let host = host.rsplit('@').next()?.to_lowercase();
    let host = host.split_once(':').map_or(&*host, |(host, _)| host);
    let host = host.trim_end_matches('.').trim_start_matches("www.");
    let is_name =
        host.contains('.') && !host.starts_with('.') && host.chars().all(|c| c.is_alphanumeric() || ".-".contains(c));
    (is_name || host == "localhost").then(|| host.to_owned())
}

/// Whether what is shown names another place than the one it leads to. Words that
/// name none, such as “the docs”, promise nothing.
pub fn leads_elsewhere(shown: &str, target: &str) -> bool {
    let shown = shown.trim();
    if shown.contains(char::is_whitespace) {
        return false;
    }
    let end = |host: &str| host.rsplit('.').next().unwrap_or_default().to_owned();
    // `main.rs` and `v1.2` are no computers.
    let names_one = shown.contains("://") || shown.starts_with("www.") || {
        host(shown).is_some_and(|host| ENDS.contains(&&*end(&host)))
    };
    names_one && host(shown) != host(target)
}

/// Endings of names that people know as addresses.
const ENDS: [&str; 24] = [
    "com", "org", "net", "io", "dev", "app", "ai", "co", "me", "edu", "gov", "info", "xyz", "cloud", "sh", "page",
    "site", "online", "tech", "store", "uk", "de", "in", "eu",
];

/// Whether an address can be read for what it is. Letters of other alphabets can look
/// like ours, and what stands before an `@` is no computer.
pub fn is_plain(target: &str) -> bool {
    let rest = target.split_once("://").map_or(target, |(_, rest)| rest);
    let place = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    place.is_ascii() && !place.contains('@') && !place.to_lowercase().split('.').any(|part| part.starts_with("xn--"))
}

/// The port of the computer itself that a page is told to come back to, as when one
/// signs in for a program in a terminal: `…&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fcallback`.
pub fn returns_to(target: &str) -> Option<u16> {
    let (_, query) = target.split_once('?')?;
    // Some are packed twice.
    let mut query = query.to_owned();
    for _ in 0..2 {
        query = percent_encoding::percent_decode_str(&query).decode_utf8_lossy().into_owned();
    }
    let at = ["http://localhost:", "http://127.0.0.1:", "http://[::1]:"];
    let rest = at.iter().find_map(|at| query.split_once(at).map(|(_, rest)| rest))?;
    let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
    port.parse().ok().filter(|port| *port > 0)
}

/// Whether it opens in a browser, rather than in some other app.
pub fn is_web(target: &str) -> bool {
    let target = target.trim_start().to_lowercase();
    target.starts_with("http://") || target.starts_with("https://")
}

/// What leads somewhere at a place of a line, counted in characters.
pub fn at(line: &str, column: usize) -> Option<Lead> {
    let chars: Vec<char> = line.chars().collect();
    let ends = |c: &char| c.is_whitespace() || "\"'`<>|│".contains(*c);
    if chars.get(column).is_none_or(ends) {
        return None;
    }
    let start = chars[..column].iter().rposition(ends).map_or(0, |at| at + 1);
    let end = chars[column..].iter().position(ends).map_or(chars.len(), |at| column + at);
    let word: String = chars[start..end].iter().collect();
    // Within brackets, or after a name: `(https://…)`, `url=https://…`.
    if let Some(from) = ["https://", "http://"].iter().filter_map(|scheme| word.find(scheme)).min() {
        return Some(Lead::Web(trimmed(&word[from..]).to_owned()));
    }
    let word = trimmed(word.trim_start_matches(['(', '[', '{']));
    let port = word.split('/').next()?.split_once(':').filter(|(host, _)| matches!(*host, "localhost" | "127.0.0.1"));
    if port.is_some_and(|(_, port)| port.parse::<u16>().is_ok()) {
        return Some(Lead::Web(format!("http://{word}")));
    }
    // `src/main.rs:12:5`, `a.py:3`
    let mut parts = word.splitn(3, ':');
    let path = parts.next()?;
    let number = parts.next().and_then(|line| line.parse().ok());
    let name = path.rsplit('/').next()?;
    let has_ending = name.rsplit_once('.').is_some_and(|(stem, end)| {
        (!stem.is_empty() || path.contains('/'))
            && (1..=10).contains(&end.len())
            && end.chars().all(char::is_alphanumeric)
            && end.contains(char::is_alphabetic)
    });
    let is_path = path.contains('/') && !path.contains("//") && path.len() > 1;
    (has_ending || is_path).then(|| Lead::File(path.to_owned(), number))
}

/// Without what ends the sentence around it.
fn trimmed(word: &str) -> &str {
    let mut word = word;
    loop {
        let next = word.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        // A bracket only if it was opened outside.
        let next = match next.chars().last() {
            Some(')') if next.matches('(').count() < next.matches(')').count() => &next[..next.len() - 1],
            Some(']') if next.matches('[').count() < next.matches(']').count() => &next[..next.len() - 1],
            Some('}') => &next[..next.len() - 1],
            _ => next,
        };
        if next == word {
            return word;
        }
        word = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_says_where_it_comes_back_to() {
        let login = "https://auth.example.com/authorize?a=b&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fcb&c=d";
        assert_eq!(returns_to(login), Some(1455));
        assert_eq!(returns_to("https://a.example/?to=http://127.0.0.1:80/x"), Some(80));
        assert_eq!(returns_to("https://a.example/?next=%2Fx%3Fr%3Dhttp%253A%252F%252Flocalhost%253A99"), Some(99));
        for none in
            ["https://a.example/", "https://a.example/?q=localhost:3000", "https://a.example/?r=http://b.example:80"]
        {
            assert_eq!(returns_to(none), None);
        }
    }

    #[test]
    fn links_that_say_another_place_are_told() {
        for (shown, target) in [
            ("https://github.com/a", "https://evil.example/a"),
            ("github.com", "https://github.com.evil.example"),
            ("https://github.com", "https://github.com@evil.example/"),
            ("www.bank.com", "http://bank.co"),
        ] {
            assert!(leads_elsewhere(shown, target), "{shown} → {target}");
        }
        for (shown, target) in [
            ("the docs", "https://a.example"),
            ("github.com/a", "https://www.github.com/a?b"),
            ("https://a.dev", "https://a.dev:443/x"),
            ("main.rs", "https://github.com/x/main.rs"),
            ("v1.2.3", "https://github.com/x"),
            ("#12", "https://github.com/x/issues/12"),
        ] {
            assert!(!leads_elsewhere(shown, target), "{shown} → {target}");
        }
        assert!(is_plain("https://a.dev/ä@b") && !is_plain("https://\u{430}pple.com"));
        assert!(!is_plain("https://xn--pple-43d.com") && !is_plain("https://github.com@evil.example/"));
        assert!(is_web("HTTPS://a.b") && !is_web("zoommtg://join") && !is_web("file:///etc/passwd"));
    }

    #[test]
    fn what_is_under_the_pointer_is_found() {
        let web = |line: &str, at_: usize| at(line, at_);
        assert_eq!(web("see (https://a.dev/x_(1)). Then", 12), Some(Lead::Web("https://a.dev/x_(1)".into())));
        assert_eq!(web("Local: http://localhost:5173/", 20), Some(Lead::Web("http://localhost:5173/".into())));
        assert_eq!(web("on localhost:3000, ok", 5), Some(Lead::Web("http://localhost:3000".into())));
        assert_eq!(at("error in src/main.rs:12:5", 14), Some(Lead::File("src/main.rs".into(), Some(12))));
        assert_eq!(at("  modified:   a.py", 15), Some(Lead::File("a.py".into(), None)));
        assert_eq!(at("total 16 v1.2 done", 11), None);
        assert_eq!((at("a b", 1), at("a", 9), at("", 0)), (None, None, None));
    }
}
