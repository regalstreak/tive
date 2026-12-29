//! Markdown to flat, render-ready blocks.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::highlight::{Token, highlight};

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Rich),
    Heading {
        level: u8,
        text: Rich,
    },
    Item {
        depth: u8,
        marker: Marker,
        text: Rich,
    },
    Quote(Rich),
    Code {
        language: String,
        text: String,
        tokens: Vec<(Range<usize>, Token)>,
    },
    Table {
        rows: Vec<Vec<Rich>>,
    },
    /// A picture on the bridge's computer. Those of the web stay links: just
    /// asking for one can tell its server what a page made the agent write.
    Picture {
        path: String,
        about: String,
    },
    /// A sound on the bridge's computer, to be played where it is named. Those of the web stay links as well.
    Sound {
        path: String,
        about: String,
    },
    Rule,
}

/// The attachment id of a picture that a message only names.
pub fn picture_id(message: &str, path: &str) -> String {
    format!("picture/{message}/{path}")
}

/// The path of a picture we can show, if the address is one.
fn local_picture(address: &str) -> Option<String> {
    local(address, &["png", "jpg", "jpeg", "gif", "webp"])
}

fn local_sound(address: &str) -> Option<String> {
    local(address, &["mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "aiff", "aif"])
}

fn local(address: &str, endings: &[&str]) -> Option<String> {
    let path = address.strip_prefix("file://").unwrap_or(address);
    let extension = path.rsplit_once('.')?.1.to_lowercase();
    let shown = endings.contains(&&*extension);
    let is_local = !path.contains("://") && !path.starts_with("//") && !path.starts_with("data:");
    (shown && is_local).then(|| percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u64),
    Task(bool),
    /// A later paragraph of the same item.
    None,
}

/// Text plus styled, ascending, non-overlapping byte ranges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

impl Block {
    /// How much of it there is to read, in bytes; as `plain`, for what is drawn as text.
    pub fn length(&self) -> usize {
        match self {
            Block::Paragraph(t) | Block::Heading { text: t, .. } | Block::Item { text: t, .. } | Block::Quote(t) => {
                t.text.len()
            }
            Block::Code { text, .. } => text.len(),
            Block::Table { .. } | Block::Picture { .. } | Block::Sound { .. } | Block::Rule => 0,
        }
    }

    /// The block's text as it should be copied.
    pub fn plain(&self) -> String {
        match self {
            Block::Paragraph(t) | Block::Heading { text: t, .. } | Block::Item { text: t, .. } | Block::Quote(t) => {
                t.text.clone()
            }
            Block::Code { text, .. } => text.clone(),
            Block::Table { rows } => {
                let row = |r: &Vec<Rich>| r.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\t");
                rows.iter().map(row).collect::<Vec<_>>().join("\n")
            }
            Block::Picture { about, .. } | Block::Sound { about, .. } => about.clone(),
            Block::Rule => String::new(),
        }
    }
}

fn sound(path: String, about: String) -> Block {
    let name = || path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
    let about = if about.trim().is_empty() { name() } else { about };
    Block::Sound { path, about }
}

struct List {
    next: Option<u64>,
}

#[derive(Default)]
struct Builder {
    is_page: bool,
    blocks: Vec<Block>,
    rich: Rich,
    bold: u32,
    italic: u32,
    strike: u32,
    link: Option<String>,
    lists: Vec<List>,
    marker: Option<Marker>,
    quote: u32,
    heading: Option<u8>,
    code: Option<(String, String)>,
    table: Option<Vec<Vec<Rich>>>,
    /// Path and description of the picture or sound we are in.
    picture: Option<(String, String)>,
}

pub fn parse(source: &str) -> Vec<Block> {
    build(source, Builder::default())
}

/// A file rather than a message: its lines only end where the page is full, and
/// its tags are markup.
/// As one would read it to somebody: without signs, and code only mentioned.
pub fn spoken(source: &str) -> String {
    let mut said: Vec<String> = Vec::new();
    for block in parse(source) {
        let line = match block {
            Block::Paragraph(text) | Block::Quote(text) | Block::Heading { text, .. } => text.text,
            Block::Item { marker: Marker::Number(number), text, .. } => format!("{number}. {}", text.text),
            Block::Item { text, .. } => text.text,
            Block::Code { text, .. } => match text.lines().count() {
                0 | 1 => text,
                lines => format!("Code, {lines} lines."),
            },
            Block::Table { rows } => format!("A table with {} rows.", rows.len().saturating_sub(1)),
            Block::Picture { about, .. } if !about.is_empty() => format!("A picture: {about}."),
            Block::Picture { .. } => "A picture.".into(),
            Block::Sound { about, .. } => format!("A sound: {about}."),
            Block::Rule => continue,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        // A pause after each, also where nobody wrote a full stop.
        let ends = line.ends_with(['.', '!', '?', ':', ';', '…', '。', '！', '？']);
        said.push(if ends { line.to_owned() } else { format!("{line}.") });
    }
    said.join("\n")
}

pub fn parse_page(source: &str) -> Vec<Block> {
    build(source, Builder { is_page: true, ..Builder::default() })
}

fn build(source: &str, mut b: Builder) -> Vec<Block> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(source, options) {
        b.event(event);
    }
    b.flush();
    b.blocks
}

impl Builder {
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some((_, code)) => code.push_str(&text),
                None => self.push(&text, false),
            },
            Event::Code(text) => self.push(&text, true),
            // Agents emit raw tags as prose far more often than as markup.
            Event::Html(_) | Event::InlineHtml(_) if self.is_page => {}
            Event::Html(text) | Event::InlineHtml(text) => self.push(&text, false),
            Event::SoftBreak if self.is_page => self.push(" ", false),
            Event::SoftBreak | Event::HardBreak => self.rich.text.push('\n'),
            Event::Rule => {
                self.flush();
                self.blocks.push(Block::Rule);
            }
            Event::TaskListMarker(done) => self.marker = Some(Marker::Task(done)),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',']).next().unwrap_or_default().to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(next) => {
                self.flush();
                self.lists.push(List { next });
            }
            Tag::Item => {
                self.flush();
                self.marker = self.lists.last_mut().map(|list| match &mut list.next {
                    Some(n) => {
                        *n += 1;
                        Marker::Number(*n - 1)
                    }
                    None => Marker::Bullet,
                });
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Vec::new());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(rows) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::Strong => self.bold += 1,
            Tag::Emphasis => self.italic += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Image { dest_url, .. }
                if self.table.is_none() && local_picture(&dest_url).or(local_sound(&dest_url)).is_some() =>
            {
                self.flush();
                self.picture = local_picture(&dest_url).or(local_sound(&dest_url)).map(|path| (path, String::new()));
            }
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => self.link = Some(dest_url.into_string()),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote -= 1;
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    text.truncate(text.trim_end_matches('\n').len());
                    let tokens = highlight(&text, &language);
                    self.blocks.push(Block::Code { language, text, tokens });
                }
            }
            TagEnd::Item => {
                self.flush();
                self.marker = None;
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.rich);
                if let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => self.blocks.extend(self.table.take().map(|rows| Block::Table { rows })),
            TagEnd::Strong => self.bold -= 1,
            TagEnd::Emphasis => self.italic -= 1,
            TagEnd::Strikethrough => self.strike -= 1,
            TagEnd::Image if self.picture.is_some() => {
                let picture = self.picture.take();
                self.blocks.extend(picture.map(|(path, about)| match local_sound(&path) {
                    Some(_) => sound(path, about),
                    None => Block::Picture { path, about },
                }));
            }
            TagEnd::Link | TagEnd::Image => self.link = None,
            _ => {}
        }
    }

    fn push(&mut self, text: &str, code: bool) {
        if let Some((_, about)) = &mut self.picture {
            return about.push_str(text);
        }
        let start = self.rich.text.len();
        self.rich.text.push_str(text);
        let style = Style { bold: self.bold > 0, italic: self.italic > 0, strike: self.strike > 0, code };
        if style != Style::default() || self.link.is_some() {
            self.rich.spans.push(Span { range: start..self.rich.text.len(), style, link: self.link.clone() });
        }
    }

    /// The sound that a line is about, if it is a link to one and nothing else: most agents write it so.
    fn only_sound(&self, text: &Rich) -> Option<String> {
        let first = text.spans.first()?;
        let is_all = first.range.start == 0 && text.spans.last()?.range.end == text.text.len();
        let is_one = text.spans.windows(2).all(|two| two[0].range.end == two[1].range.start);
        let is_link = text.spans.iter().all(|span| span.link == first.link);
        first.link.as_deref().filter(|_| is_all && is_one && is_link && !self.is_page).and_then(local_sound)
    }

    fn flush(&mut self) {
        let mut text = std::mem::take(&mut self.rich);
        // What follows a picture starts with the end of its line.
        let skipped = text.text.len() - text.text.trim_start_matches('\n').len();
        text.text.drain(..skipped);
        for span in &mut text.spans {
            span.range = span.range.start.saturating_sub(skipped)..span.range.end.saturating_sub(skipped);
        }
        text.text.truncate(text.text.trim_end().len());
        text.spans.retain_mut(|span| {
            span.range.end = span.range.end.min(text.text.len());
            !span.range.is_empty()
        });
        let heading = self.heading.take();
        if text.text.is_empty() {
            return;
        }
        self.blocks.push(if let Some(level) = heading {
            Block::Heading { level, text }
        } else if !self.lists.is_empty() {
            let depth = (self.lists.len() - 1).min(u8::MAX as usize) as u8;
            Block::Item { depth, marker: self.marker.replace(Marker::None).unwrap_or(Marker::None), text }
        } else if self.quote > 0 {
            Block::Quote(text)
        } else if let Some(path) = self.only_sound(&text) {
            sound(path, text.text)
        } else {
            Block::Paragraph(text)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_aloud_has_no_signs_and_no_code() {
        let text = "## It **works**\n\nSee `main.rs` in [the docs](https://a.dev/x):\n\n1. One\n2. Two!\n\n```rs\nlet a = 1;\nlet b = 2;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n";
        let said = "It works.\nSee main.rs in the docs:\n1. One.\n2. Two!\nCode, 2 lines.\nA table with 1 rows.";
        assert_eq!(spoken(text), said);
        assert_eq!(spoken("  \n"), "");
    }

    #[test]
    fn a_page_joins_its_lines_and_hides_its_tags() {
        let text = |blocks: Vec<Block>| blocks.iter().map(Block::plain).collect::<Vec<_>>();
        let source = "one\ntwo <b>three</b>\n\n<p align=\"center\">\n</p>\n\nfour";
        assert_eq!(text(parse_page(source)), ["one two three", "four"]);
        assert_eq!(text(parse("one\ntwo")), ["one\ntwo"]);
    }

    #[test]
    fn styles_become_spans() {
        let blocks = parse("a **b** `c` [d](u)");
        let [Block::Paragraph(rich)] = &blocks[..] else { panic!("{blocks:?}") };
        assert_eq!(rich.text, "a b c d");
        let spans: Vec<_> =
            rich.spans.iter().map(|s| (&rich.text[s.range.clone()], s.style, s.link.as_deref())).collect();
        let plain = Style::default();
        assert_eq!(
            spans,
            [
                ("b", Style { bold: true, ..plain }, None),
                ("c", Style { code: true, ..plain }, None),
                ("d", plain, Some("u"))
            ]
        );
    }

    #[test]
    fn nested_lists_keep_depth_and_numbering() {
        let blocks = parse("3. a\n   - b\n4. c\n\n- [x] d");
        let items: Vec<_> = blocks
            .iter()
            .map(|b| match b {
                Block::Item { depth, marker, text } => (*depth, *marker, text.text.as_str()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            items,
            [
                (0, Marker::Number(3), "a"),
                (1, Marker::Bullet, "b"),
                (0, Marker::Number(4), "c"),
                (0, Marker::Task(true), "d")
            ]
        );
    }

    #[test]
    fn an_unclosed_fence_renders_while_streaming() {
        let blocks = parse("```rust\nlet a = 1;");
        assert!(
            matches!(&blocks[..], [Block::Code { language, text, .. }] if language == "rust" && text == "let a = 1;")
        );
    }

    #[test]
    fn pictures_of_this_computer_are_shown_and_others_linked() {
        let blocks = parse("Look:\n![A *fine* chart](out/my%20chart.png)\nand **more**");
        let [Block::Paragraph(before), Block::Picture { path, about }, Block::Paragraph(after)] = &blocks[..] else {
            panic!("{blocks:?}")
        };
        assert_eq!((&*before.text, &**path, &**about), ("Look:", "out/my chart.png", "A fine chart"));
        assert_eq!((&*after.text, &after.text[after.spans[0].range.clone()]), ("and more", "more"));
        for source in ["![a](https://x.com/a.png)", "![a](//x.com/a.png)", "![a](notes.md)"] {
            assert!(matches!(&parse(source)[..], [Block::Paragraph(_)]), "{source}");
        }
        assert!(matches!(&parse("|a|\n|-|\n|![a](b.png)|")[..], [Block::Table { .. }]));
    }

    #[test]
    fn sounds_of_this_computer_are_played_where_they_are_named() {
        let of = |source: &str| match &parse(source)[..] {
            [Block::Sound { path, about }] => Some((path.clone(), about.clone())),
            _ => None,
        };
        let is = |path: &str, about: &str| Some((path.to_owned(), about.to_owned()));
        assert_eq!(of("![](out/my%20song.MP3)"), is("out/my song.MP3", "my song.MP3"));
        assert_eq!(of("[A *calm* song](/tmp/a.wav)"), is("/tmp/a.wav", "A calm song"));
        // In the middle of a sentence, in a list, or in the web it is a link like any other.
        for source in
            ["Hear [it](/tmp/a.wav)", "- [it](/tmp/a.wav)", "[it](https://x.com/a.wav)", "[a](a.wav) [b](b.wav)"]
        {
            assert_eq!(of(source), None, "{source}");
        }
        assert_eq!(spoken("[A song](a.mp3)"), "A sound: A song.");
    }

    #[test]
    fn tables_copy_as_tabs() {
        assert_eq!(parse("|a|b|\n|-|-|\n|1|2|")[0].plain(), "a\tb\n1\t2");
    }
}
