//! Subscription quota, as far as this computer knows it, so every value has its
//! age. Codex records it beside each call's token counts.
pub mod claude;

use crate::Tool;
use chrono::{DateTime, Local, TimeDelta};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};

type Time = DateTime<Local>;

/// Reset times of one window wander by up to a minute from row to row.
pub(crate) const SAME_WINDOW: i64 = 120;
/// Parallel sessions can write older values. Within this, the highest wins.
const AGREE: TimeDelta = TimeDelta::minutes(10);
/// The official CLI stops trusting a reading after this many seconds.
const OLD: i64 = 15 * 60;

/// What one row says about the subscription.
#[derive(Debug, PartialEq)]
pub struct Reading {
    at: Time,
    /// Every window the plan has, by length in minutes, shortest first.
    names: Vec<u64>,
    /// Length in minutes, percent used and reset time of those still open.
    windows: Vec<(u64, f64, i64)>,
}

/// What a `rate_limits` value written at `at` says about any window.
pub fn reading(limits: &Value, at: Time) -> Option<Reading> {
    // Other buckets, such as the one for credits, are not the subscription.
    if limits["limit_id"].as_str().is_some_and(|id| id != "codex") {
        return None;
    }
    let (mut names, mut windows) = (Vec::new(), Vec::new());
    for slot in ["primary", "secondary"] {
        let window = &limits[slot];
        let Some(minutes) = window["window_minutes"].as_u64().filter(|m| *m > 0) else {
            continue;
        };
        names.push(minutes);
        let used = window["used_percent"].as_f64();
        if let Some((used, resets)) = used.zip(window["resets_at"].as_i64())
            // Over before it was written: an old value that came late.
            && resets > at.timestamp()
        {
            windows.push((minutes, used, resets));
        }
    }
    names.sort_unstable();
    names.dedup();
    (!windows.is_empty()).then_some(Reading { at, names, windows })
}

#[derive(Debug)]
struct Window {
    at: Time,
    resets: i64,
    /// Readings close to the newest one.
    recent: Vec<(Time, f64)>,
}

/// The best known state of each window, whatever order the rows arrive in.
#[derive(Debug, Default)]
pub struct Quota {
    /// Time and window lengths of the newest reading. A plan without a
    /// five hour limit names no such window, so it is not listed.
    named: Option<(Time, Vec<u64>)>,
    /// The newest call that came without a reading.
    missed: Option<Time>,
    windows: BTreeMap<u64, Window>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Left {
    pub minutes: u64,
    /// Percent left. Unknown once the window has reset.
    pub left: Option<f64>,
    pub resets: Option<Time>,
    /// Nobody wrote the reset down. It was worked out and can be a bit off.
    pub estimated: bool,
}

/// How well the newest reading still fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Age {
    Fresh,
    /// It is old, but nothing was used on this computer since.
    Unused,
    /// Something was used since. A reset can also have restored the balance.
    Behind,
}

impl Age {
    /// Goes by when it was written, the latest use that is known, and how long
    /// it is as good as new. All of them are in seconds.
    fn new(seen: i64, used: Option<i64>, now: i64, old: i64) -> Self {
        if now - seen <= old {
            Self::Fresh
        } else if used.is_some_and(|used| used > seen) {
            Self::Behind
        } else {
            Self::Unused
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Shown {
    pub tool: Tool,
    /// When the newest reading was written.
    pub seen: Time,
    pub age: Age,
    /// Shortest first.
    pub windows: Vec<Left>,
    /// Where it comes from, if that is not a log.
    pub file: Option<PathBuf>,
}

impl Quota {
    pub fn add(&mut self, reading: &Reading) {
        for &(minutes, used, resets) in &reading.windows {
            self.put(minutes, resets, reading.at, used);
        }
        self.name(reading.at, reading.names.clone());
    }

    /// The subscription was used, but the log does not say what is left.
    pub fn miss(&mut self, at: Time) {
        self.missed = self.missed.max(Some(at));
    }

    pub fn merge(&mut self, other: Quota) {
        for (minutes, window) in other.windows {
            for (at, used) in window.recent {
                self.put(minutes, window.resets, at, used);
            }
        }
        if let Some((at, names)) = other.named {
            self.name(at, names);
        }
        self.missed = self.missed.max(other.missed);
    }

    fn name(&mut self, at: Time, names: Vec<u64>) {
        if self.named.as_ref().is_none_or(|(seen, _)| at >= *seen) {
            self.named = Some((at, names));
        }
    }

    fn put(&mut self, minutes: u64, resets: i64, at: Time, used: f64) {
        let fresh = || Window {
            at,
            resets,
            recent: vec![(at, used)],
        };
        let window = self.windows.entry(minutes).or_insert_with(fresh);
        if (resets - window.resets).abs() > SAME_WINDOW {
            if at > window.at {
                *window = fresh();
            }
            return;
        }
        if at >= window.at {
            (window.at, window.resets) = (at, resets);
        }
        if !window.recent.contains(&(at, used)) {
            window.recent.push((at, used));
        }
        let newest = window.at;
        window.recent.retain(|(seen, _)| newest - *seen <= AGREE);
    }

    pub fn view(&self, now: Time) -> Option<Shown> {
        let (seen, names) = self.named.as_ref()?;
        let windows = names
            .iter()
            .filter_map(|minutes| {
                let window = self.windows.get(minutes)?;
                let used = window.recent.iter().map(|r| r.1).fold(0.0, f64::max);
                Some(Left {
                    minutes: *minutes,
                    left: (window.resets > now.timestamp())
                        .then(|| (100.0 - used).clamp(0.0, 100.0)),
                    resets: Some(DateTime::from_timestamp(window.resets, 0)?.with_timezone(&Local)),
                    estimated: false,
                })
            })
            .collect();
        Some(Shown {
            tool: Tool::Codex,
            seen: *seen,
            age: Age::new(
                seen.timestamp(),
                self.missed.map(|at| at.timestamp()),
                now.timestamp(),
                OLD,
            ),
            windows,
            file: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(minute: u32) -> Time {
        Local.with_ymd_and_hms(2026, 12, 15, 12, minute, 0).unwrap()
    }

    fn limits(five: Option<(f64, i64)>, week: Option<(f64, i64)>) -> Value {
        let window = |minutes: u64, w: Option<(f64, i64)>| {
            w.map(|(used, resets)| {
                json!({"window_minutes": minutes, "used_percent": used, "resets_at": resets})
            })
        };
        json!({"limit_id": "codex", "primary": window(300, five), "secondary": window(10080, week)})
    }

    fn left(quota: &Quota, now: Time) -> Vec<(u64, Option<f64>)> {
        let shown = quota.view(now).unwrap();
        shown.windows.iter().map(|w| (w.minutes, w.left)).collect()
    }

    #[test]
    fn rows_that_name_no_window_say_nothing() {
        let soon = at(0).timestamp() + 3600;
        let credits = json!({"limit_id": "premium", "primary": null, "secondary": null});
        assert_eq!(reading(&credits, at(0)), None);
        assert_eq!(reading(&Value::Null, at(0)), None);
        // A window that was over when the row was written is an old value.
        let late = limits(Some((90.0, at(0).timestamp() - 5)), Some((10.0, soon)));
        assert_eq!(
            reading(&late, at(0)).unwrap().windows,
            [(10080, 10.0, soon)]
        );
    }

    #[test]
    fn a_late_older_value_does_not_give_quota_back() {
        let reset = at(0).timestamp() + 3600;
        let mut quota = Quota::default();
        let mut add = |used, resets, time| {
            quota.add(&reading(&limits(Some((used, resets)), None), time).unwrap());
            left(&quota, time)[0].1
        };
        assert_eq!(add(25.0, reset, at(1)), Some(75.0));
        assert_eq!(add(12.0, reset + 30, at(2)), Some(75.0));
        // Much later the lower value stands on its own.
        assert_eq!(add(20.0, reset, at(20)), Some(80.0));
        // The next window starts over, and its predecessor cannot come back.
        assert_eq!(add(2.0, reset + 18000, at(21)), Some(98.0));
        assert_eq!(add(99.0, reset, at(19)), Some(98.0));
    }

    #[test]
    fn a_plan_without_a_five_hour_window_shows_only_the_week() {
        let week = at(0).timestamp() + 86400;
        let mut quota = Quota::default();
        let team = limits(Some((40.0, at(0).timestamp() + 3600)), Some((10.0, week)));
        quota.add(&reading(&team, at(0)).unwrap());
        assert_eq!(
            left(&quota, at(1)),
            [(300, Some(60.0)), (10080, Some(90.0))]
        );
        // Pro names the week alone, here in the other slot.
        let pro = json!({"primary": {"window_minutes": 10080, "used_percent": 11.0, "resets_at": week},
                         "secondary": null});
        quota.add(&reading(&pro, at(5)).unwrap());
        assert_eq!(left(&quota, at(6)), [(10080, Some(89.0))]);
    }

    #[test]
    fn a_passed_reset_is_unknown() {
        let mut quota = Quota::default();
        let row = limits(
            Some((25.0, at(10).timestamp())),
            Some((46.0, at(0).timestamp() + 86400)),
        );
        quota.add(&reading(&row, at(0)).unwrap());
        assert_eq!(left(&quota, at(30)), [(300, None), (10080, Some(54.0))]);
        // Merging keeps the same answer.
        let mut whole = Quota::default();
        whole.merge(quota);
        assert_eq!(
            left(&whole, at(9)),
            [(300, Some(75.0)), (10080, Some(54.0))]
        );
    }

    #[test]
    fn an_old_reading_fits_until_something_is_used() {
        let week = limits(None, Some((46.0, at(0).timestamp() + 86400)));
        let read = |minute| reading(&week, at(minute)).unwrap();
        let age = |quota: &Quota, minute| quota.view(at(minute)).unwrap().age;
        let mut quota = Quota::default();
        quota.add(&read(0));
        assert_eq!(age(&quota, 15), Age::Fresh);
        assert_eq!(age(&quota, 16), Age::Unused);
        quota.miss(at(5));
        assert_eq!(age(&quota, 15), Age::Fresh);
        assert_eq!(age(&quota, 16), Age::Behind);
        // It does not matter which log knows, or which one is read first.
        let mut whole = Quota::default();
        whole.miss(at(3));
        whole.merge(quota);
        whole.merge(Quota::default());
        assert_eq!(age(&whole, 16), Age::Behind);
        // The next reading has it in it.
        whole.add(&read(6));
        assert_eq!(age(&whole, 30), Age::Unused);
        // Without any reading there is nothing to show.
        let mut none = Quota::default();
        none.miss(at(5));
        assert!(none.view(at(16)).is_none());
    }

    #[test]
    fn a_window_over_when_written_keeps_its_row() {
        let (reset, week) = (at(10).timestamp(), at(0).timestamp() + 86400);
        let mut quota = Quota::default();
        let row = limits(Some((40.0, reset)), Some((10.0, week)));
        quota.add(&reading(&row, at(0)).unwrap());
        // The plan still has the window. Only its value is out of date.
        let late = limits(Some((40.0, reset)), Some((11.0, week)));
        quota.add(&reading(&late, at(20)).unwrap());
        assert_eq!(left(&quota, at(20)), [(300, None), (10080, Some(89.0))]);
    }
}
