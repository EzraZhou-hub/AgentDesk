//! What Codex and Claude Code are doing right now. Each log feeds in its rows as
//! they are written. Counts, models and folders stay, message text never does.
mod claude;

pub use claude::{Doing, Open, Program};

use crate::{
    Tool, Totals, Usage,
    input::{label, time, turn_effort},
    quota::{self, Quota, claude::Answers},
};
use chrono::{DateTime, Local, TimeDelta};
use serde::Serialize;
use serde_json::Value;
use std::{
    cmp::{Ordering, Reverse},
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

type Time = DateTime<Local>;

/// Finished turns in real logs paused for less than twelve minutes.
pub(crate) const QUIET: TimeDelta = TimeDelta::minutes(15);
/// Codex does not log that it asks for approval. A call that can need it and
/// has had no result for this long is probably waiting for the user.
pub(crate) const PATIENCE: TimeDelta = TimeDelta::seconds(20);
/// Claude Code does tell. Whoever approves within this time needs no word.
const MOMENT: TimeDelta = TimeDelta::seconds(5);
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
    pub tool: Tool,
    pub time: Time,
    pub project: Option<String>,
    pub model: Option<String>,
    pub usage: Usage,
    /// The answer it brought, if the log names it.
    #[serde(skip)]
    id: Option<String>,
    /// The row names another session than its log.
    #[serde(skip)]
    moved: bool,
    /// Running total of the session, which tells a copied call from a new one.
    #[serde(skip)]
    total: Option<u64>,
    #[serde(skip)]
    context: Option<f64>,
}

/// The program a session was opened in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    Desktop,
    Cli,
    Editor,
    #[default]
    Unknown,
}

/// What a session is doing, from what needs the user most to what is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A guess for Codex, see `PATIENCE`.
    Approval,
    /// A question without an answer.
    Asking,
    Failed,
    Running,
    /// A guess too: no end record, and nothing new for a while.
    Stalled,
    Interrupted,
    Finished,
    /// Only calls are known, as in logs that do not record turns.
    Idle,
}

/// Why a turn failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Quota,
    Context,
    Network,
    Login,
    Busy,
    Other,
}

struct End {
    at: Time,
    state: State,
    failure: Option<Failure>,
    /// When a limit that it ran into is lifted.
    resets: Option<Time>,
}

impl End {
    fn new(at: Time, state: State) -> Self {
        Self {
            at,
            state,
            failure: None,
            resets: None,
        }
    }
}

struct Turn {
    id: Option<String>,
    started: Time,
    end: Option<End>,
    usage: Totals,
}

/// A call that cannot go on, or not well, without the user.
struct Pending {
    call: String,
    since: Time,
    /// `Approval` or `Asking`.
    state: State,
}

/// The live state of one session log.
#[derive(Default)]
pub struct Session {
    tool: Tool,
    /// Where the log is. Only passed on.
    log: Option<PathBuf>,
    id: Option<String>,
    name: Option<String>,
    /// The session this one helps, as reviewers and subagents do.
    parent: Option<String>,
    client: Client,
    opened: Option<Time>,
    /// The user approves calls, not a reviewer and not nobody.
    approves: bool,
    pending: Vec<Pending>,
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
    answers: Answers,
    program: Program,
    reader: claude::Reader,
}

/// A session, or its helpers that share a model and reasoning effort.
#[derive(Clone, Debug, Serialize)]
pub struct Model {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub state: State,
    /// As in `Task`.
    pub since: Time,
    pub sessions: usize,
    /// Unknown for logs that do not record turns.
    pub turn: Option<Totals>,
    pub last: Option<Usage>,
    /// Share of the context window filled by the latest call.
    pub context: Option<f64>,
}

/// One session with everything that works for it.
#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub tool: Tool,
    /// Unknown for a helper whose own session is not listed.
    pub id: Option<String>,
    pub client: Client,
    pub project: Option<String>,
    /// Tells the sessions of one project apart.
    pub opened: Option<Time>,
    /// What the tool calls it. That comes from the conversation, so it is only
    /// there if the user wants to see it.
    pub name: Option<String>,
    pub log: Option<PathBuf>,
    /// The program that has it open, if known.
    pub pid: Option<u32>,
    pub state: State,
    /// When the call or question came that waits, when a running turn started,
    /// when a stalled one was last heard of, or when the turn ended.
    pub since: Time,
    /// Start of the latest turn.
    pub started: Option<Time>,
    /// When the last row was written.
    pub seen: Time,
    pub failure: Option<Failure>,
    /// When the limit is lifted that it failed for.
    pub resets: Option<Time>,
    /// The session itself, then its helpers.
    pub models: Vec<Model>,
}

#[derive(Debug, Serialize)]
pub struct Series {
    pub tool: Tool,
    pub model: Option<String>,
    /// One total per minute, oldest first. The last minute is still open.
    pub minutes: Vec<u128>,
}

/// What one tool has of the totals.
#[derive(Debug, Serialize)]
pub struct Part {
    pub tool: Tool,
    pub today: Totals,
    pub recent: Totals,
}

#[derive(Debug, Serialize)]
pub struct Live {
    pub now: Time,
    pub today: Totals,
    /// The last five minutes.
    pub recent: Totals,
    pub split: Vec<Part>,
    /// Those that need the user first.
    pub tasks: Vec<Task>,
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

fn client(meta: &Value) -> Client {
    let originator = meta["originator"].as_str().unwrap_or_default();
    match originator {
        "codex_vscode" => Client::Editor,
        "codex_cli_rs" | "codex-tui" | "codex_exec" => Client::Cli,
        _ if originator.starts_with("Codex ") => Client::Desktop,
        _ if meta["source"] == "cli" || meta["source"] == "exec" => Client::Cli,
        _ => Client::Unknown,
    }
}

/// What a call can be waiting for.
fn needs(call: &Value) -> Option<State> {
    let name = call["name"].as_str()?;
    if name.starts_with("request_user_input") {
        return Some(State::Asking);
    }
    let text = call["arguments"].as_str().or(call["input"].as_str());
    let asks = matches!(name, "apply_patch" | "request_permissions")
        || ["require_escalated", "tools.apply_patch", "*** Begin Patch"]
            .iter()
            .any(|mark| text.unwrap_or_default().contains(mark));
    asks.then_some(State::Approval)
}

fn failure(info: &Value) -> Failure {
    // A code that comes with details is the only key of an object.
    let key = || info.as_object()?.keys().next().map(String::as_str);
    match info.as_str().or_else(key).unwrap_or_default() {
        "usage_limit_exceeded" | "session_budget_exceeded" => Failure::Quota,
        code if code.ends_with("spend_limit_exceeded") => Failure::Quota,
        "context_window_exceeded" => Failure::Context,
        "http_connection_failed"
        | "response_stream_connection_failed"
        | "response_stream_disconnected"
        | "response_too_many_failed_attempts" => Failure::Network,
        "unauthorized" => Failure::Login,
        "rate_limit_exceeded"
        | "server_overloaded"
        | "internal_server_error"
        | "flex_unavailable"
        | "policy_capacity_unavailable" => Failure::Busy,
        _ => Failure::Other,
    }
}

impl Session {
    /// A session of Codex. Its log names it in the first row.
    pub fn codex(log: &Path) -> Self {
        Self {
            log: Some(log.to_owned()),
            ..Self::default()
        }
    }

    /// Take in one complete row. Returns whether it ended a turn.
    pub fn apply(&mut self, row: &[u8]) -> bool {
        let Ok(row) = serde_json::from_slice::<Value>(row) else {
            return false;
        };
        let at = time(&row);
        self.seen = self.seen.max(at);
        if self.tool == Tool::Claude {
            return self.read_claude(&row, at);
        }
        let p = &row["payload"];
        match (row["type"].as_str(), p["type"].as_str(), at) {
            // A forked log can repeat the header of the session it came from.
            (Some("session_meta"), ..) if self.id.is_none() => {
                self.id = label(&p["id"]);
                self.parent = label(&p["parent_thread_id"]);
                self.client = client(p);
                self.opened = time(p).or(at);
                self.project = label(&p["cwd"]);
                self.official = p["model_provider"] == "openai";
            }
            (Some("turn_context"), ..) => {
                self.project = label(&p["cwd"]);
                self.model = label(&p["model"]);
                self.effort = turn_effort(p);
                let (policy, reviewer) = (&p["approval_policy"], &p["approvals_reviewer"]);
                self.approves = !policy.is_null()
                    && policy != "never"
                    && (reviewer.is_null() || reviewer == "user");
            }
            (Some("event_msg"), Some("task_started"), Some(started)) => {
                self.window = p["model_context_window"].as_u64().or(self.window);
                self.pending.clear();
                self.turn = Some(Turn {
                    id: label(&p["turn_id"]),
                    started,
                    end: None,
                    usage: Totals::default(),
                });
            }
            (Some("event_msg"), Some(kind @ ("task_complete" | "turn_aborted")), Some(at)) => {
                if let Some(turn) = self.open_turn()
                    && turn
                        .id
                        .as_deref()
                        .zip(p["turn_id"].as_str())
                        .is_none_or(|(a, b)| a == b)
                {
                    let (state, failure) = if p["reason"] == "budget_limited" {
                        (State::Failed, Some(Failure::Quota))
                    } else if kind == "turn_aborted" {
                        (State::Interrupted, None)
                    } else if p["error"].is_null() {
                        (State::Finished, None)
                    } else {
                        let info = &p["error"]["codex_error_info"];
                        (State::Failed, Some(failure(info)))
                    };
                    turn.end = Some(End {
                        failure,
                        ..End::new(at, state)
                    });
                    // A question can still be answered after a normal end.
                    self.pending
                        .retain(|c| c.state == State::Asking && state == State::Finished);
                    return true;
                }
            }
            (Some("response_item"), Some("function_call" | "custom_tool_call"), Some(since)) => {
                if let Some(state) = needs(p)
                    && (self.approves || state == State::Asking)
                    && self.open_turn().is_some()
                {
                    let call = label(&p["call_id"]).unwrap_or_default();
                    self.pending.push(Pending { call, since, state });
                }
            }
            (
                Some("response_item"),
                Some("function_call_output" | "custom_tool_call_output"),
                _,
            ) => {
                // Codex can go on while a question it could show stays open.
                let output = p["output"].as_str().unwrap_or_default();
                let shown = serde_json::from_str::<Value>(output)
                    .is_ok_and(|answer| answer["accepted"] == true);
                self.pending.retain(|c| {
                    p["call_id"] != c.call.as_str() || c.state == State::Asking && shown
                });
            }
            (Some("event_msg"), Some("user_message"), _) => self.answered(),
            (Some("event_msg"), Some("item_completed"), _)
                if p["item"]["type"] == "UserMessage" =>
            {
                self.answered();
            }
            (Some("event_msg"), Some("token_count"), Some(at)) => {
                let called = self.count(&p["info"], at);
                if self.official {
                    match quota::reading(&p["rate_limits"], at) {
                        Some(seen) => self.quota.add(&seen),
                        None if called => self.quota.miss(at),
                        None => {}
                    }
                }
            }
            _ => {}
        }
        false
    }

    fn open_turn(&mut self) -> Option<&mut Turn> {
        self.turn.as_mut().filter(|t| t.end.is_none())
    }

    /// The user has written something, which settles every question.
    fn answered(&mut self) {
        self.pending.retain(|c| c.state != State::Asking);
    }

    /// Since when the longest wait of a kind has been going on.
    fn waiting(&self, state: State) -> Option<Time> {
        let calls = self.pending.iter().filter(|c| c.state == state);
        calls.map(|c| c.since).min()
    }

    /// Returns whether it was a new call.
    fn count(&mut self, info: &Value, time: Time) -> bool {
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
            return false;
        }
        let last = read("last_token_usage").or_else(|| total?.delta(before?).ok());
        let Some((usage, tokens)) = last.and_then(|u| u.total().map(|n| (u, n))) else {
            return false;
        };
        if tokens == 0 {
            return false;
        }
        self.window = info["model_context_window"].as_u64().or(self.window);
        if let Some(turn) = self.open_turn() {
            turn.usage.add(usage);
        }
        self.calls.push(Call {
            tool: Tool::Codex,
            time,
            project: self.project.clone(),
            model: self.model.clone(),
            usage,
            id: None,
            moved: false,
            total: total.and_then(Usage::total),
            context: self
                .window
                .filter(|n| *n > 0)
                .map(|n| tokens as f64 / n as f64),
        });
        true
    }

    /// Whether the log was written to recently, or will be before long.
    pub fn active(&self, now: Time) -> bool {
        let open = self.turn.as_ref().is_some_and(|t| t.end.is_none());
        open && matches!(self.program, Program::Open(_))
            || self.seen.is_some_and(|t| current(t, now))
    }

    /// Hand over the quota readings taken in since the last call.
    pub fn take_quota(&mut self) -> Quota {
        std::mem::take(&mut self.quota)
    }

    /// The same for when Claude Code answered, which its quota depends on.
    pub fn take_answers(&mut self) -> Answers {
        std::mem::take(&mut self.answers)
    }

    /// Forget calls that no view needs any more.
    pub fn prune(&mut self, now: Time) {
        self.calls.retain(|c| current(c.time, now));
    }

    /// What to list for this session, if anything, and since when.
    fn state(&self, now: Time) -> Option<(State, Time)> {
        // Opening an old session writes settings. Only turns and calls are activity.
        let call = self.calls.last().map(|c| c.time);
        let Some(turn) = &self.turn else {
            let last = call.filter(|t| now - *t <= LINGER)?;
            return Some((State::Idle, last));
        };
        let patience = match self.tool {
            Tool::Codex => PATIENCE,
            Tool::Claude => MOMENT,
        };
        let due = |at: &(State, Time)| at.0 != State::Approval || now - at.1 >= patience;
        let waits = |state| self.waiting(state).map(|t| (state, t)).filter(due);
        let asking = waits(State::Asking);
        // A helper has no program of its own. The session asks the user for it.
        let (program, told) = match self.program {
            Program::Open(_) if self.parent.is_some() => (Program::Unknown, None),
            program => (program, self.told().filter(due)),
        };
        if let Some(end) = &turn.end {
            let last = call.max(Some(end.at))?;
            let after = (now - last <= LINGER).then(|| asking.unwrap_or((end.state, end.at)));
            return told.filter(|(_, since)| *since > end.at).or(after);
        }

        let waiting = waits(State::Approval).or(asking).or(told);
        let running = (State::Running, turn.started);
        let seen = self.seen.unwrap_or(turn.started);
        let stopped = |since| (now - since <= LINGER).then_some((State::Interrupted, since));
        match program {
            Program::Gone => stopped(seen),
            // It was opened again since. The program that ran the turn is gone.
            Program::Open(open) if seen < open.opened => told.or(stopped(seen)),
            Program::Open(open) => {
                // The status can be a moment behind the log.
                let since = seen.max(open.since);
                let idle = open.doing == Doing::Idle && now - since > PATIENCE;
                if idle && waiting.is_none() {
                    stopped(since)
                } else {
                    waiting.or(Some(running))
                }
            }
            Program::Unknown => match now - seen {
                pause if pause > ABANDONED => None,
                pause if pause > QUIET => waiting.or(Some((State::Stalled, seen))),
                _ => waiting.or(Some(running)),
            },
        }
    }
}

/// The longest wait and the longest running turn come first, so that rows keep
/// their place while their numbers move. Everything else by latest activity.
fn order(a: (State, Time), b: (State, Time)) -> Ordering {
    a.0.cmp(&b.0).then_with(|| match a.0 {
        State::Approval | State::Asking | State::Running => a.1.cmp(&b.1),
        _ => b.1.cmp(&a.1),
    })
}

struct Entry<'a> {
    at: (State, Time),
    session: &'a Session,
}

/// One row for sessions with the same model and effort.
fn describe(mut entries: Vec<Entry>) -> Model {
    entries.sort_by(|a, b| order(a.at, b.at));
    let first = entries[0].session;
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
        model: first.model.clone(),
        reasoning_effort: first.effort.clone(),
        state,
        since,
        sessions: entries.len(),
        turn,
        last: last.map(|c| c.usage),
        context: last.and_then(|c| c.context),
    }
}

fn task(main: Entry, helpers: Vec<Entry>) -> Task {
    let Entry { mut at, session } = main;
    let mut groups: BTreeMap<_, Vec<Entry>> = BTreeMap::new();
    for helper in helpers {
        // The user answers a helper in the session it works for.
        if helper.at.0 <= State::Asking && order(helper.at, at).is_lt() {
            at = helper.at;
        }
        let key = (&helper.session.model, &helper.session.effort);
        groups.entry(key).or_default().push(helper);
    }
    let turn = session.turn.as_ref();
    let end = turn.and_then(|t| t.end.as_ref());
    let mut others: Vec<_> = groups.into_values().map(describe).collect();
    others.sort_by(|a, b| order((a.state, a.since), (b.state, b.since)));
    let mut models = vec![describe(vec![main])];
    models.append(&mut others);
    // Claude Code can end a turn while helpers go on in the background. What
    // they bring starts the next one.
    if session.tool == Tool::Claude
        && at.0 == State::Finished
        && models.iter().any(|m| m.state == State::Running)
        && let Some(turn) = turn
    {
        at = (State::Running, turn.started);
    }
    Task {
        tool: session.tool,
        id: session.id.clone().filter(|_| session.parent.is_none()),
        client: session.client,
        project: session.project.clone(),
        opened: session.opened,
        name: session.name.clone(),
        log: session.log.clone(),
        pid: match session.program {
            Program::Open(open) => Some(open.pid),
            _ => None,
        },
        state: at.0,
        since: at.1,
        started: turn.map(|t| t.started),
        seen: session.seen.unwrap_or(at.1),
        failure: end.and_then(|e| e.failure),
        resets: end.and_then(|e| e.resets),
        models,
    }
}

/// Every session that is worth a row, with its helpers.
fn list(sessions: &[&Session], now: Time) -> Vec<Task> {
    let parents: HashMap<_, _> = sessions
        .iter()
        .filter_map(|s| s.id.as_deref().zip(s.parent.as_deref()))
        .collect();
    // Helpers can have helpers. Damaged logs could name each other forever.
    let root = |session: &Session| {
        let mut id = session.parent.as_deref()?;
        for _ in 0..=parents.len() {
            match parents.get(id) {
                Some(next) => id = next,
                None => return Some(id.to_owned()),
            }
        }
        None
    };
    let (mut mains, mut helpers) = (Vec::new(), Vec::new());
    for session in sessions {
        if let Some(at) = session.state(now)
            && !session.copied(sessions)
        {
            let entry = Entry { at, session };
            match session.parent {
                None => mains.push((entry, Vec::new())),
                Some(_) => helpers.push(entry),
            }
        }
    }
    let mut alone = Vec::new();
    for helper in helpers {
        let id = root(helper.session);
        let main = mains
            .iter_mut()
            .find(|(main, _)| id.is_some() && main.session.id == id);
        match main {
            Some((_, group)) => group.push(helper),
            None => alone.push((helper, Vec::new())),
        }
    }
    mains.append(&mut alone);
    let mut tasks: Vec<_> = mains.into_iter().map(|(m, h)| task(m, h)).collect();
    tasks.sort_by(|a, b| order((a.state, a.since), (b.state, b.since)));
    tasks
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
        .flat_map(|s| s.calls.iter().map(|c| (c.id.as_ref().or(s.id.as_ref()), c)))
        .filter(|(id, c)| current(c.time, now) && known.insert((*id, c.time, c.total)))
        .map(|(_, c)| c)
        .collect();
    calls.sort_by_key(|c| Reverse(c.time));

    // A session can go on in a second log. The latest one speaks for it.
    let mut ids = HashSet::new();
    sessions.retain(|s| s.id.is_none() || ids.insert(&s.id));
    let tasks = list(&sessions, now);

    let minute = |t: Time| t.timestamp().div_euclid(60);
    let mut chart: BTreeMap<_, Vec<u128>> = BTreeMap::new();
    for call in &calls {
        // A clock that runs slightly behind puts the newest call in this minute.
        let age = (minute(now) - minute(call.time)).max(0) as usize;
        if let Some(slot) = (MINUTES - 1).checked_sub(age) {
            let key = (call.tool, &call.model);
            chart.entry(key).or_insert_with(|| vec![0; MINUTES])[slot] +=
                u128::from(call.usage.total().unwrap_or_default());
        }
    }
    let mut chart: Vec<_> = chart
        .into_iter()
        .map(|((tool, model), minutes)| Series {
            tool,
            model: model.clone(),
            minutes,
        })
        .collect();
    chart.sort_by_key(|s| Reverse(s.minutes.iter().sum::<u128>()));
    let part = |tool| {
        let own = || calls.iter().filter(move |c| c.tool == tool);
        Part {
            tool,
            today: sum(own().filter(|c| c.time.date_naive() == now.date_naive())),
            recent: sum(own().filter(|c| now - c.time <= RECENT)),
        }
    };
    let split = vec![part(Tool::Codex), part(Tool::Claude)];
    let (mut today, mut recent) = (Totals::default(), Totals::default());
    for part in &split {
        today.add(part.today);
        recent.add(part.recent);
    }
    Live {
        now,
        today,
        recent,
        split,
        tasks,
        chart,
        calls: calls.into_iter().take(CALLS).cloned().collect(),
    }
}
