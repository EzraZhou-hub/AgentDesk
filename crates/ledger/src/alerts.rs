//! What is worth a word when it changes, once and not again.
use crate::{
    Tool,
    live::{PATIENCE, QUIET, State, Task},
    quota::{Age, Left, SAME_WINDOW, Shown},
};
use chrono::{DateTime, Local, TimeDelta};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

type Time = DateTime<Local>;

/// The end of a shorter turn is no news to someone who has just started it.
const WORTHWHILE: TimeDelta = TimeDelta::minutes(1);
/// What is found out later than this is history, as after the computer slept.
const LATE: TimeDelta = TimeDelta::minutes(2);
/// How long an alert stays in the view, for pages that ask late.
const RECENT: TimeDelta = TimeDelta::seconds(20);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    Task(Task),
    Quota(Low),
}

/// A window that is running out.
#[derive(Clone, Debug, Serialize)]
pub struct Low {
    pub tool: Tool,
    #[serde(flatten)]
    pub window: Left,
}

#[derive(Clone, Debug, Serialize)]
pub struct Alert {
    /// When it was noticed.
    pub at: Time,
    #[serde(flatten)]
    pub about: About,
}

#[derive(Debug, Default)]
pub struct News {
    pub alerts: Vec<Alert>,
    /// Sessions that moved on without an alert. What was said is out of date.
    pub settled: Vec<String>,
}

#[derive(Default)]
pub struct Alerts {
    /// The first look only learns how things are.
    started: bool,
    /// What each session was doing at the last look.
    last: HashMap<String, (State, Time)>,
    /// Everything it was seen doing before.
    known: HashSet<(String, State, Time)>,
    /// The windows of the subscription by their length.
    limits: HashMap<u64, Known>,
    recent: Vec<Alert>,
}

/// How a window was at the last look.
struct Known {
    left: f64,
    resets: Option<Time>,
    estimated: bool,
    /// The worst that it was so far.
    color: u8,
}

impl Known {
    /// Whether a window with so much left is still the same one.
    fn goes_on(&self, window: &Left, left: f64) -> bool {
        // A reset card can refill the week without changing its deadline.
        if window.estimated && left == 100.0 && self.left < left {
            return false;
        }
        let Some((before, resets)) = self.resets.zip(window.resets) else {
            // Within a window, nothing is given back.
            return left <= self.left;
        };
        let apart = (resets - before).num_seconds().abs();
        if self.estimated || window.estimated {
            // The more is known, the better the time. The next is a whole window away.
            apart < window.minutes as i64 * 60 / 2
        } else {
            apart <= SAME_WINDOW
        }
    }
}

/// Yellow from a fifth, red from a twentieth, as in quota.ts.
fn color(left: f64) -> u8 {
    match left.floor() {
        n if n <= 5. => 2,
        n if n <= 20. => 1,
        _ => 0,
    }
}

/// When a state worth a word began.
fn began(task: &Task) -> Option<Time> {
    match task.state {
        State::Approval if task.tool == Tool::Codex => Some(task.since + PATIENCE),
        State::Stalled => Some(task.since + QUIET),
        State::Approval | State::Asking | State::Failed => Some(task.since),
        State::Finished => {
            let started = task.started?;
            (task.since - started >= WORTHWHILE).then_some(task.since)
        }
        State::Running | State::Interrupted | State::Idle => None,
    }
}

impl Alerts {
    /// Compare with the last look.
    pub fn look<'a>(
        &mut self,
        tasks: impl IntoIterator<Item = &'a Task>,
        quota: Option<&Shown>,
        now: Time,
    ) -> News {
        let mut news = News::default();
        for task in tasks {
            let Some(id) = &task.id else {
                continue;
            };
            let doing = (task.state, task.since);
            if self.last.insert(id.clone(), doing) == Some(doing) {
                continue;
            }
            let new = self.known.insert((id.clone(), doing.0, doing.1));
            if self.started && new && began(task).is_some_and(|t| now - t <= LATE) {
                news.alerts.push(Alert {
                    at: now,
                    about: About::Task(task.clone()),
                });
            } else {
                news.settled.push(id.clone());
            }
        }
        let mut worse = Vec::new();
        for (tool, window) in quota
            .iter()
            .filter(|q| q.tool != Tool::Claude || q.age == Age::Fresh)
            .flat_map(|q| q.windows.iter().map(|w| (q.tool, w)))
        {
            let Some(left) = window.left else {
                // It is over, so the next value is from another one.
                self.limits.remove(&window.minutes);
                continue;
            };
            let color = color(left);
            // A lower value can come back for a while, a new window starts over.
            let known = self.limits.get(&window.minutes);
            let before = known
                .filter(|known| known.goes_on(window, left))
                .map_or(0, |known| known.color);
            let known = Known {
                left,
                resets: window.resets,
                estimated: window.estimated,
                color: color.max(before),
            };
            self.limits.insert(window.minutes, known);
            if color > before {
                let window = window.clone();
                worse.push((left, Low { tool, window }));
            }
        }
        // Several can change at once. The one that runs out first says enough.
        let first = worse.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, low)) = first.filter(|_| self.started) {
            news.alerts.push(Alert {
                at: now,
                about: About::Quota(low),
            });
        }
        self.started = true;
        self.recent.retain(|a| now - a.at < RECENT);
        self.recent.extend(news.alerts.iter().cloned());
        news
    }

    /// Alerts of the last moments, oldest first.
    pub fn recent(&self) -> &[Alert] {
        &self.recent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Client;
    use chrono::TimeZone;

    fn at(minute: i64, second: i64) -> Time {
        let noon = Local.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        noon + TimeDelta::minutes(minute) + TimeDelta::seconds(second)
    }

    fn task(id: &str, state: State, since: Time) -> Task {
        Task {
            tool: Tool::Codex,
            id: Some(id.into()),
            client: Client::Desktop,
            project: Some("desk".into()),
            opened: None,
            name: None,
            log: None,
            pid: None,
            state,
            since,
            started: Some(at(0, 0)),
            seen: since,
            failure: None,
            resets: None,
            models: Vec::new(),
        }
    }

    /// Windows by length, percent left and the minute they reset at.
    fn quota(windows: &[(u64, f64, i64)]) -> Shown {
        let window = |&(minutes, left, resets): &(u64, f64, i64)| Left {
            minutes,
            left: Some(left),
            resets: Some(at(resets, 0)),
            estimated: false,
        };
        Shown {
            tool: Tool::Codex,
            seen: at(0, 0),
            age: Age::Fresh,
            windows: windows.iter().map(window).collect(),
            file: None,
        }
    }

    /// Five hours of Claude, whose reset is worked out if it is known at all.
    fn guess(left: Option<f64>, resets: Option<i64>) -> Shown {
        let window = Left {
            minutes: 300,
            left,
            resets: resets.map(|minute| at(minute, 0)),
            estimated: resets.is_some(),
        };
        Shown {
            tool: Tool::Claude,
            windows: vec![window],
            ..quota(&[])
        }
    }

    /// The sessions and windows that were worth a word.
    fn told(news: &News) -> Vec<String> {
        let name = |alert: &Alert| match &alert.about {
            About::Task(task) => format!("{} {:?}", task.id.as_ref().unwrap(), task.state),
            About::Quota(low) => format!("{} {}", low.window.minutes, low.window.left.unwrap()),
        };
        news.alerts.iter().map(name).collect()
    }

    #[test]
    fn what_was_so_at_the_first_look_is_not_news() {
        let mut alerts = Alerts::default();
        let tasks = [
            task("a", State::Asking, at(5, 0)),
            task("b", State::Failed, at(5, 0)),
            task("c", State::Finished, at(5, 0)),
        ];
        let low = quota(&[(300, 4.0, 90)]);
        for second in 1..4 {
            let news = alerts.look(&tasks, Some(&low), at(5, second));
            assert_eq!(told(&news), [""; 0]);
        }
        assert!(alerts.recent().is_empty());
    }

    #[test]
    fn each_change_is_told_once_and_to_the_right_session() {
        let mut alerts = Alerts::default();
        let b = || task("b", State::Running, at(0, 0));
        alerts.look(&[task("a", State::Running, at(0, 0)), b()], None, at(5, 0));
        let asking = [task("a", State::Asking, at(5, 10)), b()];
        let news = alerts.look(&asking, None, at(5, 11));
        assert_eq!(told(&news), ["a Asking"]);
        assert_eq!(news.alerts[0].at, at(5, 11));
        for second in 12..30 {
            let news = alerts.look(&asking, None, at(5, second));
            assert!(news.alerts.is_empty() && news.settled.is_empty());
            assert_eq!(alerts.recent().len(), 1, "a slow page can still catch up");
        }
        alerts.look(&asking, None, at(5, 32));
        assert!(alerts.recent().is_empty());
        // Whatever was said about a session is out of date once it moves on.
        let news = alerts.look(&[task("a", State::Running, at(0, 0)), b()], None, at(5, 40));
        assert_eq!((told(&news).len(), news.settled), (0, vec!["a".to_owned()]));
    }

    #[test]
    fn only_turns_of_a_minute_are_worth_a_word() {
        let mut alerts = Alerts::default();
        alerts.look(&[], None, at(0, 0));
        let tasks = [
            task("short", State::Finished, at(0, 59)),
            task("long", State::Finished, at(1, 0)),
            task("stopped", State::Interrupted, at(1, 0)),
            task("running", State::Running, at(0, 0)),
            task("calls", State::Idle, at(1, 0)),
            Task {
                id: None,
                ..task("", State::Failed, at(1, 0))
            },
        ];
        assert_eq!(
            told(&alerts.look(&tasks, None, at(1, 1))),
            ["long Finished"]
        );
    }

    #[test]
    fn old_changes_are_learned_in_silence() {
        let mut alerts = Alerts::default();
        alerts.look(&[], None, at(0, 0));
        // The computer slept for three hours.
        let tasks = [
            task("finished", State::Finished, at(177, 59)),
            task("failed", State::Failed, at(60, 0)),
            task("stalled", State::Stalled, at(150, 0)),
            task("new", State::Failed, at(178, 1)),
        ];
        assert_eq!(told(&alerts.look(&tasks, None, at(180, 0))), ["new Failed"]);
        // Some states only begin a while after what they go by.
        let late = [
            task("a", State::Stalled, at(166, 0)),
            task("b", State::Approval, at(178, 50)),
        ];
        let news = alerts.look(&late, None, at(181, 5));
        assert_eq!(told(&news), ["a Stalled", "b Approval"]);
        // Claude Code says when it began to wait. Nothing has to be added.
        let known = |id, since| Task {
            tool: Tool::Claude,
            ..task(id, State::Approval, since)
        };
        let tasks = [known("c", at(181, 0)), known("d", at(181, 10))];
        assert_eq!(told(&alerts.look(&tasks, None, at(183, 5))), ["d Approval"]);
    }

    #[test]
    fn going_back_to_an_earlier_state_is_not_news() {
        let mut alerts = Alerts::default();
        alerts.look(&[], None, at(0, 0));
        let mut say = |state, since, now| {
            let news = alerts.look(&[task("a", state, since)], None, now);
            told(&news).len()
        };
        assert_eq!(say(State::Asking, at(1, 0), at(1, 1)), 1);
        assert_eq!(say(State::Approval, at(1, 5), at(1, 25)), 1);
        assert_eq!(say(State::Asking, at(1, 0), at(1, 30)), 0);
        assert_eq!(say(State::Asking, at(1, 40), at(1, 41)), 1, "a new one");
    }

    #[test]
    fn a_window_warns_once_per_color() {
        let mut alerts = Alerts::default();
        let mut say =
            |windows: &[(u64, f64, i64)]| told(&alerts.look(&[], Some(&quota(windows)), at(1, 0)));
        assert_eq!(say(&[(300, 21.0, 90)]), [""; 0]);
        // It goes by the number on the screen.
        assert_eq!(say(&[(300, 20.9, 90)]), ["300 20.9"]);
        // Another session can still know an older value.
        assert_eq!(say(&[(300, 30.0, 91)]), [""; 0]);
        assert_eq!(say(&[(300, 19.0, 90)]), [""; 0]);
        assert_eq!(say(&[(300, 5.9, 90)]), ["300 5.9"]);
        // The next window starts over.
        assert_eq!(say(&[(300, 100.0, 390)]), [""; 0]);
        assert_eq!(say(&[(300, 20.0, 390)]), ["300 20"]);
        // The one that runs out first is worth the words.
        assert_eq!(say(&[(300, 5.0, 390), (10080, 3.0, 900)]), ["10080 3"]);
        assert_eq!(say(&[(300, 4.0, 390), (10080, 2.0, 900)]), [""; 0]);
    }

    #[test]
    fn a_reset_that_was_worked_out_can_move() {
        let mut alerts = Alerts::default();
        let mut say = |shown: Shown| told(&alerts.look(&[], Some(&shown), at(1, 0))).len();
        assert_eq!(say(guess(Some(40.0), Some(120))), 0);
        assert_eq!(say(guess(Some(18.0), Some(120))), 1);
        // It turned out that the window began earlier.
        assert_eq!(say(guess(Some(18.0), Some(100))), 0);
        // Somebody was at it elsewhere, so nothing is certain any more.
        assert_eq!(say(guess(Some(17.0), None)), 0);
        assert_eq!(say(guess(Some(4.0), None)), 1);
        assert_eq!(say(guess(Some(4.0), None)), 0);
        assert_eq!(say(guess(Some(3.0), Some(110))), 0);
        // Claude says itself when it ends.
        let mut limit = guess(Some(0.0), Some(130));
        limit.windows[0].estimated = false;
        assert_eq!(say(limit), 0);
        // The next one, by its time, by what is left, and after a gap.
        assert_eq!(say(guess(Some(3.0), Some(410))), 1);
        assert_eq!(say(guess(Some(90.0), None)), 0);
        assert_eq!(say(guess(Some(20.0), None)), 1);
        assert_eq!(say(guess(None, None)), 0);
        assert_eq!(say(guess(Some(19.0), None)), 1);
    }

    #[test]
    fn a_refilled_week_can_warn_again_but_an_old_snapshot_cannot() {
        let mut alerts = Alerts::default();
        let mut say = |left, age| {
            let mut shown = guess(Some(left), Some(900));
            shown.windows[0].minutes = 10080;
            shown.age = age;
            alerts.look(&[], Some(&shown), at(1, 0)).alerts.len()
        };
        assert_eq!(say(30.0, Age::Fresh), 0);
        assert_eq!(say(10.0, Age::Behind), 0);
        assert_eq!(say(10.0, Age::Unused), 0);
        assert_eq!(say(10.0, Age::Fresh), 1);
        assert_eq!(say(100.0, Age::Fresh), 0);
        assert_eq!(say(20.0, Age::Fresh), 1);
        assert_eq!(say(19.0, Age::Fresh), 0);
    }

    #[test]
    fn a_warning_says_whose_quota_it_is() {
        let mut alerts = Alerts::default();
        alerts.look(&[], Some(&guess(Some(50.0), None)), at(0, 0));
        let news = alerts.look(&[], Some(&guess(Some(18.0), Some(90))), at(0, 1));
        let alert = serde_json::to_value(&news.alerts[0]).unwrap();
        let resets = serde_json::to_value(at(90, 0)).unwrap();
        assert_eq!(
            alert["quota"],
            serde_json::json!({"tool": "claude", "minutes": 300, "left": 18.0,
                "resets": resets, "estimated": true})
        );
    }
}
