//! How a plugin does: how quick it is, how much it sends and takes. Whoever makes one sees that, and
//! one that takes far too much is ended before the computer suffers.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Of memory, in bytes. A plugin only says what to show.
pub const MOST_MEMORY: u64 = 1536 << 20;
/// Slower than this feels broken.
const SLOW: Duration = Duration::from_millis(700);
/// So much for one view is felt on a phone far away.
const LARGE: usize = 400 << 10;
const WINDOW: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Health {
    /// When it drew, of late.
    draws: VecDeque<Instant>,
    /// Since when someone waits for what a part they used will do.
    asked: Option<Instant>,
    slowest: Duration,
    /// From its start to the first thing to see.
    first: Option<Duration>,
    largest: usize,
    pub memory: u64,
}

impl Health {
    pub fn used(&mut self) {
        self.asked.get_or_insert_with(Instant::now);
    }

    pub fn drew(&mut self, size: usize, since: Option<Instant>) {
        let now = Instant::now();
        if let Some(asked) = self.asked.take() {
            self.slowest = self.slowest.max(now - asked);
        }
        self.first = self.first.or(since.map(|since| now - since));
        self.largest = self.largest.max(size);
        self.draws.push_back(now);
        while self.draws.front().is_some_and(|then| now - *then > WINDOW) {
            self.draws.pop_front();
        }
    }

    fn a_second(&self) -> f64 {
        let fresh = self.draws.iter().filter(|then| then.elapsed() < WINDOW).count();
        fresh as f64 / WINDOW.as_secs_f64()
    }

    /// What is wrong, in sentences for whoever wrote it.
    pub fn complaints(&self) -> Vec<String> {
        let mut found = Vec::new();
        if self.slowest > SLOW {
            let millis = self.slowest.as_millis();
            found.push(format!("it took {millis} ms until something happened after a click; show at once that it works on it (`ui.progress()`)"));
        }
        if let Some(asked) = self.asked.filter(|asked| asked.elapsed() > Duration::from_secs(5)) {
            found.push(format!("nothing was drawn for {} s after a click", asked.elapsed().as_secs()));
        }
        if self.largest > LARGE {
            let size = self.largest >> 10;
            found.push(format!("one view is {size} KB; give long lists a `count` and a function for `rows`"));
        }
        if self.a_second() > 25. {
            found.push(format!(
                "it draws {:.0} times a second all the time; `view.every` with 250 ms or more is enough",
                self.a_second()
            ));
        }
        if self.memory > MOST_MEMORY / 3 {
            found.push(format!("it takes {} MB of memory", self.memory >> 20));
        }
        found
    }

    pub fn wire(&self) -> Value {
        json!({"first": self.first.map(|first| first.as_millis() as u64), "slowest": self.slowest.as_millis() as u64,
            "largest": self.largest, "draws": self.a_second(), "memory": self.memory})
    }
}

/// How much memory processes take, by their number.
pub fn memory(pids: &[u32]) -> Vec<(u32, u64)> {
    if pids.is_empty() || cfg!(windows) {
        return Vec::new();
    }
    // Each has a group of its own, with whatever it started and what holds it.
    let asked = std::process::Command::new("ps").args(["-A", "-o", "pgid=,rss="]).output();
    let said = asked.map(|asked| String::from_utf8_lossy(&asked.stdout).into_owned()).unwrap_or_default();
    let mut sizes: Vec<_> = pids.iter().map(|pid| (*pid, 0)).collect();
    for line in said.lines() {
        let mut numbers = line.split_whitespace().map(str::parse::<u64>);
        let (Some(Ok(group)), Some(Ok(size))) = (numbers.next(), numbers.next()) else { continue };
        sizes.iter_mut().filter(|(pid, _)| u64::from(*pid) == group).for_each(|(_, all)| *all += size << 10);
    }
    sizes.retain(|(_, size)| *size > 0);
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_slow_or_large_is_said() {
        let mut health = Health::default();
        health.drew(1000, Some(Instant::now()));
        assert!(health.complaints().is_empty());
        health.asked = Instant::now().checked_sub(Duration::from_secs(1));
        health.drew(LARGE + 1, None);
        let said = health.complaints().join("\n");
        assert!(said.contains("after a click") && said.contains("400 KB"), "{said}");
        (0..300).for_each(|_| health.drew(1, None));
        assert!(health.complaints().iter().any(|why| why.contains("30 times a second")));
    }

    #[cfg(unix)]
    #[test]
    fn memory_is_known() {
        // SAFETY: Only asks for a number.
        let own = unsafe { libc::getpgrp() } as u32;
        assert!(memory(&[own]).iter().any(|(pid, size)| *pid == own && *size > 1 << 20));
    }
}
