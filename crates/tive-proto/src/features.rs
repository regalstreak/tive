//! What came to the protocol bit by bit, so that an app and a bridge of
//! different ages can say what the other one lacks. Each side says which it knows
//! (`can`), and does as before where the other one does not.

/// The name on the wire, and what it is to a person.
pub const FEATURES: &[(&str, &str)] = &[
    ("layouts", "tabs and blocks that are the same on all devices"),
    ("board", "web pages that are the same on all devices"),
    ("block_call", "the same calls for every kind of block"),
    ("undo", "bringing back tabs and projects that were closed"),
    ("devices", "opening something on another device"),
    ("rows", "less data for the list of chats"),
];

pub fn names() -> impl Iterator<Item = &'static str> {
    FEATURES.iter().map(|(name, _)| *name)
}

/// What the other side does not know, in words. One that says nothing is older than all of it.
pub fn lacking<'a>(can: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let can: Vec<_> = can.into_iter().collect();
    FEATURES.iter().filter(|(name, _)| !can.contains(name)).map(|(_, about)| *about).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_one_lacks_what_it_does_not_name() {
        assert_eq!(lacking(["layouts", "board", "block_call", "undo", "devices", "rows", "newer"]), [""; 0]);
        assert_eq!(lacking(["layouts"]).len(), FEATURES.len() - 1);
        assert_eq!(lacking([]).len(), FEATURES.len());
    }
}
