//! A small language-agnostic lexer. Agent output is mostly short snippets in
//! dozens of languages, often cut off mid-stream; one forgiving scanner covers
//! that at no memory cost, where grammar-based highlighters hold tens of MB.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Keyword,
    Type,
    Function,
    String,
    Number,
    Comment,
}

const KEYWORDS: &[&str] = &[
    "abstract",
    "and",
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "def",
    "default",
    "defer",
    "del",
    "do",
    "done",
    "elif",
    "else",
    "end",
    "enum",
    "esac",
    "except",
    "export",
    "extends",
    "extern",
    "false",
    "fi",
    "final",
    "finally",
    "fn",
    "for",
    "from",
    "func",
    "function",
    "guard",
    "if",
    "impl",
    "implements",
    "import",
    "in",
    "interface",
    "internal",
    "is",
    "lambda",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "new",
    "nil",
    "none",
    "None",
    "not",
    "null",
    "object",
    "of",
    "open",
    "or",
    "override",
    "package",
    "pass",
    "private",
    "protected",
    "pub",
    "public",
    "raise",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "switch",
    "then",
    "this",
    "throw",
    "trait",
    "true",
    "True",
    "False",
    "try",
    "type",
    "typeof",
    "undefined",
    "unsafe",
    "use",
    "using",
    "val",
    "var",
    "void",
    "when",
    "where",
    "while",
    "with",
    "yield",
];

/// Highlighted, non-overlapping byte ranges in ascending order.
pub fn highlight(code: &str, language: &str) -> Vec<(Range<usize>, Token)> {
    let language = language.to_ascii_lowercase();
    if matches!(language.as_str(), "" | "text" | "txt" | "plain" | "plaintext" | "console" | "output") {
        return Vec::new();
    }
    if matches!(language.as_str(), "md" | "markdown" | "mdx") {
        return markdown(code);
    }
    let hash_comments = matches!(
        language.as_str(),
        "py" | "python"
            | "sh"
            | "bash"
            | "zsh"
            | "shell"
            | "fish"
            | "rb"
            | "ruby"
            | "yaml"
            | "yml"
            | "toml"
            | "make"
            | "makefile"
            | "dockerfile"
            | "perl"
            | "r"
            | "ini"
            | "conf"
            | "nix"
            | "elixir"
    );
    let dash_comments = matches!(language.as_str(), "sql" | "lua" | "haskell" | "hs" | "applescript");
    let slash_comments = !hash_comments && !dash_comments;

    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &code[at..];
        let byte = bytes[at];
        let word_break = at == 0 || !is_word(bytes[at - 1]);
        let line_comment = (slash_comments && rest.starts_with("//") && (at == 0 || bytes[at - 1] != b':'))
            || (hash_comments && byte == b'#' && word_break)
            || (dash_comments && rest.starts_with("--"));
        let end = if line_comment {
            let end = at + rest.find('\n').unwrap_or(rest.len());
            out.push((at..end, Token::Comment));
            end
        } else if slash_comments && rest.starts_with("/*") {
            let end = at + rest.find("*/").map_or(rest.len(), |ix| ix + 2);
            out.push((at..end, Token::Comment));
            end
        } else if matches!(byte, b'"' | b'`') || (byte == b'\'' && is_quote(rest, word_break)) {
            let end = at + string_len(rest.as_bytes());
            out.push((at..end, Token::String));
            end
        } else if byte.is_ascii_digit() && word_break {
            let len = rest.bytes().take_while(|b| is_word(*b) || *b == b'.').count();
            out.push((at..at + len, Token::Number));
            at + len
        } else if is_word(byte) {
            let len = rest.bytes().take_while(|b| is_word(*b)).count();
            let word = &rest[..len];
            let token = if KEYWORDS.contains(&word) {
                Some(Token::Keyword)
            } else if rest.as_bytes().get(len) == Some(&b'(') {
                Some(Token::Function)
            } else if byte.is_ascii_uppercase() && word.bytes().any(|b| b.is_ascii_lowercase()) {
                Some(Token::Type)
            } else {
                None
            };
            out.extend(token.map(|t| (at..at + len, t)));
            at + len
        } else {
            at + rest.chars().next().map_or(1, char::len_utf8)
        };
        at = end;
    }
    out
}

/// Markdown as it is written: headings, marks of lists, code and links.
fn markdown(code: &str) -> Vec<(Range<usize>, Token)> {
    let (mut out, mut at, mut in_code) = (Vec::new(), 0, false);
    for line in code.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let text = line.trim_end();
        let bare = text.trim_start();
        let from = start + text.len() - bare.len();
        let end = start + text.len();
        if bare.starts_with("```") || bare.starts_with("~~~") {
            in_code = !in_code;
            out.push((from..end, Token::Comment));
            continue;
        }
        if in_code {
            out.extend((from < end).then_some((from..end, Token::String)));
            continue;
        }
        let hashes = bare.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&hashes) && bare.as_bytes().get(hashes) == Some(&b' ') {
            out.push((from..end, Token::Keyword));
            continue;
        }
        if bare.starts_with('>') {
            out.push((from..end, Token::Comment));
            continue;
        }
        let digits = bare.bytes().take_while(u8::is_ascii_digit).count();
        let mark = match () {
            () if ["- ", "* ", "+ "].iter().any(|mark| bare.starts_with(mark)) => 1,
            () if digits > 0 && bare[digits..].starts_with(". ") => digits + 1,
            () => 0,
        };
        out.extend((mark > 0).then_some((from..from + mark, Token::Number)));
        let mut here = from + mark;
        while let Some(next) = code[here..end].find(['`', '[']) {
            let open = here + next;
            let rest = &code[open..end];
            let len = match rest.starts_with('`') {
                true => rest[1..].find('`').map(|ix| ix + 2),
                false => rest.find("](").and_then(|ix| rest[ix..].find(')').map(|close| ix + close + 1)),
            };
            if let Some(len) = len {
                out.push((open..open + len, if rest.starts_with('`') { Token::String } else { Token::Function }));
            }
            here = open + len.unwrap_or(1);
        }
    }
    out
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Tells `'text'` from an apostrophe or a Rust lifetime.
fn is_quote(rest: &str, word_break: bool) -> bool {
    word_break && rest[1..].lines().next().is_some_and(|line| line.contains('\''))
}

/// Length of the string literal at the start, unterminated ones ending at the
/// line, except for backticks, which span lines.
fn string_len(bytes: &[u8]) -> usize {
    let quote = bytes[0];
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b if b == quote => return at + 1,
            b'\n' if quote != b'`' => return at,
            _ => {}
        }
        at += 1;
    }
    // A trailing backslash may have stepped past the end.
    bytes.len()
}

/// Coloring more than this would hold up a window.
const COLORED: usize = 400 * 1024;

/// Splits colored text into lines. A comment over several lines colors each.
pub fn lines(text: &str, language: &str) -> Vec<(String, Vec<(Range<usize>, Token)>)> {
    let text = text.replace('\t', "    ");
    let tokens = if text.len() > COLORED { Vec::new() } else { highlight(&text, language) };
    let mut tokens = tokens.into_iter().peekable();
    let mut start = 0;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let end = start + line.len();
        let mut colors = Vec::new();
        while let Some((range, token)) = tokens.next_if(|(range, _)| range.start < end) {
            let part = range.start.max(start) - start..range.end.min(end) - start;
            if !part.is_empty() {
                colors.push((part, token));
            }
            if range.end > end {
                // The rest belongs to the next line.
                let mut rest = vec![(end + 1..range.end, token)];
                rest.extend(tokens);
                tokens = rest.into_iter().peekable();
                break;
            }
        }
        lines.push((line.trim_end_matches('\r').to_owned(), colors));
        start = end + 1;
    }
    if lines.len() > 1 && lines.last().is_some_and(|(line, _)| line.is_empty()) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens<'a>(code: &'a str, language: &str) -> Vec<(&'a str, Token)> {
        highlight(code, language).into_iter().map(|(r, t)| (&code[r], t)).collect()
    }

    #[test]
    fn classifies_common_tokens() {
        assert_eq!(
            tokens("let x: String = f(\"a\\\"b\", 42); // hi", "rust"),
            [
                ("let", Token::Keyword),
                ("String", Token::Type),
                ("f", Token::Function),
                ("\"a\\\"b\"", Token::String),
                ("42", Token::Number),
                ("// hi", Token::Comment)
            ]
        );
    }

    #[test]
    fn markdown_shows_its_marks() {
        let text = "# Title\n1. see `x` and [y](z)\n```rs\nlet a;\n```\nplain [ `";
        let expected = [
            ("# Title", Token::Keyword),
            ("1.", Token::Number),
            ("`x`", Token::String),
            ("[y](z)", Token::Function),
            ("```rs", Token::Comment),
            ("let a;", Token::String),
            ("```", Token::Comment),
        ];
        assert_eq!(tokens(text, "md"), expected);
    }

    #[test]
    fn comment_style_follows_the_language() {
        assert_eq!(tokens("# note", "python"), [("# note", Token::Comment)]);
        assert_eq!(tokens("# note", "c"), []);
        assert_eq!(tokens("curl https://a.b", "js"), []);
    }

    #[test]
    fn never_panics_on_truncated_or_multibyte_input() {
        for code in ["\"abc", "'", "`x\\", "/* open", "é\"🙂", "\\", "'a 'b"] {
            for (range, _) in highlight(code, "rust") {
                assert!(code.get(range).is_some());
            }
        }
    }

    #[test]
    fn colors_are_split_between_lines() {
        let lines = super::lines("let a = 1;\n/* one\ntwo */ let b;\n", "rs");
        let texts: Vec<_> = lines.iter().map(|(text, _)| &**text).collect();
        assert_eq!(texts, ["let a = 1;", "/* one", "two */ let b;"]);
        assert_eq!(lines[0].1[0].0, 0..3);
        assert_eq!(lines[1].1[0].0, 0..6);
        assert_eq!(lines[2].1[0].0, 0..6);
        assert_eq!(lines[2].1[1].0, 7..10);
    }
}
