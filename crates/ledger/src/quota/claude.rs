//! Subscription quota of Claude. Its desktop app writes down the percentages
//! that are used, but not when they start over. That has to be worked out from
//! when Claude Code answered, and from when the percentages fell.
use super::{Age, Left, Shown};
use crate::Tool;
use chrono::{DateTime, Local};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Time = DateTime<Local>;
/// A time in seconds, and the percentage that was used by then.
type Sample = (i64, f64);

/// The five hours begin on a multiple of this.
const SLOT: i64 = 600;
const HOUR: i64 = 3600;
const FIVE: i64 = 5 * HOUR;
const WEEK: i64 = 7 * 24 * HOUR;
/// The app writes at least this often, as long as it looks by itself. It stops
/// a day after the last right click on its icon in the taskbar.
const OLD: i64 = 20 * 60;

/// When Claude Code answered on this computer, and what it was told then.
#[derive(Debug, Default, PartialEq)]
pub struct Answers {
    /// Last activity per ten-minute slot. A reset can split a slot in two.
    slots: BTreeMap<i64, i64>,
    /// When the windows end whose limit was hit.
    limits: BTreeSet<i64>,
    /// The latest answer.
    last: Option<i64>,
}

impl Answers {
    pub fn add(&mut self, at: Time) {
        let at = at.timestamp();
        self.record(at.div_euclid(SLOT) * SLOT, at);
        self.last = self.last.max(Some(at));
    }

    fn record(&mut self, slot: i64, at: i64) {
        let latest = self.slots.entry(slot).or_insert(at);
        *latest = (*latest).max(at);
    }

    /// The five hours were used up, and Claude said when they end.
    pub fn limit(&mut self, resets: i64) {
        self.limits.insert(resets);
        // Something opened them, even if that was not on this computer.
        self.record(resets - FIVE, resets - FIVE);
    }

    pub fn merge(&mut self, other: Self) {
        for (slot, at) in other.slots {
            self.record(slot, at);
        }
        self.limits.extend(other.limits);
        self.last = self.last.max(other.last);
    }
}

/// Five hours that began with an answer.
struct Window {
    start: i64,
    end: i64,
    /// Claude said so itself.
    told: bool,
}

/// The percentages of the last weeks, oldest first.
#[derive(Debug)]
pub struct History {
    /// When the latest were written.
    seen: i64,
    /// Both counters went back to zero, possibly before the usual reset.
    cleared: Option<i64>,
    five: Vec<Sample>,
    week: Vec<Sample>,
}

fn time(seconds: i64) -> Option<Time> {
    DateTime::from_timestamp(seconds, 0).map(|t| t.with_timezone(&Local))
}

/// What is left of a percentage as long as it holds.
fn left(used: f64, until: i64, now: i64) -> Option<f64> {
    (now < until).then(|| (100.0 - used).clamp(0.0, 100.0))
}

impl History {
    /// Nothing for a form that is not known, an error for a file that is only
    /// half written.
    pub fn read(text: &[u8]) -> serde_json::Result<Option<Self>> {
        let file: Value = serde_json::from_slice(text)?;
        let rows = file["samples"].as_array().filter(|_| file["version"] == 2);
        Ok(rows.and_then(|rows| Self::new(rows)))
    }

    fn new(rows: &[Value]) -> Option<Self> {
        // Each account has a quota of its own. The latest one is signed in.
        let account = &rows.last()?["org"];
        let mut samples: Vec<(i64, [Option<f64>; 2])> = Vec::new();
        for row in rows.iter().rev().filter(|row| row["org"] == *account) {
            let used = ["fh", "sd"].map(|key| row["u"][key].as_f64());
            let at = row["t"].as_i64().and_then(DateTime::from_timestamp_millis);
            // Rows that are out of order were written with a wrong clock.
            if let Some(at) = at.map(|t| t.timestamp())
                && samples.last().is_none_or(|(next, _)| at < *next)
                && used.iter().any(Option::is_some)
            {
                samples.push((at, used));
            }
        }
        samples.reverse();
        let &(seen, latest) = samples.last()?;
        // The latest row names every limit that the plan has.
        let series = |key: usize| -> Vec<Sample> {
            let named = samples.iter().filter(|_| latest[key].is_some());
            named
                .filter_map(|(at, used)| Some((*at, used[key]?)))
                .collect()
        };
        let cleared = samples.windows(2).rev().find_map(|pair| {
            let (at, used) = pair[1];
            (used == [Some(0.0), Some(0.0)] && pair[0].1[1].is_some_and(|week| week > 0.0))
                .then_some(at)
        });
        let mut five = series(0);
        if let Some(reset) = cleared {
            five.retain(|(at, _)| *at >= reset);
        }
        Some(Self {
            seen,
            cleared,
            five,
            week: series(1),
        })
    }

    /// When the latest percentages were written, in seconds.
    pub fn seen(&self) -> i64 {
        self.seen
    }

    pub fn view(&self, answers: &Answers, now: Time) -> Shown {
        let at = now.timestamp();
        let windows = [self.five_hours(answers, at), self.seven_days(at)];
        Shown {
            tool: Tool::Claude,
            seen: time(self.seen).unwrap_or(now),
            age: if answers.last.is_some_and(|last| last > self.seen) {
                Age::Behind
            } else {
                Age::new(self.seen, None, at, OLD)
            },
            windows: windows.into_iter().flatten().collect(),
            file: None,
        }
    }

    fn five_hours(&self, answers: &Answers, now: i64) -> Option<Left> {
        let &(seen, used) = self.five.last()?;
        let windows = self.windows(answers, now);
        let open = &windows[windows.partition_point(|w| w.end <= seen)..];
        let window = open.last().filter(|w| self.holds(w));
        let until = match window {
            // Whatever is opened next begins with nothing used, too.
            Some(w) if open.len() == 1 && (w.start <= seen || used == 0.0) => w.end,
            // It began since, so the percentage is from an earlier one.
            Some(_) => seen,
            // Nothing runs out until somebody uses it.
            None if used == 0.0 && answers.last.is_none_or(|t| t <= seen) => i64::MAX,
            None => seen + FIVE,
        };
        Some(Left {
            minutes: 300,
            left: left(used, until, now),
            resets: window.and_then(|w| time(w.end)),
            estimated: window.is_some_and(|w| !w.told),
        })
    }

    /// Five hours begin with the first answer after the last ones ended. This
    /// leaves out those whose beginning cannot be known. Oldest first.
    fn windows(&self, answers: &Answers, now: i64) -> Vec<Window> {
        let mut windows: Vec<Window> = Vec::new();
        // Whether the latest is known to be the one before the next.
        let mut linked = false;
        let mut before: Option<i64> = None;
        for (&slot, &latest) in answers.slots.range(..=now) {
            if self.cleared.is_some_and(|reset| latest <= reset) {
                continue;
            }
            let rested = before.replace(slot).map(|last| last + FIVE);
            // A limit reported before using a reset card no longer applies.
            let first_end = self.cleared.map_or(slot + 1, |reset| {
                (slot + 1).max(reset.div_euclid(SLOT) * SLOT + FIVE)
            });
            if let Some(&end) = answers.limits.range(first_end..=slot + FIVE).next() {
                let start = end - FIVE;
                if windows.last().is_none_or(|w| w.end != end) {
                    // What was worked out for that time was wrong.
                    if let Some(last) = windows.last_mut() {
                        last.end = last.end.min(start);
                    }
                    windows.push(Window {
                        start,
                        end,
                        told: true,
                    });
                }
                linked = true;
                continue;
            }
            let last = windows.last().filter(|_| linked);
            if last.is_some_and(|w| slot < w.end) {
                continue;
            }
            // When nothing was open any more. After a long pause that is sure.
            let free = match last {
                Some(w) if self.holds(w) => Some(w.end),
                None if rested.is_none() => self.cleared.map(|reset| reset.min(slot)),
                _ => rested.filter(|end| *end <= slot),
            };
            linked = free.is_some_and(|free| {
                // If something was used by then, somebody was at it elsewhere.
                let since = self.within(free.max(slot - FIVE), slot);
                since.iter().all(|(_, used)| *used == 0.0)
            });
            if linked {
                windows.push(Window {
                    start: slot,
                    end: slot + FIVE,
                    told: false,
                });
            }
        }
        windows
    }

    fn within(&self, start: i64, end: i64) -> &[Sample] {
        let first = |time| self.five.partition_point(|(at, _)| *at < time);
        &self.five[first(start)..first(end)]
    }

    /// Nothing is given back within a window. Where that happened, it ended
    /// earlier or was worked out wrong.
    fn holds(&self, window: &Window) -> bool {
        let samples = self.within(window.start, window.end);
        samples.is_sorted_by(|a, b| a.1 <= b.1)
    }

    fn seven_days(&self, now: i64) -> Option<Left> {
        let &(seen, used) = self.week.last()?;
        // A midweek reset card restores the balance without moving the weekly
        // deadline. Keep an established schedule only until it comes due.
        let next = self
            .cleared
            .and_then(|reset| {
                let before = self.week.partition_point(|(at, _)| *at < reset);
                Self::next_fall(&self.week[..before]).filter(|&next| seen < next)
            })
            .or_else(|| Self::next_fall(&self.week));
        Some(Left {
            minutes: 10080,
            left: left(used, next.unwrap_or(seen + WEEK), now),
            resets: next.and_then(time),
            estimated: next.is_some(),
        })
    }

    /// The week starts over at the same time every week. That is known once two
    /// falls of the percentage agree.
    fn next_fall(week: &[Sample]) -> Option<i64> {
        let pairs = week.windows(2).rev();
        let mut falls = pairs
            .filter(|pair| pair[1].1 * 2.0 < pair[0].1)
            .map(|pair| (pair[0].0, pair[1].0));
        // It was after the first of these times, and not after the second.
        let (mut after, mut by) = falls.next()?;
        let mut agreed = false;
        for (a, b) in falls {
            let weeks = (after - a + WEEK / 2).div_euclid(WEEK) * WEEK;
            let both = (after.max(a + weeks), by.min(b + weeks));
            if weeks > 0 && both.0 < both.1 {
                (after, by) = both;
                agreed = true;
            }
        }
        if !agreed || by - after > HOUR {
            return None;
        }
        // The roundest time between them.
        let steps = [HOUR, HOUR / 2, 600, 300, 60];
        let mut round = steps.iter().map(|step| by.div_euclid(*step) * step);
        let next = round.find(|t| *t > after).unwrap_or(by) + WEEK;
        // If nothing fell when it should have, it is a different time now.
        (week.last()?.0 < next).then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeDelta, TimeZone};
    use serde_json::{Value, json};

    /// In December 2026, where the 14th is a Monday.
    fn at(day: u32, hour: u32, minute: u32) -> Time {
        let time = Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
        time.unwrap()
    }

    fn answers(times: &[Time]) -> Answers {
        let mut answers = Answers::default();
        for time in times {
            answers.add(*time);
        }
        answers
    }

    fn row(time: Time, account: &str, used: Value) -> Value {
        json!({"t": time.timestamp_millis(), "org": account, "u": used})
    }

    fn read(version: u64, rows: &[Value]) -> Option<History> {
        let file = json!({"version": version, "samples": rows});
        History::read(file.to_string().as_bytes()).unwrap()
    }

    /// Percent left, when it starts over, and whether that was worked out.
    type Window = (Option<f64>, Option<Time>, bool);

    fn window(minutes: u64, key: &str, used: &[(Time, u32)], known: &Answers, now: Time) -> Window {
        let row = |(time, used): &(Time, u32)| row(*time, "mine", json!({key: used}));
        let rows: Vec<_> = used.iter().map(row).collect();
        let shown = read(2, &rows).unwrap().view(known, now);
        let [window] = &shown.windows[..] else {
            panic!("only one is named: {shown:?}");
        };
        assert_eq!(window.minutes, minutes);
        (window.left, window.resets, window.estimated)
    }

    fn five(used: &[(Time, u32)], known: &Answers, now: Time) -> Window {
        window(300, "fh", used, known, now)
    }

    fn week(used: &[(Time, u32)], now: Time) -> Window {
        window(10080, "sd", used, &Answers::default(), now)
    }

    #[test]
    fn only_a_form_that_is_known_is_read() {
        let used = |five, week| json!({"fh": five, "sd": week});
        let rows = [
            row(at(14, 8, 0), "secret-5967", used(90, 95)),
            row(at(14, 9, 0), "mine", used(10, 20)),
            // The clock was wrong for a while.
            row(at(16, 9, 0), "mine", used(50, 60)),
            row(at(14, 9, 10), "mine", json!({})),
            row(at(14, 9, 15), "mine", used(12, 21)),
        ];
        let history = read(2, &rows).unwrap();
        assert_eq!(history.seen(), at(14, 9, 15).timestamp());
        let first = at(14, 9, 0).timestamp();
        assert_eq!(history.five, [(first, 10.0), (history.seen, 12.0)]);
        assert_eq!(history.week, [(first, 20.0), (history.seen, 21.0)]);
        let shown = history.view(&Answers::default(), at(14, 9, 16));
        assert_eq!((shown.tool, shown.seen), (Tool::Claude, at(14, 9, 15)));
        let left: Vec<_> = shown.windows.iter().map(|w| (w.minutes, w.left)).collect();
        assert_eq!(left, [(300, Some(88.0)), (10080, Some(79.0))]);
        assert!(!format!("{history:?} {shown:?}").contains("5967"));

        // Some plans have no five hour limit.
        let pro = [&rows[..], &[row(at(14, 9, 20), "mine", json!({"sd": 22}))]].concat();
        let shown = read(2, &pro).unwrap();
        let shown = shown.view(&Answers::default(), at(14, 9, 21));
        let left: Vec<_> = shown.windows.iter().map(|w| (w.minutes, w.left)).collect();
        assert_eq!(left, [(10080, Some(78.0))]);

        // Whoever signed in last has nothing yet.
        let other = [&rows[..], &[row(at(14, 9, 20), "new", json!({}))]].concat();
        for (version, rows) in [(3, &rows[..]), (2, &other[..]), (2, &[])] {
            assert!(read(version, rows).is_none());
        }
        for odd in ["[]", "null", r#"{"version": 2}"#, r#"{"samples": []}"#] {
            assert!(History::read(odd.as_bytes()).unwrap().is_none(), "{odd}");
        }
        // It is only half there while it is being written.
        let text = json!({"version": 2, "samples": rows}).to_string();
        assert!(History::read(&text.as_bytes()[..text.len() - 9]).is_err());
        assert!(History::read(b"").is_err());
    }

    #[test]
    fn a_window_begins_with_the_first_answer_after_a_pause() {
        let mut log = answers(&[at(14, 20, 3), at(15, 9, 14), at(15, 9, 40)]);
        let mut seen = vec![(at(15, 10, 0), 30)];
        let first = (Some(70.0), Some(at(15, 14, 10)), true);
        assert_eq!(five(&seen, &log, at(15, 10, 5)), first);
        // Whether the one before had ended when it was used first is not known.
        let unknown = answers(&[at(15, 9, 14), at(15, 9, 40)]);
        let open = (Some(70.0), None, false);
        assert_eq!(five(&seen, &unknown, at(15, 10, 5)), open);
        // The next one begins with the first answer after the end of this one.
        log.add(at(15, 14, 9));
        log.add(at(15, 14, 25));
        seen.push((at(15, 14, 30), 2));
        let second = (Some(98.0), Some(at(15, 19, 20)), true);
        assert_eq!(five(&seen, &log, at(15, 14, 31)), second);
        // It does not matter where that is known from.
        let mut merged = answers(&[at(14, 20, 3), at(15, 14, 9)]);
        merged.merge(answers(&[at(15, 9, 14), at(15, 14, 25)]));
        assert_eq!(five(&seen, &merged, at(15, 14, 31)), second);
    }

    #[test]
    fn what_claude_was_told_beats_what_is_worked_out() {
        let seen = [(at(15, 12, 0), 100)];
        let told = (Some(0.0), Some(at(15, 14, 0)), false);
        for known in [
            answers(&[at(14, 20, 3), at(15, 9, 14), at(15, 12, 0)]),
            // By itself, the first answer would have ended them earlier.
            answers(&[at(14, 20, 3), at(15, 8, 20), at(15, 12, 0)]),
            // It helps where nothing can be worked out, too.
            answers(&[at(15, 9, 14), at(15, 12, 0)]),
            Answers::default(),
        ] {
            let mut log = known;
            log.limit(at(15, 14, 0).timestamp());
            assert_eq!(five(&seen, &log, at(15, 12, 5)), told);
            log.add(at(15, 14, 3));
            let next = [seen[0], (at(15, 14, 10), 1)];
            let window = (Some(99.0), Some(at(15, 19, 0)), true);
            assert_eq!(five(&next, &log, at(15, 14, 12)), window);
        }
    }

    #[test]
    fn use_elsewhere_leaves_the_reset_unknown() {
        let mut log = answers(&[at(14, 20, 3), at(15, 9, 14)]);
        let mut seen = vec![(at(15, 8, 50), 12), (at(15, 9, 20), 15)];
        let unknown = (Some(85.0), None, false);
        assert_eq!(five(&seen, &log, at(15, 9, 21)), unknown);
        // What was used in the night is over by then.
        let night = [(at(15, 2, 0), 12), (at(15, 9, 20), 15)];
        let known = (Some(85.0), Some(at(15, 14, 10)), true);
        assert_eq!(five(&night, &log, at(15, 9, 21)), known);
        // A long pause makes up for it.
        log.add(at(15, 15, 2));
        seen.push((at(15, 15, 5), 1));
        let next = (Some(99.0), Some(at(15, 20, 0)), true);
        assert_eq!(five(&seen, &log, at(15, 15, 6)), next);

        // Until then nobody knows which answer opened the one after it.
        let known = [at(14, 20, 3), at(15, 4, 0)];
        let later = [at(15, 9, 14), at(15, 14, 7), at(15, 16, 5)];
        let log = answers(&[&known[..], &later[..]].concat());
        let seen = [(at(15, 9, 5), 12), (at(15, 16, 10), 5)];
        assert_eq!(five(&seen, &log, at(15, 16, 11)), (Some(95.0), None, false));
    }

    #[test]
    fn a_window_that_gave_quota_back_is_not_trusted() {
        let mut log = answers(&[at(14, 20, 3), at(15, 9, 14), at(15, 11, 0)]);
        let mut seen = vec![(at(15, 10, 0), 60), (at(15, 11, 0), 2)];
        let unknown = |left| (Some(left), None, false);
        assert_eq!(five(&seen, &log, at(15, 11, 5)), unknown(98.0));
        // Nothing can be built on it either.
        log.add(at(15, 14, 22));
        seen.push((at(15, 14, 30), 3));
        assert_eq!(five(&seen, &log, at(15, 14, 31)), unknown(97.0));
    }

    #[test]
    fn a_value_ends_with_its_window() {
        let log = answers(&[at(14, 20, 3), at(15, 9, 14)]);
        let seen = [(at(15, 10, 0), 30)];
        let (end, second) = (at(15, 14, 10), TimeDelta::seconds(1));
        let open = (Some(70.0), Some(end), true);
        assert_eq!(five(&seen, &log, end - second), open);
        assert_eq!(five(&seen, &log, end), (None, Some(end), true));
        // As long as any window can last, if its end is not known.
        let (none, end) = (Answers::default(), at(15, 15, 0));
        let open = (Some(70.0), None, false);
        assert_eq!(five(&seen, &none, end - second), open);
        assert_eq!(five(&seen, &none, end), (None, None, false));

        // The next window says that the value is out of date, and when it ends.
        let log = answers(&[at(15, 8, 0), at(15, 14, 22)]);
        let seen = [(at(15, 12, 0), 30)];
        assert_eq!(five(&seen, &log, at(15, 14, 19)), open);
        let next = (None, Some(at(15, 19, 20)), true);
        assert_eq!(five(&seen, &log, at(15, 14, 30)), next);
        assert_eq!(five(&seen, &log, at(15, 19, 25)), next);
        // Only the latest one is of interest.
        let log = answers(&[at(15, 8, 0), at(15, 14, 22), at(15, 19, 31)]);
        let latest = (None, Some(at(16, 0, 30)), true);
        assert_eq!(five(&seen, &log, at(15, 19, 35)), latest);
    }

    #[test]
    fn a_window_that_was_not_used_yet_has_everything_left() {
        let seen = [(at(15, 8, 30), 0)];
        let full = (Some(100.0), None, false);
        // It stays like that until somebody uses it.
        assert_eq!(five(&seen, &Answers::default(), at(18, 9, 0)), full);
        let log = answers(&[at(14, 20, 3), at(15, 9, 14)]);
        assert_eq!(five(&seen, &log, at(15, 9, 0)), full);
        let end = at(15, 14, 10);
        let begun = (Some(100.0), Some(end), true);
        assert_eq!(five(&seen, &log, at(15, 9, 20)), begun);
        assert_eq!(five(&seen, &log, end), (None, Some(end), true));
        let log = answers(&[at(14, 20, 3), at(15, 9, 14), at(15, 14, 22)]);
        let next = (None, Some(at(15, 19, 20)), true);
        assert_eq!(five(&seen, &log, at(15, 14, 30)), next);
        // An answer opens a window even if it is not known which.
        let log = answers(&[at(15, 8, 41)]);
        assert_eq!(five(&seen, &log, at(15, 13, 29)), full);
        assert_eq!(five(&seen, &log, at(15, 13, 30)), (None, None, false));
    }

    #[test]
    fn a_reset_card_clears_both_limits_without_moving_the_week() {
        let both = |t, five, week| row(t, "mine", json!({"fh": five, "sd": week}));
        let mut rows = vec![
            both(at(14, 8, 50), 0, 76),
            both(at(14, 9, 5), 0, 2),
            both(at(21, 8, 59), 32, 96),
            both(at(21, 9, 4), 39, 1),
            both(at(25, 12, 18), 18, 90),
        ];
        let mut log = answers(&[at(24, 22, 0), at(25, 11, 21), at(25, 12, 54)]);
        let show = |rows: &[Value], log: &Answers, now| {
            let shown = read(2, rows).unwrap().view(log, now);
            assert_eq!(shown.windows[1].resets, Some(at(28, 9, 0)));
            let [five, week] = &shown.windows[..] else {
                panic!()
            };
            (five.left, five.resets, week.left, shown.age)
        };
        assert_eq!(
            show(&rows, &log, at(25, 13, 5)),
            (Some(82.0), Some(at(25, 16, 20)), Some(10.0), Age::Behind)
        );
        rows.push(both(at(25, 13, 11), 0, 0));
        let full = (Some(100.0), None, Some(100.0), Age::Fresh);
        assert_eq!(show(&rows, &log, at(25, 13, 12)), full);
        // No countdown, even if the old window had hit its limit.
        log.limit(at(25, 16, 20).timestamp());
        assert_eq!(show(&rows, &log, at(25, 13, 12)), full);
        // A new answer in the same ten-minute slot starts a separate window.
        log.add(at(25, 13, 14));
        rows.push(both(at(25, 13, 17), 3, 1));
        assert_eq!(
            show(&rows, &log, at(25, 13, 18)),
            (Some(97.0), Some(at(25, 18, 10)), Some(99.0), Age::Fresh)
        );
    }

    #[test]
    fn a_week_is_known_once_two_falls_agree() {
        let first = [(at(7, 8, 0), 60), (at(7, 10, 30), 1)];
        let second = [
            (at(14, 8, 40), 50),
            (at(14, 9, 20), 0),
            // A small correction is not a fall.
            (at(16, 8, 30), 41),
            (at(16, 9, 0), 40),
        ];
        let seen = [&first[..], &second[..]].concat();
        let end = at(21, 9, 0);
        assert_eq!(week(&second, at(16, 9, 5)), (Some(60.0), None, false));
        assert_eq!(week(&seen, at(16, 9, 5)), (Some(60.0), Some(end), true));
        assert_eq!(week(&seen, end), (None, Some(end), true));
        // It should have fallen by then, so something is different now.
        let later = [&seen[..], &[(at(21, 9, 30), 45)]].concat();
        assert_eq!(week(&later, at(21, 9, 31)), (Some(55.0), None, false));
        // Without a time it is good for a week.
        assert_eq!(week(&second, at(23, 8, 59)), (Some(60.0), None, false));
        assert_eq!(week(&second, at(23, 9, 0)), (None, None, false));

        // One at another time, and two that only say which day it was.
        let odd = [&first[..], &[(at(15, 8, 0), 50), (at(15, 9, 0), 0)]].concat();
        assert_eq!(week(&odd, at(15, 9, 5)), (Some(100.0), None, false));
        let wide = [first[0], (at(7, 16, 0), 1), (at(14, 7, 0), 50)];
        let wide = [&wide[..], &[(at(14, 15, 0), 0)]].concat();
        assert_eq!(week(&wide, at(14, 15, 5)), (Some(100.0), None, false));
    }

    #[test]
    fn an_old_record_fits_until_claude_answers() {
        let rows = [row(at(15, 10, 0), "mine", json!({"fh": 30, "sd": 40}))];
        let history = read(2, &rows).unwrap();
        let age = |known: &Answers, minute| history.view(known, at(15, 10, minute)).age;
        let mut log = answers(&[at(15, 9, 40), at(15, 10, 0)]);
        assert_eq!(age(&log, 20), Age::Fresh);
        assert_eq!(age(&log, 21), Age::Unused);
        assert_eq!(age(&Answers::default(), 21), Age::Unused);
        // A new answer can make even a recent snapshot obsolete.
        log.add(at(15, 10, 1));
        assert_eq!(age(&log, 1), Age::Behind);
        assert_eq!(age(&log, 21), Age::Behind);
        // It does not matter which log knows, or which one is read first.
        for (first, second) in [(1, 0), (0, 1)] {
            let mut merged = answers(&[at(15, 10, first)]);
            merged.merge(answers(&[at(15, 10, second)]));
            assert_eq!(age(&merged, 21), Age::Behind);
        }
    }
}
