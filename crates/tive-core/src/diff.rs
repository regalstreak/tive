//! A unified diff, ready to draw.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Context,
    Added,
    Removed,
    /// Lines left out here.
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    /// The number in the new file, or in the old one for a removed line.
    pub number: u32,
    pub text: String,
}

/// The lines of the diff of one file. Headers are dropped; what lies between
/// hunks becomes a [`Kind::Gap`] whose number is how many lines it hides.
pub fn parse(diff: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut old, mut new) = (0, 0);
    // What the current hunk still has of each side. Outside of it, a line that
    // starts with "-" is a header.
    let (mut old_left, mut new_left) = (0, 0);
    for line in diff.lines() {
        if old_left == 0 && new_left == 0 {
            let Some((from, to)) = hunk(line) else { continue };
            let hidden = to.0.saturating_sub(new.max(1));
            if hidden > 0 {
                lines.push(Line { kind: Kind::Gap, number: hidden, text: String::new() });
            }
            (old, old_left) = from;
            (new, new_left) = to;
            continue;
        }
        let text = || line.get(1..).unwrap_or_default().to_owned();
        match line.as_bytes().first() {
            Some(b'+') => {
                lines.push(Line { kind: Kind::Added, number: new, text: text() });
                new += 1;
                new_left -= 1.min(new_left);
            }
            Some(b'-') => {
                lines.push(Line { kind: Kind::Removed, number: old, text: text() });
                old += 1;
                old_left -= 1.min(old_left);
            }
            Some(b'\\') => {}
            _ => {
                lines.push(Line { kind: Kind::Context, number: new, text: text() });
                (old, new) = (old + 1, new + 1);
                (old_left, new_left) = (old_left - 1.min(old_left), new_left - 1.min(new_left));
            }
        }
    }
    lines
}

/// `@@ -3,4 +3,5 @@` -> where each side starts, and how many lines it has.
fn hunk(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let mut ranges = line.strip_prefix("@@ -")?.split(' ');
    let range = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some((range(ranges.next()?)?, range(ranges.next()?.strip_prefix('+')?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(diff: &str) -> Vec<(char, u32, String)> {
        let sign = |kind| match kind {
            Kind::Context => ' ',
            Kind::Added => '+',
            Kind::Removed => '-',
            Kind::Gap => '~',
        };
        parse(diff).into_iter().map(|line| (sign(line.kind), line.number, line.text)).collect()
    }

    #[test]
    fn numbers_lines_and_marks_gaps() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -5,3 +5,3 @@ fn a\n one\n-two\n+2\n three\n@@ -20 +20,2 @@\n x\n+y\n\\ No newline at end of file\n";
        let expected = [
            ('~', 4, ""),
            (' ', 5, "one"),
            ('-', 6, "two"),
            ('+', 6, "2"),
            (' ', 7, "three"),
            ('~', 12, ""),
            (' ', 20, "x"),
            ('+', 21, "y"),
        ];
        assert_eq!(short(diff), expected.map(|(kind, number, text)| (kind, number, text.to_owned())));
    }

    #[test]
    fn lines_that_look_like_headers_are_lines() {
        let diff = "--- a/x\n+++ b/x\n@@ -1,2 +1,1 @@\n--- old\n keep\n";
        assert_eq!(short(diff), [('-', 1, "-- old".to_owned()), (' ', 1, "keep".to_owned())]);
    }

    #[test]
    fn nonsense_is_nothing() {
        assert_eq!(parse("Binary files a and b differ\n@@ what @@\n+x"), []);
    }
}
