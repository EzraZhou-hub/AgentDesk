//! What is worth a word when it changes, once and not again.
use crate::{
    Tool,
    live::{PATIENCE, QUIET, State, Task},
    quota::{Left, SAME_WINDOW, Shown},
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
    Quota(Left),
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
    /// The worst color of each window by length, and when that window resets.
    limits: HashMap<u64, (Time, u8)>,
    recent: Vec<Alert>,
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
        for window in quota.iter().flat_map(|q| &q.windows) {
            let color = window.left.map_or(0, color);
            // A lower value can come back for a while, a new window starts over.
            let before = self
                .limits
                .get(&window.minutes)
                .filter(|(resets, _)| (window.resets - *resets).num_seconds().abs() <= SAME_WINDOW)
                .map_or(0, |(_, color)| *color);
            let worst = (window.resets, color.max(before));
            self.limits.insert(window.minutes, worst);
            if color > before {
                worse.push(window);
            }
        }
        // Several can change at once. The one that runs out first says enough.
        let left = |window: &&Left| window.left.unwrap_or_default();
        let first = worse.into_iter().min_by(|a, b| left(a).total_cmp(&left(b)));
        if let Some(window) = first.filter(|_| self.started) {
            news.alerts.push(Alert {
                at: now,
                about: About::Quota(window.clone()),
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
            resets: at(resets, 0),
        };
        Shown {
            seen: at(0, 0),
            stale: false,
            windows: windows.iter().map(window).collect(),
        }
    }

    /// The sessions and windows that were worth a word.
    fn told(news: &News) -> Vec<String> {
        let name = |alert: &Alert| match &alert.about {
            About::Task(task) => format!("{} {:?}", task.id.as_ref().unwrap(), task.state),
            About::Quota(window) => format!("{} {}", window.minutes, window.left.unwrap()),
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
}
