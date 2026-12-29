//! A chart, worked out once for every app: where lines, bars and slices are, what stands
//! beside them, and what there is to read at each place. Everything lies between 0 and 1, from
//! the left and from the top; apps only paint it.

use std::ops::RangeInclusive;

use serde::Serialize;
use serde_json::Value;

/// More points than a screen has room for are left out, but never the highest and the lowest.
const MOST: usize = 800;
const TINTS: [&str; 6] = ["accent", "green", "orange", "purple", "red", "yellow"];
const NAMES_BELOW: usize = 6;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Chart {
    /// Without a scale, names or anything to point at: a small one in a row of words.
    pub is_plain: bool,
    pub shapes: Vec<Shape>,
    pub legend: Vec<Key>,
    /// Lines across, from the top to the bottom, and what stands beside each.
    pub scale: Vec<(f32, String)>,
    /// What stands below: where its middle is, and the words.
    pub below: Vec<(f32, String)>,
    pub marks: Vec<Mark>,
    pub stops: Vec<Stop>,
    /// What all slices come to, for the middle of the ring.
    pub total: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Shape {
    Line {
        tint: String,
        points: Vec<(f32, f32)>,
    },
    Area {
        tint: String,
        points: Vec<(f32, f32)>,
    },
    Bar {
        tint: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Dot {
        tint: String,
        x: f32,
        y: f32,
    },
    /// Of a ring, in turns from the top, as the hand of a clock goes.
    Slice {
        tint: String,
        from: f32,
        to: f32,
    },
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Key {
    pub name: String,
    pub tint: String,
    /// Only slices have one.
    pub value: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Mark {
    pub y: f32,
    pub label: String,
    pub tint: String,
}

/// A place that can be pointed at.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Stop {
    pub at: f32,
    /// Which of the values it is, for the plugin.
    pub index: usize,
    pub label: String,
    /// The tint and name of each series, its value, and where that is.
    pub says: Vec<Said>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Said {
    pub tint: String,
    pub name: String,
    pub value: String,
    pub y: f32,
}

struct Series {
    name: String,
    tint: String,
    values: Vec<Option<f64>>,
}

/// From what a plugin says about it.
pub fn chart(part: &Value) -> Chart {
    let kind = part["kind"].as_str().unwrap_or("line");
    let unit = part["unit"].as_str().unwrap_or_default();
    let all = part["series"].as_array().map(Vec::as_slice).unwrap_or_default();
    if kind == "dots" {
        return dots(part, all, unit);
    }
    let series: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(ix, one)| Series {
            name: words(&one["name"]),
            tint: tint(one, ix),
            values: one["values"].as_array().into_iter().flatten().map(number).collect(),
        })
        .collect();
    if kind == "pie" {
        return pie(&series, unit);
    }
    let labels: Vec<_> = part["labels"].as_array().into_iter().flatten().map(words).collect();
    let count = series.iter().map(|one| one.values.len()).max().unwrap_or(0);
    let is_bar = kind == "bar";
    let is_stacked = part["stacked"] == true && series.len() > 1;

    // Where each value starts and ends: on the ones below it, if they are stacked.
    let mut heaps = vec![(0., 0.); count];
    let spans: Vec<Vec<Option<(f64, f64)>>> = series
        .iter()
        .map(|one| {
            let span = |(ix, value): (usize, &Option<f64>)| {
                let value = (*value)?;
                if !is_stacked {
                    return Some((0., value));
                }
                let heap = if value < 0. { &mut heaps[ix].1 } else { &mut heaps[ix].0 };
                let from = *heap;
                *heap += value;
                Some((from, *heap))
            };
            one.values.iter().enumerate().map(span).collect()
        })
        .collect();

    let tops = spans.iter().flatten().flatten().map(|span| span.1);
    let scale = Scale::of(tops, part, true);
    let kept = if is_bar { (0..count).collect() } else { fewer(&spans, count) };
    let across = |ix: usize| match is_bar {
        true => (ix as f32 + 0.5) / count.max(1) as f32,
        false if count < 2 => 0.5,
        false => ix as f32 / (count - 1) as f32,
    };

    let mut made = Chart { is_plain: part["plain"] == true, ..Chart::default() };
    for (nth, (one, spans)) in series.iter().zip(&spans).enumerate() {
        if is_bar {
            let beside = if is_stacked { 1 } else { series.len() } as f32;
            // A few bars are not as wide as a door.
            let room = (0.24 * count as f32).clamp(0.24, 0.74) / count.max(1) as f32;
            let each = room / beside;
            for (ix, span) in spans.iter().enumerate() {
                let Some((from, to)) = span else { continue };
                let (top, bottom) = (scale.y(from.max(*to)), scale.y(from.min(*to)));
                let left = across(ix) - room / 2. + if is_stacked { 0. } else { each * nth as f32 };
                made.shapes.push(Shape::Bar { tint: one.tint.clone(), x: left, y: top, w: each, h: bottom - top });
            }
            continue;
        }
        let known = |ix: &usize| spans.get(*ix).copied().flatten().map(|span| (across(*ix), span));
        // Where a value is missing, the line has a gap.
        for run in kept.iter().map(known).collect::<Vec<_>>().split(Option::is_none) {
            let points: Vec<_> = run.iter().flatten().map(|(x, span)| (*x, scale.y(span.1))).collect();
            if kind == "area" && points.len() > 1 {
                let under = run.iter().flatten().rev().map(|(x, span)| (*x, scale.y(span.0)));
                let points = points.iter().copied().chain(under).collect();
                made.shapes.push(Shape::Area { tint: one.tint.clone(), points });
            }
            match points[..] {
                [] => {}
                [(x, y)] => made.shapes.push(Shape::Dot { tint: one.tint.clone(), x, y }),
                _ => made.shapes.push(Shape::Line { tint: one.tint.clone(), points }),
            }
        }
    }
    if made.is_plain {
        return made;
    }
    let step = labels.len().div_ceil(if is_bar { 9 } else { NAMES_BELOW }).max(1);
    let below = labels.iter().enumerate().take(count).step_by(step);
    made.below = below.filter(|(_, label)| !label.is_empty()).map(|(ix, label)| (across(ix), label.clone())).collect();
    made.legend = legend(&series);
    made.marks = marks(part, &scale);
    let stop = |ix: &usize| {
        let says = series.iter().zip(&spans).filter_map(|(one, spans)| {
            let value = one.values.get(*ix).copied().flatten()?;
            let y = scale.y(spans.get(*ix).copied().flatten()?.1);
            Some(Said { tint: one.tint.clone(), name: one.name.clone(), value: exact(value, unit), y })
        });
        Stop { at: across(*ix), index: *ix, label: labels.get(*ix).cloned().unwrap_or_default(), says: says.collect() }
    };
    made.stops = kept.iter().map(stop).filter(|stop| !stop.says.is_empty()).collect();
    made.scale = scale.lines(unit);
    made
}

/// Values are pairs: how far to the right, and how high.
fn dots(part: &Value, all: &[Value], unit: &str) -> Chart {
    let pair = |value: &Value| Some((number(&value[0])?, number(&value[1])?));
    let points = |one: &Value| one["values"].as_array().into_iter().flatten().filter_map(pair).collect::<Vec<_>>();
    let series: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(ix, one)| (Series { name: words(&one["name"]), tint: tint(one, ix), values: Vec::new() }, points(one)))
        .collect();
    let of = |which: fn(&(f64, f64)) -> f64| series.iter().flat_map(|(_, points)| points).map(which);
    let (right, high) = (Scale::of(of(|at| at.0), &Value::Null, false), Scale::of(of(|at| at.1), part, false));
    let across = |value: f64| 1. - right.y(value);
    let mut made = Chart { is_plain: part["plain"] == true, ..Chart::default() };
    for (one, points) in &series {
        for (index, (x, y)) in points.iter().take(5000).enumerate() {
            let (at, y_at, tint) = (across(*x), high.y(*y), one.tint.clone());
            made.shapes.push(Shape::Dot { tint: tint.clone(), x: at, y: y_at });
            let said = Said { tint, name: one.name.clone(), value: exact(*y, unit), y: y_at };
            made.stops.push(Stop { at, index, label: exact(*x, ""), says: vec![said] });
        }
    }
    if made.is_plain {
        made.stops.clear();
        return made;
    }
    made.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    made.legend = legend(&series.into_iter().map(|(one, _)| one).collect::<Vec<_>>());
    made.marks = marks(part, &high);
    made.scale = high.lines(unit);
    made.below = right.lines("").into_iter().rev().map(|(at, label)| (1. - at, label)).collect();
    made
}

fn pie(series: &[Series], unit: &str) -> Chart {
    let sum = |one: &Series| one.values.iter().flatten().filter(|value| **value > 0.).sum::<f64>();
    let total: f64 = series.iter().map(sum).sum();
    let mut made = Chart { total: Some(exact(total, unit)), ..Chart::default() };
    let mut from = 0.;
    for one in series {
        let value = sum(one);
        let share = if total > 0. { value / total } else { 0. };
        let to = from + share as f32;
        if share > 0. {
            made.shapes.push(Shape::Slice { tint: one.tint.clone(), from, to });
        }
        from = to;
        let value = format!("{} · {:.0}%", exact(value, unit), share * 100.);
        made.legend.push(Key { name: one.name.clone(), tint: one.tint.clone(), value });
    }
    made
}

/// What it says in words, for whoever cannot see it.
pub fn spoken(part: &Value) -> String {
    let unit = part["unit"].as_str().unwrap_or_default();
    let is_pie = part["kind"] == "pie";
    let series = part["series"].as_array().into_iter().flatten().map(|one| {
        let last = |value: &Value| if value.is_array() { number(&value[1]) } else { number(value) };
        let values: Vec<_> = one["values"].as_array().into_iter().flatten().filter_map(last).collect();
        let name = words(&one["name"]);
        let name = if name.is_empty() { name } else { format!("{name}: ") };
        let ends = values.iter().copied().fold(None, |ends: Option<(f64, f64)>, value| {
            Some(ends.map_or((value, value), |(low, high)| (low.min(value), high.max(value))))
        });
        match (values.last(), ends) {
            _ if is_pie => format!("{name}{}", exact(values.iter().sum(), unit)),
            (Some(last), Some((low, high))) if values.len() > 1 => {
                format!("{name}{}, from {} to {}", exact(*last, unit), exact(low, unit), exact(high, unit))
            }
            (Some(last), _) => format!("{name}{}", exact(*last, unit)),
            _ => format!("{name}nothing"),
        }
    });
    series.collect::<Vec<_>>().join("; ")
}

struct Scale {
    low: f64,
    high: f64,
    step: f64,
}

impl Scale {
    /// Ends at round numbers, with three to six lines. `low` and `high` of the chart go before.
    fn of(values: impl Iterator<Item = f64>, part: &Value, from_zero: bool) -> Self {
        let marks = part["marks"].as_array().into_iter().flatten().filter_map(|mark| number(&mark["value"]));
        let ends = values.chain(marks).fold(None, |ends: Option<(f64, f64)>, value| {
            Some(ends.map_or((value, value), |(low, high)| (low.min(value), high.max(value))))
        });
        let (mut low, mut high) = ends.unwrap_or((0., 1.));
        if from_zero {
            (low, high) = (low.min(0.), high.max(0.));
        }
        let (own_low, own_high) = (number(&part["low"]), number(&part["high"]));
        (low, high) = (own_low.unwrap_or(low), own_high.unwrap_or(high));
        if high <= low {
            high = low + if low == 0. { 1. } else { low.abs() };
        }
        let rough = (high - low) / 4.;
        let size = 10_f64.powf(rough.log10().floor());
        let step = [1., 2., 2.5, 5., 10.].map(|by| by * size).into_iter().find(|step| *step >= rough * 0.999);
        let step = step.unwrap_or(size * 10.);
        let low = own_low.unwrap_or_else(|| (low / step).floor() * step);
        let high = own_high.filter(|high| *high > low).unwrap_or_else(|| (high / step - 1e-9).ceil() * step);
        Self { low, high, step }
    }

    fn y(&self, value: f64) -> f32 {
        (1. - (value - self.low) / (self.high - self.low)).clamp(0., 1.) as f32
    }

    fn lines(&self, unit: &str) -> Vec<(f32, String)> {
        let count = ((self.high - self.low) / self.step + 1e-9).floor() as usize;
        let lines = (0..=count.min(10)).rev().map(|ix| self.low + self.step * ix as f64);
        lines.map(|value| (self.y(value), short(value, self.step, unit))).collect()
    }
}

fn legend(series: &[Series]) -> Vec<Key> {
    let key = |one: &Series| Key { name: one.name.clone(), tint: one.tint.clone(), value: String::new() };
    let named: Vec<_> = series.iter().filter(|one| !one.name.is_empty()).map(key).collect();
    if named.len() > 1 { named } else { Vec::new() }
}

fn marks(part: &Value, scale: &Scale) -> Vec<Mark> {
    let mark = |one: &Value| {
        let value = number(&one["value"]).filter(|value| (scale.low..=scale.high).contains(value))?;
        let tint = one["tone"].as_str().unwrap_or("muted").to_owned();
        Some(Mark { y: scale.y(value), label: words(&one["label"]), tint })
    };
    part["marks"].as_array().into_iter().flatten().filter_map(mark).collect()
}

/// Which values are drawn: in each piece the highest and the lowest of every series.
fn fewer(spans: &[Vec<Option<(f64, f64)>>], count: usize) -> Vec<usize> {
    if count <= MOST {
        return (0..count).collect();
    }
    let pieces = MOST / (2 * spans.len().max(1));
    let mut kept = vec![0, count - 1];
    for piece in 0..pieces.max(1) {
        let range: RangeInclusive<usize> =
            piece * count / pieces.max(1)..=((piece + 1) * count / pieces.max(1)).saturating_sub(1);
        for spans in spans {
            let known = || range.clone().filter_map(|ix| Some((ix, spans.get(ix).copied().flatten()?.1)));
            kept.extend(known().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(ix, _)| ix));
            kept.extend(known().min_by(|a, b| a.1.total_cmp(&b.1)).map(|(ix, _)| ix));
        }
    }
    kept.sort_unstable();
    kept.dedup();
    kept
}

fn tint(one: &Value, ix: usize) -> String {
    one["tone"].as_str().filter(|tone| !tone.is_empty()).unwrap_or(TINTS[ix % TINTS.len()]).to_owned()
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|value| value.is_finite())
}

fn words(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn with_unit(number: String, unit: &str) -> String {
    match unit {
        "" => number,
        "%" => format!("{number}%"),
        "$" | "€" | "£" => format!("{unit}{number}"),
        _ => format!("{number} {unit}"),
    }
}

/// Beside a line of the scale: no more places than it takes to tell the lines apart.
fn short(value: f64, step: f64, unit: &str) -> String {
    if value.abs() < step * 1e-6 {
        return with_unit("0".into(), unit);
    }
    let (by, name) = match value.abs().max(step) {
        size if size >= 1e9 => (1e9, "B"),
        size if size >= 1e6 => (1e6, "M"),
        size if size >= 1e4 => (1e3, "k"),
        _ => (1., ""),
    };
    let places = (0..6).find(|places| {
        let shown = step / by * 10_f64.powi(*places);
        (shown - shown.round()).abs() < 1e-6
    });
    with_unit(format!("{:.*}{name}", places.unwrap_or(2) as usize, value / by), unit)
}

/// As it is, with at most three places, for whoever points at it.
fn exact(value: f64, unit: &str) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (whole, rest) = text.split_once('.').map_or((text, None), |(whole, rest)| (whole, Some(rest)));
    let digits = whole.trim_start_matches('-');
    let mut out = String::from(if whole.starts_with('-') && text != "-0" { "-" } else { "" });
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix) % 3 == 0 && digits.len() > 4 {
            out.push('\u{202f}');
        }
        out.push(digit);
    }
    out.extend(rest.map(|rest| format!(".{rest}")));
    with_unit(out, unit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn labels(all: &[(f32, String)]) -> Vec<&str> {
        all.iter().map(|(_, label)| &**label).collect()
    }

    #[test]
    fn a_scale_has_round_numbers() {
        let of = |values: Value, more: Value| {
            let mut part = json!({"series": [{"values": values}]});
            part.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            chart(&part).scale.into_iter().map(|(_, label)| label).collect::<Vec<_>>()
        };
        assert_eq!(of(json!([3, 97]), json!({})), ["100", "75", "50", "25", "0"]);
        assert_eq!(of(json!([-4, 8]), json!({})), ["10", "5", "0", "-5"]);
        assert_eq!(of(json!([0.12, 0.31]), json!({"unit": "s"})), ["0.4 s", "0.3 s", "0.2 s", "0.1 s", "0 s"]);
        assert_eq!(of(json!([12_000, 41_000]), json!({"unit": "$"})), ["$60k", "$40k", "$20k", "$0"]);
        assert_eq!(of(json!([40]), json!({"low": 0, "high": 100, "unit": "%"})), ["100%", "75%", "50%", "25%", "0%"]);
        assert_eq!(of(json!([]), json!({})).len(), 5, "nothing yet is no mistake");
        assert_eq!(exact(1234567.5, ""), "1\u{202f}234\u{202f}567.5");
        assert_eq!(exact(-0.0001, ""), "0");
    }

    #[test]
    fn stacked_ones_stand_on_each_other() {
        let made = chart(&json!({"kind": "bar", "stacked": true, "labels": ["Mon", "Tue"],
            "series": [{"name": "In", "values": [10, 20]}, {"name": "Out", "values": [30, null], "tone": "bad"}]}));
        let bars: Vec<_> = made
            .shapes
            .iter()
            .map(|shape| match shape {
                Shape::Bar { y, h, .. } => ((y * 100.).round(), (h * 100.).round()),
                _ => panic!("only bars"),
            })
            .collect();
        assert_eq!(bars, [(75., 25.), (50., 50.), (0., 75.)]);
        assert_eq!((labels(&made.below), made.legend.len()), (vec!["Mon", "Tue"], 2));
        assert_eq!((made.stops[0].says.len(), made.stops[1].says.len()), (2, 1));
        assert_eq!((&*made.stops[0].says[1].value, &*made.stops[0].says[1].tint), ("30", "bad"));
    }

    #[test]
    fn missing_values_leave_a_gap_and_long_ones_keep_their_peaks() {
        let made = chart(&json!({"series": [{"values": [1, 2, null, 4, null, 6, 7]}]}));
        let kinds: Vec<_> = made.shapes.iter().map(|shape| matches!(shape, Shape::Line { .. })).collect();
        assert_eq!(kinds, [true, false, true], "a single one between two gaps is a dot");

        let mut values = vec![1.; 100_000];
        values[54_321] = 9.;
        let made = chart(&json!({"series": [{"values": values}]}));
        assert!(made.stops.len() <= MOST + 2 && made.stops.iter().any(|stop| stop.index == 54_321));
    }

    #[test]
    fn slices_come_to_a_whole() {
        let part = json!({"kind": "pie", "unit": "h", "series": [
            {"name": "Tests", "values": [3]}, {"name": "Code", "values": [4, 2]}, {"name": "Rest", "values": [0]}]});
        let made = chart(&part);
        assert_eq!((made.total.as_deref(), made.shapes.len()), (Some("9 h"), 2));
        assert_eq!(made.legend[1].value, "6 h · 67%");
        assert!(matches!(made.shapes[1], Shape::Slice { to, .. } if (to - 1.).abs() < 1e-6));
        assert_eq!(spoken(&part), "Tests: 3 h; Code: 6 h; Rest: 0 h");
    }

    #[test]
    fn dots_have_a_scale_both_ways() {
        let made = chart(&json!({"kind": "dots", "series": [{"values": [[10, 5], [20, 7], ["x"]]}],
            "marks": [{"value": 6, "label": "Goal"}]}));
        assert_eq!((made.shapes.len(), made.marks.len()), (2, 1));
        assert!(made.below.first().unwrap().0 < made.below.last().unwrap().0);
        assert_eq!((&*made.stops[0].label, &*made.stops[0].says[0].value), ("10", "5"));
    }
}
