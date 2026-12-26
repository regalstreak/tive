//! Tables of any size: where each row starts is noted once, and rows are read when someone looks.

use std::collections::HashMap;
use std::ops::Deref;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

use super::plain;

/// Rows that tell what a column is like.
const SAMPLE: usize = 200;
const MOST_COLUMNS: usize = 300;
/// Of one cell, in letters. More is in the row by itself.
const LONGEST_CELL: usize = 300;

/// A file as it is on the disk, or something made from one.
pub enum Bytes {
    Map(memmap2::Mmap),
    Own(Vec<u8>),
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Map(map) => map,
            Bytes::Own(bytes) => bytes,
        }
    }
}

impl Bytes {
    pub fn of(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() == 0 {
            return Ok(Bytes::Own(Vec::new()));
        }
        // SAFETY: Only read. If someone else shortens the file meanwhile, this process ends and
        // no other does, which is why it is one of its own.
        Ok(Bytes::Map(unsafe { memmap2::Mmap::map(&file)? }))
    }

    /// Spreadsheets like to write two bytes for each letter.
    fn as_utf8(self) -> Self {
        let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|pair| read([pair[0], pair[1]])).collect();
            Bytes::Own(String::from_utf16_lossy(&units).into_bytes())
        };
        match self.get(..3) {
            Some([0xff, 0xfe, _]) => wide(&self, u16::from_le_bytes),
            Some([0xfe, 0xff, _]) => wide(&self, u16::from_be_bytes),
            Some([0xef, 0xbb, 0xbf]) => Bytes::Own(self[3..].to_vec()),
            _ => self,
        }
    }
}

enum Source {
    /// Where each row starts, and one more for the end.
    Separated {
        bytes: Bytes,
        starts: Vec<u64>,
        separator: u8,
    },
    /// An object on every line.
    Lines {
        bytes: Bytes,
        starts: Vec<u64>,
        keys: Vec<String>,
    },
    Rows(Vec<Vec<String>>),
}

struct Column {
    name: String,
    width: usize,
    is_number: bool,
}

pub struct Table {
    source: Source,
    columns: Vec<Column>,
    /// The first row has the names.
    has_head: bool,
    /// The rows that are shown, in order; none if that is all of them as they are.
    order: Option<Vec<u32>>,
    filter: String,
    sort: Option<(usize, bool)>,
    pub version: u64,
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    let bare: String = text.chars().filter(|c| !matches!(c, ',' | '$' | '€' | '£' | '₹' | '%' | ' ' | '_')).collect();
    // `infinity` and `nan` are names as well.
    let is_plain = bare.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'));
    bare.parse().ok().filter(|_| is_plain)
}

/// Where rows start. A line break in quotes is part of a cell.
fn starts(bytes: &[u8], quoted: bool) -> Vec<u64> {
    let mut starts = vec![0];
    let mut inside = false;
    for (ix, byte) in bytes.iter().enumerate() {
        match byte {
            b'"' if quoted => inside = !inside,
            b'\n' if !inside => starts.push(ix as u64 + 1),
            _ => {}
        }
    }
    if starts.last() != Some(&(bytes.len() as u64)) {
        starts.push(bytes.len() as u64);
    }
    starts
}

fn separator(bytes: &[u8], name: &str) -> u8 {
    if name.ends_with(".tsv") || name.ends_with(".tab") {
        return b'\t';
    }
    let lines: Vec<_> = bytes[..bytes.len().min(64 << 10)]
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .take(20)
        .collect();
    let score = |separator: u8| {
        let counts: Vec<_> = lines.iter().map(|line| line.iter().filter(|byte| **byte == separator).count()).collect();
        let first = counts.first().copied().unwrap_or(0);
        // As many on every line is what tells it.
        (counts.iter().filter(|count| **count == first && first > 0).count(), first)
    };
    [b',', b';', b'\t', b'|'].into_iter().rev().max_by_key(|separator| score(*separator)).unwrap_or(b',')
}

fn cells(row: &[u8], separator: u8) -> Vec<String> {
    let row = row.strip_suffix(b"\n").unwrap_or(row);
    let row = row.strip_suffix(b"\r").unwrap_or(row);
    let (mut cells, mut cell, mut inside, mut at) = (Vec::new(), Vec::new(), false, 0);
    while at < row.len() {
        match row[at] {
            b'"' if inside && row.get(at + 1) == Some(&b'"') => {
                cell.push(b'"');
                at += 1;
            }
            b'"' if inside || cell.is_empty() => inside = !inside,
            byte if byte == separator && !inside => cells.push(std::mem::take(&mut cell)),
            byte => cell.push(byte),
        }
        at += 1;
    }
    cells.push(cell);
    cells.into_iter().map(|cell| String::from_utf8_lossy(&cell).into_owned()).collect()
}

/// A value in a cell.
fn brief(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `A`, `B`, ... `AA`
fn letters(mut number: usize) -> String {
    let mut name = String::new();
    loop {
        name.insert(0, char::from(b'A' + (number % 26) as u8));
        if number < 26 {
            return name;
        }
        number = number / 26 - 1;
    }
}

impl Table {
    pub fn separated(bytes: Bytes, name: &str) -> Result<Self> {
        let bytes = bytes.as_utf8();
        let separator = separator(&bytes, &name.to_lowercase());
        let starts = starts(&bytes, true);
        ensure!(starts.len() < u32::MAX as usize, "there are too many rows in it");
        Ok(Self::of(Source::Separated { bytes, starts, separator }))
    }

    pub fn lines(bytes: Bytes) -> Result<Self> {
        let bytes = bytes.as_utf8();
        let starts = starts(&bytes, false);
        let mut keys: Vec<String> = Vec::new();
        for row in starts.windows(2).take(SAMPLE) {
            let line = &bytes[row[0] as usize..row[1] as usize];
            if let Ok(Value::Object(object)) = serde_json::from_slice(line) {
                keys.extend(object.keys().filter(|key| !keys.contains(key)).cloned().collect::<Vec<_>>());
            }
        }
        ensure!(!keys.is_empty(), "there are no objects on its lines");
        Ok(Self::of(Source::Lines { bytes, starts, keys }))
    }

    /// If it is a list of objects that are alike.
    pub fn objects(value: &Value) -> Option<Self> {
        let list = value.as_array().filter(|list| !list.is_empty() && list.iter().all(Value::is_object))?;
        let mut keys: Vec<&String> = Vec::new();
        for object in list.iter().take(SAMPLE).filter_map(Value::as_object) {
            for key in object.keys() {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        let head = keys.iter().map(|key| (*key).clone()).collect();
        let rows = list.iter().map(|object| keys.iter().map(|key| brief(&object[key.as_str()])).collect());
        let mut table = Self::of(Source::Rows(std::iter::once(head).chain(rows).collect()));
        table.has_head = true;
        table.measure();
        Some(table)
    }

    pub fn rows_of(rows: Vec<Vec<String>>) -> Self {
        Self::of(Source::Rows(rows))
    }

    fn of(source: Source) -> Self {
        let mut table = Self {
            source,
            columns: Vec::new(),
            has_head: false,
            order: None,
            filter: String::new(),
            sort: None,
            version: 1,
        };
        let first = table.raw(0);
        let is_name = |cell: &String| !cell.trim().is_empty() && number(cell).is_none();
        table.has_head = !matches!(table.source, Source::Lines { .. })
            && table.whole() > 1
            && !first.is_empty()
            && first.iter().all(is_name);
        table.measure();
        table
    }

    /// Names, widths and what the columns hold, by the first rows.
    fn measure(&mut self) {
        let sample: Vec<_> = (0..self.whole().min(SAMPLE)).map(|ix| self.row(ix)).collect();
        let count =
            sample.iter().map(Vec::len).max().unwrap_or(0).max(if self.has_head { self.raw(0).len() } else { 0 });
        let names = match &self.source {
            Source::Lines { keys, .. } => keys.clone(),
            _ if self.has_head => self.raw(0),
            _ => Vec::new(),
        };
        let count = count.max(names.len()).min(MOST_COLUMNS);
        self.columns = (0..count)
            .map(|ix| {
                let cells = sample.iter().filter_map(|row| row.get(ix)).filter(|cell| !cell.trim().is_empty());
                let (mut widest, mut seen, mut numbers) = (0, 0, 0);
                for cell in cells {
                    widest = widest.max(cell.chars().take(60).count());
                    seen += 1;
                    numbers += usize::from(number(cell).is_some());
                }
                let name = names.get(ix).map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
                let name = name.unwrap_or_else(|| letters(ix));
                Column {
                    width: widest.max(name.chars().count() + 2).clamp(4, 36),
                    name,
                    is_number: seen > 0 && numbers * 10 >= seen * 9,
                }
            })
            .collect();
    }

    /// How many there are, shown or not.
    pub fn whole(&self) -> usize {
        let rows = match &self.source {
            Source::Separated { starts, .. } | Source::Lines { starts, .. } => starts.len() - 1,
            Source::Rows(rows) => rows.len(),
        };
        rows.saturating_sub(usize::from(self.has_head))
    }

    pub fn count(&self) -> usize {
        self.order.as_ref().map_or_else(|| self.whole(), Vec::len)
    }

    pub fn width(&self) -> usize {
        self.columns.len()
    }

    /// With the names, if they are in a row.
    fn raw(&self, ix: usize) -> Vec<String> {
        match &self.source {
            Source::Rows(rows) => rows.get(ix).cloned().unwrap_or_default(),
            Source::Separated { separator, .. } => cells(self.bytes(ix), *separator),
            Source::Lines { keys, .. } => {
                let object: Value = serde_json::from_slice(self.bytes(ix)).unwrap_or_default();
                keys.iter().map(|key| brief(&object[key.as_str()])).collect()
            }
        }
    }

    fn bytes(&self, ix: usize) -> &[u8] {
        match &self.source {
            Source::Separated { bytes, starts, .. } | Source::Lines { bytes, starts, .. } => {
                let (Some(from), Some(to)) = (starts.get(ix), starts.get(ix + 1)) else { return &[] };
                &bytes[*from as usize..*to as usize]
            }
            Source::Rows(_) => &[],
        }
    }

    fn row(&self, ix: usize) -> Vec<String> {
        self.raw(ix + usize::from(self.has_head))
    }

    /// Of those shown: its number in the file, from 0, and what is in it.
    pub fn shown(&self, ix: usize) -> Option<(usize, Vec<String>)> {
        let at = match &self.order {
            Some(order) => *order.get(ix)? as usize,
            None => Some(ix).filter(|ix| *ix < self.whole())?,
        };
        Some((at, self.row(at)))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|column| &*column.name)
    }

    /// A row by its number in the file, with the names of the columns.
    pub fn facts(&self, ix: usize) -> Vec<(String, String)> {
        let row = self.row(ix);
        self.columns
            .iter()
            .zip(row.into_iter().chain(std::iter::repeat(String::new())))
            .map(|(column, cell)| (column.name.clone(), cell))
            .collect()
    }

    pub fn filter(&mut self, filter: &str) {
        if self.filter != filter {
            filter.clone_into(&mut self.filter);
            self.arrange();
        }
    }

    pub fn filtered(&self) -> &str {
        &self.filter
    }

    /// Up, then down, and then as it was.
    pub fn sort(&mut self, column: &str) {
        let Some(ix) = column.parse::<usize>().ok().filter(|ix| *ix < self.columns.len()) else { return };
        self.sort = match self.sort {
            Some((at, true)) if at == ix => Some((ix, false)),
            Some((at, false)) if at == ix => None,
            _ => Some((ix, true)),
        };
        self.arrange();
    }

    fn arrange(&mut self) {
        self.version += 1;
        if self.filter.is_empty() && self.sort.is_none() {
            self.order = None;
            return;
        }
        let wanted = self.filter.to_lowercase();
        let head = usize::from(self.has_head);
        let fits = |ix: usize| {
            if wanted.is_empty() {
                return true;
            }
            match &self.source {
                Source::Rows(rows) => rows[ix + head].iter().any(|cell| cell.to_lowercase().contains(&wanted)),
                _ => String::from_utf8_lossy(self.bytes(ix + head)).to_lowercase().contains(&wanted),
            }
        };
        let mut order: Vec<u32> = (0..self.whole()).filter(|ix| fits(*ix)).map(|ix| ix as u32).collect();
        if let Some((column, up)) = self.sort {
            let cell = |ix: u32| self.row(ix as usize).into_iter().nth(column).unwrap_or_default();
            // What is not there comes last either way.
            if self.columns[column].is_number {
                let keys: HashMap<u32, f64> = order.iter().filter_map(|ix| Some((*ix, number(&cell(*ix))?))).collect();
                order.sort_by(|a, b| match (keys.get(a), keys.get(b)) {
                    (Some(a), Some(b)) if up => a.total_cmp(b),
                    (Some(a), Some(b)) => b.total_cmp(a),
                    (a, b) => a.is_none().cmp(&b.is_none()),
                });
            } else {
                let keys: HashMap<u32, String> = order.iter().map(|ix| (*ix, cell(*ix).to_lowercase())).collect();
                order.sort_by(|a, b| {
                    let (a, b) = (&keys[a], &keys[b]);
                    a.is_empty().cmp(&b.is_empty()).then_with(|| if up { a.cmp(b) } else { b.cmp(a) })
                });
            }
        }
        self.order = Some(order);
    }

    pub fn part(&self, chosen: Option<usize>) -> Value {
        let columns = self.columns.iter().enumerate().map(|(ix, column)| {
            let sorted = self.sort.filter(|(at, _)| *at == ix).map(|(_, up)| if up { "up" } else { "down" });
            json!({"id": ix.to_string(), "title": plain(&column.name), "width": column.width, "sorted": sorted,
                "align": column.is_number.then_some("end"), "mono": column.is_number})
        });
        json!({"type": "table", "id": "rows", "grow": true, "columns": columns.collect::<Vec<_>>(), "count": self.count(),
            "version": self.version, "do": "row", "sort": "sort", "chosen": chosen,
            "empty": if self.filter.is_empty() { "There are no rows in it" } else { "No row has that in it" }})
    }

    pub fn wire(&self, from: usize, count: usize) -> Vec<Value> {
        let rows = (from..from.saturating_add(count)).map_while(|ix| self.shown(ix));
        let cut = |cell: String| match cell.char_indices().nth(LONGEST_CELL) {
            Some((at, _)) => format!("{}…", plain(&cell[..at])),
            None => plain(&cell),
        };
        rows.map(
            |(ix, row)| json!({"id": ix, "cells": row.into_iter().take(MOST_COLUMNS).map(cut).collect::<Vec<_>>()}),
        )
        .collect()
    }
}

/// The sheets of a workbook, by name.
pub fn sheets(bytes: Vec<u8>) -> Result<Vec<(String, Vec<Vec<String>>)>> {
    use calamine::Reader as _;
    let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes))
        .context("it is no workbook that can be read here")?;
    let names = book.sheet_names();
    let mut sheets = Vec::new();
    for name in names {
        let Ok(range) = book.worksheet_range(&name) else { continue };
        let cell = |cell: &calamine::Data| match cell {
            calamine::Data::DateTime(time) => {
                time.as_datetime().map_or_else(|| time.to_string(), |time| time.to_string().replace(" 00:00:00", ""))
            }
            other => other.to_string(),
        };
        sheets.push((name, range.rows().map(|row| row.iter().map(cell).collect()).collect()));
    }
    ensure!(!sheets.is_empty(), "there is no sheet in it");
    Ok(sheets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Table {
        Table::separated(Bytes::Own(text.as_bytes().to_vec()), "a.csv").unwrap()
    }

    fn column(table: &Table, ix: usize) -> Vec<String> {
        (0..table.count()).map(|row| table.shown(row).unwrap().1[ix].clone()).collect()
    }

    #[test]
    fn tables_are_read_as_people_write_them() {
        let one = table("city,people\r\n\"San Jose, CA\",1000\r\n\"with \"\"quotes\"\"\nand lines\",20\r\nDelhi,\r\n");
        assert_eq!((one.whole(), one.names().collect::<Vec<_>>()), (3, vec!["city", "people"]));
        assert_eq!(one.shown(0).unwrap().1, ["San Jose, CA", "1000"]);
        assert_eq!(one.shown(1).unwrap().1, ["with \"quotes\"\nand lines", "20"]);
        // Without names, and with what others put between.
        let two = table("1;2,5\n3;4,5\n");
        assert_eq!((two.whole(), two.names().collect::<Vec<_>>()), (2, vec!["A", "B"]));
        assert_eq!(letters(27), "AB");
        assert_eq!(table("").whole(), 0);
        let wide: Vec<u8> =
            [0xff, 0xfe].into_iter().chain("a\tb\n1\t2\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(Table::separated(Bytes::Own(wide), "x.csv").unwrap().shown(0).unwrap().1, ["1", "2"]);
    }

    #[test]
    fn rows_are_sorted_and_found() {
        let mut table = table("name,size\nb,10\na,9\nC,\nd,\"1,200\"\n");
        table.sort("1");
        assert_eq!(column(&table, 1), ["9", "10", "1,200", ""]);
        table.sort("1");
        assert_eq!(column(&table, 1), ["1,200", "10", "9", ""]);
        table.sort("0");
        assert_eq!(column(&table, 0), ["a", "b", "C", "d"]);
        table.filter("C");
        assert_eq!((table.count(), table.shown(0).unwrap().0), (1, 2));
        table.filter("");
        (table.sort("0"), table.sort("0"));
        assert_eq!(column(&table, 0), ["b", "a", "C", "d"]);
        assert_eq!(table.wire(3, 10), [json!({"id": 3, "cells": ["d", "1,200"]})]);
    }

    #[test]
    fn a_large_one_is_quick() {
        let mut text = String::from("id,time,user\n");
        (0..150_000).for_each(|ix| text.push_str(&format!("{ix},2026-12-01T09:{:02}:12,user {}\n", ix % 60, ix % 977)));
        let started = std::time::Instant::now();
        let mut table = table(&text);
        assert_eq!((table.whole(), table.wire(149_990, 100).len()), (150_000, 10));
        table.filter("user 976");
        assert_eq!(table.count(), 153);
        // Generous, for a build without optimizations on a busy machine.
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }

    #[test]
    fn objects_are_rows_too() {
        let lines = Table::lines(Bytes::Own(b"{\"a\":1,\"b\":\"x\"}\n{\"b\":\"y\",\"c\":[1]}\n".to_vec())).unwrap();
        assert_eq!(
            (lines.names().collect::<Vec<_>>(), lines.shown(1).unwrap().1),
            (vec!["a", "b", "c"], vec![String::new(), "y".into(), "[1]".into()])
        );
        let list = Table::objects(&json!([{"a": 1}, {"a": 2, "b": null}])).unwrap();
        assert_eq!((list.whole(), list.shown(1).unwrap().1), (2, vec!["2".into(), String::new()]));
        assert!(Table::objects(&json!([1, 2])).is_none());
    }
}
