//! What Codex is doing right now. Each log feeds in its rows as they are
//! written. Counts, models and folders stay, message text never does.
use crate::{
    Totals, Usage,
    input::{label, time, turn_effort},
    quota::{self, Quota},
};
use chrono::{DateTime, Local, TimeDelta};
use serde::Serialize;
use serde_json::Value;
use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, HashSet},
};

type Time = DateTime<Local>;

/// Finished turns in real logs paused for less than twelve minutes.
const QUIET: TimeDelta = TimeDelta::minutes(15);
/// How long a turn without an end record stays listed after its last row.
const ABANDONED: TimeDelta = TimeDelta::hours(2);
/// How long a finished session stays listed.
const LINGER: TimeDelta = TimeDelta::minutes(30);
const RECENT: TimeDelta = TimeDelta::minutes(5);
const MINUTES: usize = 30;
const CALLS: usize = 10;

/// One finished model call.
#[derive(Clone, Debug, Serialize)]
pub struct Call {
    pub time: Time,
    pub project: Option<String>,
    pub model: Option<String>,
    pub usage: Usage,
    /// Running total of the session, which tells a copied call from a new one.
    #[serde(skip)]
    total: Option<u64>,
    #[serde(skip)]
    context: Option<f64>,
}

struct Turn {
    id: Option<String>,
    started: Time,
    ended: Option<Time>,
    usage: Totals,
}

/// The live state of one session log.
#[derive(Default)]
pub struct Session {
    id: Option<String>,
    project: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    window: Option<u64>,
    total: Option<Usage>,
    turn: Option<Turn>,
    calls: Vec<Call>,
    seen: Option<Time>,
    /// Only the official provider's limits are the subscription's.
    official: bool,
    quota: Quota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Stalled,
    Idle,
}

/// Sessions of one workspace that share a model and reasoning effort.
#[derive(Debug, Serialize)]
pub struct Model {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub state: State,
    /// Start of a running turn, last row of a stalled one, end of a finished one.
    pub since: Time,
    pub sessions: usize,
    /// Unknown for logs that do not record turns.
    pub turn: Option<Totals>,
    pub last: Option<Usage>,
    /// Share of the context window filled by the latest call.
    pub context: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Workspace {
    pub project: Option<String>,
    pub state: State,
    pub since: Time,
    pub models: Vec<Model>,
}

#[derive(Debug, Serialize)]
pub struct Series {
    pub model: Option<String>,
    /// One total per minute, oldest first. The last minute is still open.
    pub minutes: Vec<u128>,
}

#[derive(Debug, Serialize)]
pub struct Live {
    pub now: Time,
    pub today: Totals,
    /// The last five minutes.
    pub recent: Totals,
    pub workspaces: Vec<Workspace>,
    /// Largest first.
    pub chart: Vec<Series>,
    /// Newest first.
    pub calls: Vec<Call>,
}

/// Worth holding in memory: from today, or recent enough to cross midnight.
pub fn current(time: Time, now: Time) -> bool {
    time.date_naive() == now.date_naive() || now - time <= ABANDONED
}

/// When a row was written.
pub fn stamp(row: &[u8]) -> Option<Time> {
    time(&serde_json::from_slice(row).ok()?)
}

impl Session {
    /// Take in one complete row. Returns whether it ended a turn.
    pub fn apply(&mut self, row: &[u8]) -> bool {
        let Ok(row) = serde_json::from_slice::<Value>(row) else {
            return false;
        };
        let at = time(&row);
        self.seen = self.seen.max(at);
        let p = &row["payload"];
        match (row["type"].as_str(), p["type"].as_str(), at) {
            // A forked log can repeat the header of the session it came from.
            (Some("session_meta"), ..) if self.id.is_none() => {
                self.id = label(&p["id"]);
                self.project = label(&p["cwd"]);
                self.official = p["model_provider"] == "openai";
            }
            (Some("turn_context"), ..) => {
                self.project = label(&p["cwd"]);
                self.model = label(&p["model"]);
                self.effort = turn_effort(p);
            }
            (Some("event_msg"), Some("task_started"), Some(started)) => {
                self.window = p["model_context_window"].as_u64().or(self.window);
                self.turn = Some(Turn {
                    id: label(&p["turn_id"]),
                    started,
                    ended: None,
                    usage: Totals::default(),
                });
            }
            (Some("event_msg"), Some("task_complete" | "turn_aborted"), Some(_)) => {
                if let Some(turn) = self.open_turn()
                    && turn
                        .id
                        .as_deref()
                        .zip(p["turn_id"].as_str())
                        .is_none_or(|(a, b)| a == b)
                {
                    turn.ended = at;
                    return true;
                }
            }
            (Some("event_msg"), Some("token_count"), Some(at)) => {
                if self.official
                    && let Some(seen) = quota::reading(&p["rate_limits"], at)
                {
                    self.quota.add(&seen);
                }
                self.count(&p["info"], at);
            }
            _ => {}
        }
        false
    }

    fn open_turn(&mut self) -> Option<&mut Turn> {
        self.turn.as_mut().filter(|t| t.ended.is_none())
    }

    fn count(&mut self, info: &Value, time: Time) {
        let read = |key: &str| {
            serde_json::from_value::<Usage>(info[key].clone())
                .ok()
                .filter(|u| u.validate().is_ok())
        };
        let total = read("total_token_usage");
        let before = self.total;
        self.total = total.or(before);
        // Codex writes the same counts again when only the rate limits changed.
        if total.is_some() && total == before {
            return;
        }
        let last = read("last_token_usage").or_else(|| total?.delta(before?).ok());
        let Some((usage, tokens)) = last.and_then(|u| u.total().map(|n| (u, n))) else {
            return;
        };
        if tokens == 0 {
            return;
        }
        self.window = info["model_context_window"].as_u64().or(self.window);
        if let Some(turn) = self.open_turn() {
            turn.usage.add(usage);
        }
        self.calls.push(Call {
            time,
            project: self.project.clone(),
            model: self.model.clone(),
            usage,
            total: total.and_then(Usage::total),
            context: self
                .window
                .filter(|n| *n > 0)
                .map(|n| tokens as f64 / n as f64),
        });
    }

    /// Whether the log was written to recently.
    pub fn active(&self, now: Time) -> bool {
        self.seen.is_some_and(|t| current(t, now))
    }

    /// Hand over the quota readings taken in since the last call.
    pub fn take_quota(&mut self) -> Quota {
        std::mem::take(&mut self.quota)
    }

    /// Forget calls that no view needs any more.
    pub fn prune(&mut self, now: Time) {
        self.calls.retain(|c| current(c.time, now));
    }

    /// What to list for this session, if anything, and since when.
    fn state(&self, now: Time) -> Option<(State, Time)> {
        let turn = self.turn.as_ref();
        if let Some(turn) = turn.filter(|t| t.ended.is_none()) {
            let seen = self.seen.unwrap_or(turn.started);
            return match now - seen {
                pause if pause <= QUIET => Some((State::Running, turn.started)),
                pause if pause <= ABANDONED => Some((State::Stalled, seen)),
                _ => None,
            };
        }
        // Opening an old session writes settings. Only turns and calls are activity.
        let call = self.calls.last().map(|c| c.time);
        let last = call.max(turn.and_then(|t| t.ended))?;
        (now - last <= LINGER).then_some((State::Idle, last))
    }
}

/// Running first and the longest one on top, so that rows keep their place
/// while their numbers move. Everything else by latest activity.
fn order(a: (State, Time), b: (State, Time)) -> Ordering {
    a.0.cmp(&b.0).then_with(|| match a.0 {
        State::Running => a.1.cmp(&b.1),
        State::Stalled | State::Idle => b.1.cmp(&a.1),
    })
}

struct Entry<'a> {
    at: (State, Time),
    session: &'a Session,
}

fn describe(model: &Option<String>, effort: &Option<String>, mut entries: Vec<Entry>) -> Model {
    entries.sort_by(|a, b| order(a.at, b.at));
    let (state, since) = entries[0].at;
    // Parallel turns add up. Otherwise the latest session speaks for the model.
    if state == State::Running {
        entries.retain(|e| e.at.0 == state);
    } else {
        entries.truncate(1);
    }
    let mut turn: Option<Totals> = None;
    for open in entries.iter().filter_map(|e| e.session.turn.as_ref()) {
        turn.get_or_insert_default().add(open.usage);
    }
    let last = entries
        .iter()
        .filter_map(|e| e.session.calls.last())
        .max_by_key(|c| c.time);
    Model {
        model: model.clone(),
        reasoning_effort: effort.clone(),
        state,
        since,
        sessions: entries.len(),
        turn,
        last: last.map(|c| c.usage),
        context: last.and_then(|c| c.context),
    }
}

fn sum<'a>(calls: impl Iterator<Item = &'a &'a Call>) -> Totals {
    let mut totals = Totals::default();
    for call in calls {
        totals.add(call.usage);
    }
    totals
}

/// One picture of every session at a given moment.
pub fn summarize<'a>(sessions: impl IntoIterator<Item = &'a Session>, now: Time) -> Live {
    let mut sessions: Vec<_> = sessions.into_iter().collect();
    sessions.sort_by_key(|s| Reverse(s.seen));

    // A copied log repeats calls that another log already holds.
    let mut known = HashSet::new();
    let mut calls: Vec<&Call> = sessions
        .iter()
        .flat_map(|s| s.calls.iter().map(|c| (&s.id, c)))
        .filter(|(id, c)| current(c.time, now) && known.insert((*id, c.time, c.total)))
        .map(|(_, c)| c)
        .collect();
    calls.sort_by_key(|c| Reverse(c.time));

    // A session can go on in a second log. The latest one speaks for it.
    let mut ids = HashSet::new();
    let mut spaces: BTreeMap<_, BTreeMap<_, Vec<Entry>>> = BTreeMap::new();
    for session in sessions {
        if session.id.is_some() && !ids.insert(&session.id) {
            continue;
        }
        if let Some(at) = session.state(now) {
            spaces
                .entry(&session.project)
                .or_default()
                .entry((&session.model, &session.effort))
                .or_default()
                .push(Entry { at, session });
        }
    }
    let mut workspaces: Vec<_> = spaces
        .into_iter()
        .map(|(project, models)| {
            let mut models: Vec<_> = models
                .into_iter()
                .map(|((model, effort), entries)| describe(model, effort, entries))
                .collect();
            models.sort_by(|a, b| order((a.state, a.since), (b.state, b.since)));
            Workspace {
                project: project.clone(),
                state: models[0].state,
                since: models[0].since,
                models,
            }
        })
        .collect();
    workspaces.sort_by(|a, b| order((a.state, a.since), (b.state, b.since)));

    let minute = |t: Time| t.timestamp().div_euclid(60);
    let mut chart: BTreeMap<_, Vec<u128>> = BTreeMap::new();
    for call in &calls {
        // A clock that runs slightly behind puts the newest call in this minute.
        let age = (minute(now) - minute(call.time)).max(0) as usize;
        if let Some(slot) = (MINUTES - 1).checked_sub(age) {
            chart.entry(&call.model).or_insert_with(|| vec![0; MINUTES])[slot] +=
                u128::from(call.usage.total().unwrap_or_default());
        }
    }
    let mut chart: Vec<_> = chart
        .into_iter()
        .map(|(model, minutes)| Series {
            model: model.clone(),
            minutes,
        })
        .collect();
    chart.sort_by_key(|s| Reverse(s.minutes.iter().sum::<u128>()));
    Live {
        now,
        today: sum(calls
            .iter()
            .filter(|c| c.time.date_naive() == now.date_naive())),
        recent: sum(calls.iter().filter(|c| now - c.time <= RECENT)),
        workspaces,
        chart,
        calls: calls.into_iter().take(CALLS).cloned().collect(),
    }
}
