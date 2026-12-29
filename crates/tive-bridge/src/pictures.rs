//! Pictures that programs show in a terminal, in the three ways there are: that
//! of iTerm (`OSC 1337`), of Kitty (`APC G`) and Sixel. They are taken out of what
//! was printed and kept as files. In their place comes a short mark that says
//! which picture is there and how many cells it takes, so that apps need to know
//! none of the three, and what is kept of the output stays small.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};
use std::path::PathBuf;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use image::{ImageFormat, ImageReader, RgbaImage};

/// Of one picture as it comes.
const LARGEST: usize = 48 << 20;
/// Sides of one, in pixels.
const SIDE: u32 = 8192;
/// Of one terminal, newest first.
const MOST: usize = 60;
/// What a cell measures if no app has said so.
const CELL: (u16, u16) = (10, 20);

/// What a piece of output is made of.
#[derive(Debug, PartialEq)]
pub enum Piece {
    /// To be shown as it is.
    Plain(Vec<u8>),
    /// To be said to the program.
    Answer(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Iterm,
    Kitty,
    Sixel,
}

/// A picture that is there as a file.
#[derive(Clone)]
struct Stored {
    id: String,
    width: u32,
    height: u32,
}

/// What Kitty said about one, whose data may come in several parts.
#[derive(Default)]
struct Coming {
    about: HashMap<char, String>,
    data: Vec<u8>,
}

pub struct Pictures {
    folder: PathBuf,
    /// In pixels.
    pub cell: (u16, u16),
    held: Vec<u8>,
    inside: Option<Kind>,
    /// It is too large, and only its end is waited for.
    skips: bool,
    coming: Option<Coming>,
    /// By the numbers that programs gave them.
    known: HashMap<u32, Stored>,
    ids: Vec<String>,
}

/// Whether a sequence begins here. None if more has to come to know.
fn begins(bytes: &[u8]) -> Option<Option<Kind>> {
    const ITERM: &[u8] = b"\x1b]1337;";
    const KITTY: &[u8] = b"\x1b_G";
    for (start, kind) in [(ITERM, Kind::Iterm), (KITTY, Kind::Kitty)] {
        if bytes.starts_with(start) {
            return Some(Some(kind));
        }
        if start.starts_with(bytes) {
            return None;
        }
    }
    let Some(rest) = bytes.strip_prefix(b"\x1bP") else { return Some(None) };
    let numbers = rest.iter().take_while(|byte| byte.is_ascii_digit() || **byte == b';').count();
    match rest.get(numbers) {
        Some(b'q') => Some(Some(Kind::Sixel)),
        None if numbers < 32 => None,
        _ => Some(None),
    }
}

impl Pictures {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            cell: CELL,
            held: Vec::new(),
            inside: None,
            skips: false,
            coming: None,
            known: HashMap::new(),
            ids: Vec::new(),
        }
    }

    pub fn take(&mut self, bytes: &[u8]) -> Vec<Piece> {
        // Nearly always there is nothing of this kind.
        if self.held.is_empty() && !bytes.contains(&0x1b) {
            return vec![Piece::Plain(bytes.to_vec())];
        }
        let (mut pieces, mut plain) = (Vec::new(), Vec::new());
        let mut all = std::mem::take(&mut self.held);
        // What was looked at before has no end in it; one may begin with its last byte.
        let mut looked = all.len().saturating_sub(1);
        all.extend_from_slice(bytes);
        let mut at = 0;
        while at < all.len() {
            if let Some(kind) = self.inside {
                let from = looked.max(at);
                let end = (from..all.len()).find_map(|ix| match all[ix] {
                    7 if kind == Kind::Iterm => Some((ix, ix + 1)),
                    0x1b if all.get(ix + 1) == Some(&b'\\') => Some((ix, ix + 2)),
                    _ => None,
                });
                let Some((end, next)) = end else {
                    if all.len() - at > LARGEST {
                        self.skips = true;
                    }
                    // Of one that is left out only its last byte is needed.
                    let keep = if self.skips { all.len() - 1 } else { at };
                    self.held = all.split_off(keep);
                    break;
                };
                self.inside = None;
                if !std::mem::take(&mut self.skips) {
                    self.read(kind, &all[at..end], &mut plain, &mut pieces);
                }
                at = next;
                continue;
            }
            let Some(found) = all[at..].iter().position(|byte| *byte == 0x1b).map(|found| found + at) else {
                plain.extend_from_slice(&all[at..]);
                break;
            };
            plain.extend_from_slice(&all[at..found]);
            at = found;
            // How large a cell is in pixels.
            const ASKS: &[u8] = b"\x1b[16t";
            if all[at..].starts_with(ASKS) {
                let answer = format!("\x1b[6;{};{}t", self.cell.1, self.cell.0);
                say(&mut plain, &mut pieces, answer);
                at += ASKS.len();
                continue;
            }
            match begins(&all[at..]) {
                Some(Some(kind)) => {
                    self.inside = Some(kind);
                    looked = at + 2;
                }
                // ESC alone could also be a key that is echoed: it must not wait for long. It comes
                // with the next byte, which for a sequence is there at once.
                None => {
                    self.held = all.split_off(at);
                    break;
                }
                Some(None) if ASKS.starts_with(&all[at..]) => {
                    self.held = all.split_off(at);
                    break;
                }
                Some(None) => {
                    plain.push(0x1b);
                    at += 1;
                }
            }
        }
        if !plain.is_empty() {
            pieces.push(Piece::Plain(plain));
        }
        pieces
    }

    /// One that is complete, without its end.
    fn read(&mut self, kind: Kind, bytes: &[u8], plain: &mut Vec<u8>, pieces: &mut Vec<Piece>) {
        match kind {
            Kind::Iterm => self.iterm(bytes, plain),
            Kind::Sixel => {
                let start = bytes.iter().position(|byte| *byte == b'q').map_or(bytes.len(), |at| at + 1);
                let picture = sixel(&bytes[start..]).and_then(|picture| self.store_raw(picture));
                if let Some(stored) = picture {
                    let (columns, rows) = self.cells(&stored, None, None);
                    mark(plain, &stored.id, columns, rows);
                    plain.extend(std::iter::repeat_n(b'\n', rows));
                }
            }
            Kind::Kitty => self.kitty(&bytes[3..], plain, pieces),
        }
    }

    fn cells(&self, picture: &Stored, columns: Option<usize>, rows: Option<usize>) -> (usize, usize) {
        let (cell_w, cell_h) = (f64::from(self.cell.0.max(1)), f64::from(self.cell.1.max(1)));
        let (w, h) = (f64::from(picture.width.max(1)), f64::from(picture.height.max(1)));
        let most = |n: f64| (n.ceil() as usize).clamp(1, 1000);
        match (columns, rows) {
            (Some(columns), Some(rows)) => (columns.clamp(1, 1000), rows.clamp(1, 1000)),
            (Some(columns), None) => (columns.clamp(1, 1000), most(columns as f64 * cell_w * h / w / cell_h - 0.01)),
            (None, Some(rows)) => (most(rows as f64 * cell_h * w / h / cell_w - 0.01), rows.clamp(1, 1000)),
            (None, None) => (most(w / cell_w), most(h / cell_h)),
        }
    }

    /// `File=name=..;width=..;height=..;inline=1:DATA`
    fn iterm(&mut self, bytes: &[u8], plain: &mut Vec<u8>) {
        // Others of this number are about marks, titles and the like, and go on as they came.
        let Some(rest) = bytes.strip_prefix(b"\x1b]1337;File=") else {
            plain.extend_from_slice(bytes);
            return plain.push(7);
        };
        let Some(colon) = rest.iter().position(|byte| *byte == b':') else { return };
        let about = String::from_utf8_lossy(&rest[..colon]).into_owned();
        let about = |key: &str| about.split(';').filter_map(|one| one.split_once('=')).find(|(k, _)| *k == key);
        // Without it, it would be a file to save, which nobody asked for.
        if about("inline").is_none_or(|(_, inline)| inline != "1") {
            return;
        }
        let Some(stored) = decode(&rest[colon + 1..]).and_then(|data| self.store(data)) else { return };
        let side = |key: &str, cell: u16| {
            let (_, given) = about(key)?;
            if let Some(pixels) = given.strip_suffix("px") {
                let cells = pixels.parse::<f64>().ok()? / f64::from(cell.max(1));
                return Some(cells.ceil().max(1.) as usize);
            }
            // A share of the window, and `auto`, are up to its own size.
            given.parse().ok()
        };
        let (columns, rows) = self.cells(&stored, side("width", self.cell.0), side("height", self.cell.1));
        mark(plain, &stored.id, columns, rows);
        plain.extend(std::iter::repeat_n(b'\n', rows - 1));
        plain.extend(format!("\x1b[{columns}C").bytes());
    }

    /// `key=value,key=value;DATA`
    fn kitty(&mut self, bytes: &[u8], plain: &mut Vec<u8>, pieces: &mut Vec<Piece>) {
        let at = bytes.iter().position(|byte| *byte == b';').unwrap_or(bytes.len());
        let about: HashMap<char, String> = String::from_utf8_lossy(&bytes[..at])
            .split(',')
            .filter_map(|one| Some((one.chars().next()?, one.split_once('=')?.1.to_owned())))
            .collect();
        let data = bytes.get(at + 1..).unwrap_or_default();
        let goes_on = about.get(&'m').is_some_and(|more| more == "1");
        let mut coming = match self.coming.take() {
            // Only the first part says what it is.
            Some(coming) if !about.contains_key(&'a') && !about.contains_key(&'f') => coming,
            _ => Coming { about, data: Vec::new() },
        };
        if coming.data.len() + data.len() <= LARGEST {
            coming.data.extend_from_slice(data);
        }
        if goes_on {
            self.coming = Some(coming);
            return;
        }
        let about = |key: char| coming.about.get(&key).map(String::as_str);
        let number = |key: char| about(key).and_then(|value| value.parse::<u32>().ok());
        let (action, id) = (about('a').unwrap_or("t"), number('i').unwrap_or(0));
        let quiet = number('q').unwrap_or(0);
        let mut answer = |said: Result<(), &str>, plain: &mut Vec<u8>| {
            let wants = if said.is_ok() { quiet == 0 } else { quiet < 2 };
            if wants && id > 0 {
                let said = said.map_or_else(str::to_owned, |()| "OK".to_owned());
                say(plain, pieces, format!("\x1b_Gi={id};{said}\x1b\\"));
            }
        };
        match action {
            "d" => {
                let which = about('d').unwrap_or("a");
                let gone = self.known.get(&id).map(|stored| stored.id.clone());
                match which.to_ascii_lowercase().as_str() {
                    "i" => gone.iter().for_each(|gone| unmark(plain, gone)),
                    _ => unmark(plain, ""),
                }
            }
            "q" | "t" | "T" | "p" => {
                // Other ways than along with it would let what is printed read files.
                if action != "p" && about('t').is_some_and(|way| way != "d") {
                    return answer(Err("ENOTSUP:only direct transmission"), plain);
                }
                if action != "p" {
                    let data = decode(&coming.data).and_then(|data| match about('o') {
                        Some("z") => inflate(&data),
                        _ => Some(data),
                    });
                    if action == "q" {
                        let known = matches!(about('f'), None | Some("24" | "32" | "100"));
                        return answer(if known { Ok(()) } else { Err("EINVAL:unknown format") }, plain);
                    }
                    let stored = data.and_then(|data| match about('f').unwrap_or("32") {
                        "100" => self.store(data),
                        bits => self.store_raw(raw(data, number('s')?, number('v')?, bits == "24")?),
                    });
                    let Some(stored) = stored else { return answer(Err("EBADDATA:not a picture"), plain) };
                    // The same number is another picture now.
                    if let Some(before) = self.known.insert(id, stored).filter(|_| id > 0) {
                        unmark(plain, &before.id);
                    }
                }
                let Some(stored) = self.known.get(&id).cloned() else {
                    return answer(Err("ENOENT:no such picture"), plain);
                };
                // Those that are placed by letters of their own are not shown.
                if action != "t" && about('U') != Some("1") {
                    let part = ['x', 'y', 'w', 'h'].map(|key| number(key).filter(|n| *n > 0));
                    let stored = match part {
                        [None, None, None, None] => stored,
                        [x, y, w, h] => match self.cut(&stored, x.unwrap_or(0), y.unwrap_or(0), w, h) {
                            Some(cut) => cut,
                            None => return answer(Err("EINVAL:nothing there"), plain),
                        },
                    };
                    let given = |key| number(key).filter(|n| *n > 0).map(|n| n as usize);
                    let (columns, rows) = self.cells(&stored, given('c'), given('r'));
                    mark(plain, &stored.id, columns, rows);
                    if number('C') != Some(1) {
                        plain.extend(std::iter::repeat_n(b'\n', rows - 1));
                        plain.extend(format!("\x1b[{columns}C").bytes());
                    }
                }
                answer(Ok(()), plain);
            }
            _ => {}
        }
    }

    /// Keeps one as it came, if it is a picture.
    fn store(&mut self, data: Vec<u8>) -> Option<Stored> {
        let reader = ImageReader::new(Cursor::new(&data)).with_guessed_format().ok()?;
        let format = reader.format()?;
        let (width, height) = reader.into_dimensions().ok()?;
        if width == 0 || height == 0 || width > SIDE || height > SIDE {
            return None;
        }
        // What every app can show.
        let data = match format {
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP => data,
            _ => png(&image::load_from_memory(&data).ok()?.into_rgba8())?,
        };
        let id = uuid::Uuid::new_v4().simple().to_string();
        crate::config::private_folder(&self.folder).ok()?;
        crate::config::write_private(&self.folder.join(&id), &data).ok()?;
        self.ids.push(id.clone());
        while self.ids.len() > MOST {
            std::fs::remove_file(self.folder.join(self.ids.remove(0))).ok();
        }
        Some(Stored { id, width, height })
    }

    fn store_raw(&mut self, picture: RgbaImage) -> Option<Stored> {
        self.store(png(&picture)?)
    }

    fn cut(&mut self, from: &Stored, x: u32, y: u32, w: Option<u32>, h: Option<u32>) -> Option<Stored> {
        let data = std::fs::read(self.folder.join(&from.id)).ok()?;
        let (w, h) = (w.unwrap_or(from.width), h.unwrap_or(from.height));
        if x >= from.width || y >= from.height {
            return None;
        }
        let (w, h) = (w.min(from.width - x), h.min(from.height - y));
        self.store_raw(image::load_from_memory(&data).ok()?.crop_imm(x, y, w, h).into_rgba8())
    }
}

/// Says something to the program, after what was printed before it.
fn say(plain: &mut Vec<u8>, pieces: &mut Vec<Piece>, answer: String) {
    if !plain.is_empty() {
        pieces.push(Piece::Plain(std::mem::take(plain)));
    }
    pieces.push(Piece::Answer(answer));
}

/// What apps find a picture by. `tive-core` reads it.
fn mark(plain: &mut Vec<u8>, id: &str, columns: usize, rows: usize) {
    plain.extend(format!("\x1b]5113;picture;{id};{columns};{rows}\x07").bytes());
}

/// Takes one away, or without an id all in sight.
fn unmark(plain: &mut Vec<u8>, id: &str) {
    plain.extend(format!("\x1b]5113;gone;{id}\x07").bytes());
}

fn decode(data: &[u8]) -> Option<Vec<u8>> {
    // Some break it into lines, and some leave out its end.
    let data: Vec<u8> = data.iter().copied().filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=').collect();
    base64::engine::general_purpose::STANDARD_NO_PAD.decode(&data).or_else(|_| BASE64_STANDARD.decode(&data)).ok()
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    flate2::read::ZlibDecoder::new(data).take(LARGEST as u64 * 4).read_to_end(&mut all).ok()?;
    Some(all)
}

fn raw(data: Vec<u8>, width: u32, height: u32, is_rgb: bool) -> Option<RgbaImage> {
    if width > SIDE || height > SIDE {
        return None;
    }
    let data = match is_rgb {
        true => data.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        false => data,
    };
    RgbaImage::from_raw(width, height, data)
}

fn png(picture: &RgbaImage) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let mut out = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive);
    picture.write_with_encoder(encoder).ok()?;
    Some(out)
}

/// Six rows at a time, one color after the other.
fn sixel(data: &[u8]) -> Option<RgbaImage> {
    let mut colors: HashMap<u32, [u8; 4]> = HashMap::new();
    // The first ones, as a VT340 had them.
    let usual = [
        [0, 0, 0],
        [51, 51, 204],
        [204, 33, 33],
        [51, 204, 51],
        [204, 51, 204],
        [51, 204, 204],
        [204, 204, 51],
        [135, 135, 135],
        [66, 66, 66],
        [84, 84, 153],
        [153, 66, 66],
        [84, 153, 84],
        [153, 84, 153],
        [84, 153, 153],
        [153, 153, 84],
        [204, 204, 204],
    ];
    colors.extend((0..).zip(usual).map(|(ix, [r, g, b])| (ix, [r, g, b, 255])));
    let mut rows: Vec<Vec<[u8; 4]>> = Vec::new();
    let (mut x, mut y, mut color, mut widest, mut tall) = (0usize, 0usize, [0, 0, 0, 255], 0usize, 0usize);
    let mut at = 0;
    let numbers = |at: &mut usize| {
        let start = *at;
        while data.get(*at).is_some_and(|byte| byte.is_ascii_digit() || *byte == b';') {
            *at += 1;
        }
        let text = std::str::from_utf8(&data[start..*at]).unwrap_or_default();
        text.split(';').map(|n| n.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()
    };
    let mut times = 1usize;
    while let Some(byte) = data.get(at).copied() {
        at += 1;
        match byte {
            b'"' => {
                let given = numbers(&mut at);
                if let [_, _, w, h, ..] = given[..] {
                    (widest, tall) = (w.min(SIDE) as usize, h.min(SIDE) as usize);
                }
            }
            b'#' => {
                let given = numbers(&mut at);
                let part = |n: u32| (n.min(100) * 255 / 100) as u8;
                match given[..] {
                    [which, 2, r, g, b, ..] => drop(colors.insert(which, [part(r), part(g), part(b), 255])),
                    [which, 1, h, l, s, ..] => drop(colors.insert(which, from_hue(h, l, s))),
                    _ => {}
                }
                color = colors.get(&given[0]).copied().unwrap_or([0, 0, 0, 255]);
            }
            b'!' => times = numbers(&mut at)[0].clamp(1, SIDE) as usize,
            b'$' => x = 0,
            b'-' => (x, y) = (0, y + 6),
            b'?'..=b'~' => {
                let bits = byte - b'?';
                let end = (x + times).min(SIDE as usize);
                if y + 6 > SIDE as usize {
                    break;
                }
                for bit in (0..6).filter(|bit| bits & (1 << bit) != 0) {
                    let row = y + bit;
                    if rows.len() <= row {
                        rows.resize(row + 1, Vec::new());
                    }
                    if rows[row].len() < end {
                        rows[row].resize(end, [0; 4]);
                    }
                    rows[row][x.min(end)..end].fill(color);
                }
                (x, times) = (end, 1);
                widest = widest.max(end);
            }
            _ => {}
        }
    }
    let height = rows.len().max(tall);
    if widest == 0 || height == 0 {
        return None;
    }
    let mut picture = RgbaImage::new(widest as u32, height as u32);
    for (y, row) in rows.iter().enumerate() {
        for (x, color) in row.iter().enumerate() {
            picture.put_pixel(x as u32, y as u32, image::Rgba(*color));
        }
    }
    Some(picture)
}

/// Hue, lightness and saturation as Sixel has them, where blue is at 0.
fn from_hue(hue: u32, light: u32, full: u32) -> [u8; 4] {
    let (h, l, s) =
        (f64::from((hue + 240) % 360) / 60., f64::from(light.min(100)) / 100., f64::from(full.min(100)) / 100.);
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - (h % 2. - 1.).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    let part = |n: f64| ((n + l - c / 2.) * 255.).round() as u8;
    [part(r), part(g), part(b), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures() -> Pictures {
        Pictures::new(std::env::temp_dir().join(format!("tive-pictures-{}", uuid::Uuid::new_v4())))
    }

    fn a_png(width: u32, height: u32) -> String {
        BASE64_STANDARD.encode(png(&RgbaImage::from_pixel(width, height, image::Rgba([200, 0, 0, 255]))).unwrap())
    }

    /// What is shown, with ids of pictures as `ID`, and what is answered.
    fn told(pictures: &mut Pictures, pieces: Vec<Piece>) -> (String, String) {
        let (mut shown, mut said) = (Vec::new(), String::new());
        for piece in pieces {
            match piece {
                Piece::Plain(bytes) => shown.extend(bytes),
                Piece::Answer(answer) => said += &answer,
            }
        }
        let mut shown = String::from_utf8(shown).unwrap();
        for id in &pictures.ids {
            shown = shown.replace(id, "ID");
        }
        (shown, said)
    }

    fn take(pictures: &mut Pictures, text: &str) -> (String, String) {
        let pieces = pictures.take(text.as_bytes());
        told(pictures, pieces)
    }

    #[test]
    fn what_has_no_picture_stays_as_it_is() {
        let mut p = pictures();
        for text in ["plain", "\x1b[31mred\x1b[0m", "\x1b]2;title\x07", "\x1bPtmux;x\x1b\\", "\x1b]1337;SetMark\x07"] {
            assert_eq!(take(&mut p, text), (text.to_owned(), String::new()));
            let pieces = text.bytes().flat_map(|byte| p.take(&[byte])).collect();
            assert_eq!(told(&mut p, pieces).0, text, "also byte by byte");
        }
    }

    #[test]
    fn a_picture_of_iterm_is_a_mark_and_a_file() {
        let mut p = pictures();
        let text = format!("a\x1b]1337;File=inline=1;width=4:{}\x07b", a_png(40, 40));
        let shown = "a\x1b]5113;picture;ID;4;2\x07\n\x1b[4Cb";
        assert_eq!(take(&mut p, &text).0, shown);
        let pieces = text.as_bytes().chunks(7).flat_map(|part| p.take(part)).collect();
        assert_eq!(told(&mut p, pieces).0, shown, "also in pieces");
        assert!(image::open(p.folder.join(&p.ids[0])).is_err(), "it has no name that says what it is");
        assert!(image::load_from_memory(&std::fs::read(p.folder.join(&p.ids[0])).unwrap()).is_ok());
        assert_eq!(take(&mut p, &format!("\x1b]1337;File=name=x:{}\x07", a_png(9, 9))).0, "", "a file to save");
        assert_eq!(take(&mut p, "\x1b]1337;File=inline=1:bm90IG9uZQ==\x07-").0, "-");
        std::fs::remove_dir_all(&p.folder).ok();
    }

    #[test]
    fn kitty_gets_its_answers_and_its_parts_are_put_together() {
        let mut p = pictures();
        let asked = take(&mut p, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[16t");
        assert_eq!(asked, (String::new(), "\x1b_Gi=31;OK\x1b\\\x1b[6;20;10t".into()));
        assert!(take(&mut p, "\x1b_Gi=3,a=T,t=f,f=100;L2V0Yw==\x1b\\").1.contains("ENOTSUP"), "no files");
        let data = BASE64_STANDARD.encode([255, 0, 0].repeat(20 * 20));
        let (one, two) = data.split_at(800);
        let text = format!("\x1b_Ga=T,f=24,s=20,v=20,i=5,m=1;{one}\x1b\\\x1b_Gm=0;{two}\x1b\\");
        assert_eq!(take(&mut p, &text), ("\x1b]5113;picture;ID;2;1\x07\x1b[2C".into(), "\x1b_Gi=5;OK\x1b\\".into()));
        // Again, larger, and without the cursor moving; then only a part of it.
        let again = take(&mut p, "\x1b_Ga=p,i=5,c=6,C=1,q=2\x1b\\");
        assert_eq!(again, ("\x1b]5113;picture;ID;6;3\x07".into(), String::new()));
        assert_eq!(take(&mut p, "\x1b_Ga=p,i=5,w=10,h=20,C=1,q=1\x1b\\").0, "\x1b]5113;picture;ID;1;1\x07");
        assert_eq!(take(&mut p, "\x1b_Ga=d,d=i,i=5\x1b\\").0, "\x1b]5113;gone;ID\x07");
        assert_eq!(take(&mut p, "\x1b_Ga=d\x1b\\").0, "\x1b]5113;gone;\x07");
        assert!(take(&mut p, "\x1b_Ga=p,i=77\x1b\\").1.contains("ENOENT"));
        std::fs::remove_dir_all(&p.folder).ok();
    }

    #[test]
    fn sixel_is_drawn() {
        let picture = sixel(b"\"1;1;4;6#1;2;100;0;0!3~$#2;2;0;100;0???@-").unwrap();
        assert_eq!(picture.dimensions(), (4, 6));
        assert_eq!((picture.get_pixel(0, 5).0, picture.get_pixel(3, 0).0), ([255, 0, 0, 255], [0, 255, 0, 255]));
        assert_eq!(picture.get_pixel(3, 1).0[3], 0, "and seen through elsewhere");
        assert_eq!((from_hue(0, 50, 100), from_hue(120, 50, 100)), ([0, 0, 255, 255], [255, 0, 0, 255]));
        let mut p = pictures();
        assert_eq!(take(&mut p, "\x1bP0;1q#1~~~\x1b\\x").0, "\x1b]5113;picture;ID;1;1\x07\nx");
        std::fs::remove_dir_all(&p.folder).ok();
    }
}
