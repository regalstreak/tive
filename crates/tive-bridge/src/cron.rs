//! Five-field cron, matched on wall-clock time in the schedule's own timezone:
//! "09:00 daily" stays 09:00 across a daylight-saving change.

use anyhow::{Context as _, Result, bail, ensure};
use chrono::{DateTime, Datelike as _, Duration, Timelike as _, Utc};
use chrono_tz::Tz;

const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Each field is a bit set of the values it matches.
#[derive(Clone, Debug, PartialEq)]
pub struct Cron {
    minute: u64,
    hour: u64,
    day: u64,
    month: u64,
    weekday: u64,
    /// When both are restricted, either may match (the historical crontab rule).
    day_restricted: bool,
    weekday_restricted: bool,
}

/// Turns a preset (`5m`, `2h`, `daily@09:00`, `mon@08:30`) into cron. Anything
/// with a space already is cron.
pub fn to_cron(cadence: &str) -> Result<String> {
    let raw = cadence.trim().to_lowercase();
    ensure!(!raw.is_empty(), "empty schedule cadence");
    if raw.contains(' ') {
        return Ok(raw);
    }
    if let Some(n) = raw.strip_suffix('m').and_then(|n| n.parse::<u32>().ok()) {
        ensure!((1..=59).contains(&n), "minute preset must be 1-59, use an hour preset above that");
        return Ok(format!("*/{n} * * * *"));
    }
    if let Some(n) = raw.strip_suffix('h').and_then(|n| n.parse::<u32>().ok()) {
        ensure!((1..=23).contains(&n), "hour preset must be 1-23, use daily above that");
        return Ok(format!("0 */{n} * * *"));
    }
    let preset = raw.split_once('@').and_then(|(when, time)| {
        let (hour, minute) = time.split_once(':')?;
        let (hour, minute) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
        let days = match when {
            "daily" | "everyday" => "*".to_owned(),
            "weekdays" => "1-5".to_owned(),
            day => DAYS.iter().position(|d| *d == day)?.to_string(),
        };
        Some(format!("{minute} {hour} * * {days}"))
    });
    preset.with_context(|| format!("unrecognised cadence: {cadence}"))
}

impl Cron {
    pub fn parse(spec: &str) -> Result<Self> {
        let parts: Vec<_> = spec.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = parts[..] else {
            bail!("cron needs 5 fields, got {}: {spec}", parts.len());
        };
        Ok(Self {
            minute: field(minute, "minute", 0, 59, &[])?,
            hour: field(hour, "hour", 0, 23, &[])?,
            day: field(day, "dom", 1, 31, &[])?,
            month: field(month, "month", 1, 12, &MONTHS)?,
            weekday: field(weekday, "dow", 0, 6, &DAYS)?,
            day_restricted: day != "*",
            weekday_restricted: weekday != "*",
        })
    }

    fn matches(&self, at: DateTime<Tz>) -> bool {
        let has = |set: u64, value: u32| set & (1 << value) != 0;
        let day = has(self.day, at.day());
        let weekday = has(self.weekday, at.weekday().num_days_from_sunday());
        let date = if self.day_restricted && self.weekday_restricted { day || weekday } else { day && weekday };
        has(self.minute, at.minute()) && has(self.hour, at.hour()) && has(self.month, at.month()) && date
    }

    /// The first matching minute strictly after `from`, within 400 days.
    pub fn next(&self, zone: Tz, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let start = from.with_second(0)?.with_nanosecond(0)?;
        (1..=400 * 24 * 60).map(|m| start + Duration::minutes(m)).find(|at| self.matches(at.with_timezone(&zone)))
    }
}

fn field(text: &str, name: &str, min: u32, max: u32, names: &[&str]) -> Result<u64> {
    let number = |t: &str| -> Result<u32> {
        // Months count from one, weekdays from zero.
        if let Some(ix) = names.iter().position(|n| *n == t) {
            return Ok(ix as u32 + min);
        }
        t.parse().with_context(|| format!("bad {name} value: {t}"))
    };
    let mut set = 0;
    for part in text.split(',') {
        let part = part.trim().to_lowercase();
        ensure!(!part.is_empty(), "empty {name} field");
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                (range, step.parse::<usize>().ok().filter(|s| *s > 0).with_context(|| format!("bad step in {name}"))?)
            }
            None => (&*part, 1),
        };
        let (mut low, mut high) = if range == "*" {
            (min, max)
        } else if let Some((low, high)) = range.split_once('-') {
            (number(low)?, number(high)?)
        } else {
            (number(range)?, number(range)?)
        };
        if name == "dow" && high == 7 {
            // Sunday is both 0 and 7.
            if low < 7 {
                set |= 1;
                high = 6;
            } else {
                (low, high) = (0, 0);
            }
        }
        ensure!(low >= min && high <= max && low <= high, "{name} out of range: {text}");
        set |= (low..=high).step_by(step).fold(0, |set, v| set | (1 << v));
    }
    Ok(set)
}

/// How a cron string reads in a list row.
pub fn describe(spec: &str) -> String {
    let parts: Vec<_> = spec.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = parts[..] else { return spec.to_owned() };
    let any_date = day == "*" && month == "*";
    let every = |field: &str| field.strip_prefix("*/").and_then(|n| n.parse::<u32>().ok());
    if any_date && weekday == "*" {
        if let (Some(n), "*") = (every(minute), hour) {
            return format!("every {n} min");
        }
        if let ("0", Some(n)) = (minute, every(hour)) {
            return format!("every {n} h");
        }
        if (minute, hour) == ("0", "*") {
            return "hourly".into();
        }
    }
    if let (true, Ok(h), Ok(m)) = (any_date, hour.parse::<u32>(), minute.parse::<u32>()) {
        let time = format!("{h:02}:{m:02}");
        match weekday {
            "*" => return format!("daily at {time}"),
            "1-5" => return format!("weekdays at {time}"),
            _ => {
                if let Some(name) = weekday.parse::<usize>().ok().filter(|_| weekday.len() == 1).map(|d| DAYS[d % 7]) {
                    return format!("{}{} at {time}", name[..1].to_uppercase(), &name[1..]);
                }
            }
        }
    }
    spec.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(spec: &str, zone: &str, from: &str) -> String {
        let cron = Cron::parse(&to_cron(spec).unwrap()).unwrap();
        cron.next(zone.parse().unwrap(), from.parse().unwrap()).unwrap().to_rfc3339()
    }

    #[test]
    fn stays_on_the_wall_clock_across_daylight_saving() {
        // New York moves from UTC-5 to UTC-4 on 2026-03-08.
        assert_eq!(next("daily@09:00", "America/New_York", "2026-03-07T15:00:00Z"), "2026-03-08T13:00:00+00:00");
        assert_eq!(next("daily@09:00", "America/New_York", "2026-03-06T15:00:00Z"), "2026-03-07T14:00:00+00:00");
    }

    #[test]
    fn restricting_both_date_fields_matches_either() {
        // The 1st, or any Monday; 2026-01-05 is a Monday.
        assert_eq!(next("0 0 1 * 1", "UTC", "2026-01-01T00:00:00Z"), "2026-01-05T00:00:00+00:00");
    }

    #[test]
    fn sunday_is_zero_and_seven() {
        assert_eq!(Cron::parse("0 0 * * 7").unwrap(), Cron::parse("0 0 * * sun").unwrap());
        assert_eq!(Cron::parse("0 0 * * 5-7").unwrap(), Cron::parse("0 0 * * 0,5,6").unwrap());
    }

    #[test]
    fn rejects_nonsense() {
        for spec in ["* * * *", "60 * * * *", "*/0 * * * *", "5-1 * * * *", "x * * * *", "0 0 0 * *"] {
            assert!(Cron::parse(spec).is_err(), "{spec}");
        }
        assert!(to_cron("60m").is_err() && to_cron("nope").is_err());
        assert_eq!(Cron::parse("0 0 30 2 *").unwrap().next(Tz::UTC, Utc::now()), None);
    }

    #[test]
    fn describes_common_cadences() {
        for (cadence, expected) in [
            ("5m", "every 5 min"),
            ("2h", "every 2 h"),
            ("mon@08:30", "Mon at 08:30"),
            ("weekdays@9:00", "weekdays at 09:00"),
        ] {
            assert_eq!(describe(&to_cron(cadence).unwrap()), expected);
        }
    }
}
