//! The rows of Claude Code, and what it says itself of the sessions it has open.
use super::{Call, Client, End, Failure, Pending, Session, State, Time, Turn, steps::Work};
use crate::{
    Tool, Totals, Usage,
    claude::{self, NO_MODEL},
    input::label,
};
use chrono::{DateTime, Local};
use serde_json::Value;
use std::path::Path;

/// The rows of one answer are close to each other.
const NEAR: usize = 50;

/// What Claude Code says that it is doing in a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Busy,
    /// Ready for the next prompt.
    Idle,
    Approval,
    Asking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    pub pid: u32,
    pub opened: Time,
    pub doing: Doing,
    pub since: Time,
}

/// What is known of the program that has a session open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    /// Not every program says so, and Codex never does.
    #[default]
    Unknown,
    Open(Open),
    /// It was there and is not any more.
    Gone,
}

/// What has to be remembered from one row to the next.
#[derive(Default)]
pub(super) struct Reader {
    /// Whether the user wants to see what the session is called, and its steps.
    names: bool,
    cwd: Option<String>,
    /// The id of the latest answer.
    answer: Option<String>,
    /// The call that a helper ends with.
    handback: Option<String>,
    /// Something that can lead to an answer without being a prompt, and whether
    /// that goes on with the work. After a command of the user it does not.
    cue: Option<(Time, bool)>,
    /// When the user last answered a question or a plan.
    settled: Option<Time>,
}

fn client(entrypoint: &str) -> Client {
    match entrypoint {
        "claude-desktop" => Client::Desktop,
        "cli" | "sdk-cli" => Client::Cli,
        _ if entrypoint.contains("vscode") || entrypoint.contains("jetbrains") => Client::Editor,
        _ => Client::Unknown,
    }
}

/// How many tokens a model can take in. The logs do not say, so this only names
/// models where it is the same for everybody.
fn window(model: &str) -> Option<u64> {
    const MILLION: [&str; 4] = [
        "claude-fable-5",
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-haiku-5",
    ];
    if MILLION.iter().any(|name| model.starts_with(name)) {
        Some(1_000_000)
    } else {
        model.starts_with("claude-haiku-4-5").then_some(200_000)
    }
}

/// Why the program had to write a message in place of the model, if it had to.
fn failure(row: &Value) -> Option<Failure> {
    let text = |key: &str| row[key].as_str().unwrap_or_default();
    let (error, code) = (text("error"), text("apiError"));
    if error.is_empty() && code.is_empty() && row["isApiErrorMessage"] != true {
        return None;
    }
    let has = |word: &str| error.contains(word) || code.contains(word);
    Some(
        if ["usage_limit", "credit", "billing"].into_iter().any(has) {
            Failure::Quota
        } else if ["too_long", "context"].into_iter().any(has) {
            Failure::Context
        } else if has("connection") {
            Failure::Network
        } else if ["authentication", "oauth"].into_iter().any(has) {
            Failure::Login
        } else if ["rate_limit", "overloaded", "server_error"]
            .into_iter()
            .any(has)
        {
            Failure::Busy
        } else {
            Failure::Other
        },
    )
}

pub(super) fn blocks(content: &Value) -> &[Value] {
    content.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The text of a message, or the first one of several.
pub(super) fn text(content: &Value) -> &str {
    let first = || blocks(content).iter().find_map(|b| b["text"].as_str());
    content.as_str().or_else(first).unwrap_or_default()
}

impl Session {
    /// A session of Claude Code. Its log says who it is by its place, and can be
    /// younger than its first rows if the session was forked.
    pub fn claude(log: &Path, created: Option<Time>, names: bool) -> Self {
        let name = log.file_stem().and_then(|name| name.to_str());
        let parent = claude::helped(log);
        Self {
            tool: Tool::Claude,
            log: Some(log.to_owned()),
            // Forks take the logs of helpers along, under the same names.
            id: name.map(|name| match parent {
                Some(parent) => format!("{parent}/{name}"),
                None => name.to_owned(),
            }),
            parent: parent.map(str::to_owned),
            opened: created,
            work: Work::new(names),
            reader: Reader {
                names,
                ..Reader::default()
            },
            ..Self::default()
        }
    }

    /// Take in what the program says of this session, or of the one it helps.
    pub fn note(&mut self, program: Program) {
        self.program = match (self.program, program) {
            (Program::Open(_) | Program::Gone, Program::Unknown) => Program::Gone,
            (_, program) => program,
        };
    }

    /// What the program says that it needs the user for.
    pub(super) fn told(&self) -> Option<(State, Time)> {
        let Program::Open(open) = self.program else {
            return None;
        };
        // It can be a moment behind the log.
        if self.reader.settled.is_some_and(|t| open.since <= t) {
            return None;
        }
        match open.doing {
            Doing::Approval => Some((State::Approval, open.since)),
            Doing::Asking => Some((State::Asking, open.since)),
            Doing::Busy | Doing::Idle => None,
        }
    }

    /// The session that the program would name.
    pub fn opened_as(&self) -> Option<&str> {
        self.parent.as_deref().or(self.id.as_deref())
    }

    pub(super) fn read_claude(&mut self, row: &Value, at: Option<Time>) -> bool {
        if self.reader.names && row["type"] == "custom-title" {
            self.name = label(&row["customTitle"]).map(|name| name.trim().to_owned());
        }
        let Some(at) = at else {
            return false;
        };
        self.opened.get_or_insert(at);
        let kind = row["type"].as_str();
        if !matches!(kind, Some("user" | "assistant")) {
            return false;
        }
        if let Some(name) = row["entrypoint"].as_str() {
            self.client = client(name);
        }
        let cwd = row["cwd"].as_str().filter(|cwd| !cwd.is_empty());
        if cwd.is_some() && cwd != self.reader.cwd.as_deref() {
            let log = self.log.as_deref().unwrap_or(Path::new(""));
            self.project = cwd.map(|cwd| claude::project(cwd, log));
            self.reader.cwd = cwd.map(str::to_owned);
        }
        if kind == Some("user") {
            self.user(row, at)
        } else {
            self.answered_by_model(row, at)
        }
    }

    fn start(&mut self, at: Time, goes_on: bool) {
        self.pending.clear();
        self.work.begin(goes_on);
        self.reader.cue = None;
        if self.program == Program::Gone {
            self.program = Program::Unknown;
        }
        self.turn = Some(Turn {
            id: None,
            started: at,
            end: None,
            usage: Totals::default(),
        });
    }

    /// Returns whether there was anything to end.
    fn end(&mut self, end: End) -> bool {
        self.pending.clear();
        self.work.stop();
        let Some(turn) = self.open_turn() else {
            return false;
        };
        turn.end = Some(end);
        true
    }

    fn user(&mut self, row: &Value, at: Time) -> bool {
        let content = &row["message"]["content"];
        let says = text(content).trim_start();
        if says.starts_with("[Request interrupted by user") {
            return self.end(End::new(at, State::Interrupted));
        }
        let mut results = blocks(content)
            .iter()
            .filter(|b| b["type"] == "tool_result")
            .peekable();
        if results.peek().is_some() {
            for result in results {
                let call = result["tool_use_id"].as_str().unwrap_or_default();
                let worked = result["is_error"] != true;
                self.work.result(call, worked, text(&result["content"]), at);
                if self.pending.extract_if(.., |c| c.call == call).count() > 0 {
                    self.reader.settled = Some(at);
                }
                if self.reader.handback.as_deref() == Some(call) {
                    return self.end(End::new(at, State::Finished));
                }
            }
            return false;
        }
        // Commands and notes of the program itself. Some of them are for the
        // model, which only its answer tells.
        let command = ["<command-", "<local-command-", "<bash-"]
            .iter()
            .any(|tag| says.starts_with(tag));
        let note = command || row["isMeta"] == true || row["isCompactSummary"] == true;
        if !note {
            // Something that it left to itself is ready. The work goes on.
            self.start(at, says.starts_with("<task-notification>"));
        } else if self.open_turn().is_none() {
            // What a command stands for comes as a note as well.
            let goes_on = !command && self.reader.cue.is_none_or(|(_, goes_on)| goes_on);
            self.reader.cue = Some((at, goes_on));
        }
        false
    }

    fn answered_by_model(&mut self, row: &Value, at: Time) -> bool {
        let message = &row["message"];
        let stop = message["stop_reason"].as_str().unwrap_or_default();
        if message["model"] == NO_MODEL {
            // With any other stop reason it goes on to try again.
            let failure = failure(row).filter(|_| stop == "stop_sequence");
            let Some(failure) = failure else {
                return false;
            };
            let limit = &row["quotaLimits"];
            let resets = limit["resetsAt"].as_i64();
            if let Some(resets) = resets.filter(|_| limit["rateLimitType"] == "five_hour") {
                self.answers.limit(resets);
            }
            return self.end(End {
                failure: Some(failure),
                resets: resets
                    .and_then(|t| DateTime::from_timestamp(t, 0))
                    .map(|t| t.with_timezone(&Local)),
                ..End::new(at, State::Failed)
            });
        }
        let id = label(&message["id"]);
        let more = id.is_some() && id == self.reader.answer;
        self.reader.answer.clone_from(&id);
        if self.open_turn().is_none() && !more {
            match (self.reader.cue, &mut self.turn) {
                // Something kept it from ending there.
                (None, Some(turn)) => turn.end = None,
                (cue, _) => {
                    let (at, goes_on) = cue.unwrap_or((at, false));
                    self.start(at, goes_on);
                }
            }
        }
        self.model = label(&message["model"]);
        self.effort = label(&row["effort"]);
        if let Some(id) = id
            && let Some((usage, _)) = claude::usage(&message["usage"])
        {
            let moved = row["sessionId"].as_str() != self.opened_as();
            self.count_answer(id, usage, moved, at);
        }
        for block in blocks(&message["content"]) {
            let Some(call) = label(&block["id"]).filter(|_| block["type"] == "tool_use") else {
                continue;
            };
            self.work.claude(block, at);
            let state = match block["name"].as_str() {
                Some("AskUserQuestion") => State::Asking,
                Some("ExitPlanMode") => State::Approval,
                Some("SubagentHandback") => {
                    self.reader.handback = Some(call);
                    continue;
                }
                _ => continue,
            };
            self.pending.push(Pending {
                call,
                since: at,
                state,
            });
        }
        let end = End::new(at, State::Failed);
        match stop {
            "end_turn" | "stop_sequence" => self.end(End::new(at, State::Finished)),
            "refusal" => self.end(End {
                failure: Some(Failure::Other),
                ..end
            }),
            "model_context_window_exceeded" => self.end(End {
                failure: Some(Failure::Context),
                ..end
            }),
            _ => false,
        }
    }

    /// Every row of an answer repeats its usage.
    fn count_answer(&mut self, id: String, usage: Usage, moved: bool, time: Time) {
        let Some(tokens) = usage.total().filter(|n| *n > 0) else {
            return;
        };
        let mut latest = self.calls.iter_mut().rev().take(NEAR);
        let added = match latest.find(|c| c.id.as_deref() == Some(&id)) {
            Some(call) if call.usage.total() < Some(tokens) => {
                let added = usage.delta(call.usage);
                (call.usage, call.time) = (usage, time);
                added.ok()
            }
            // A repeated row must not reopen a window after a quota reset.
            Some(_) => return,
            None => {
                let window = self.model.as_deref().and_then(window);
                self.calls.push(Call {
                    tool: Tool::Claude,
                    time,
                    project: self.project.clone(),
                    model: self.model.clone(),
                    usage,
                    id: Some(id),
                    moved,
                    total: None,
                    context: window.map(|n| usage.input_tokens as f64 / n as f64),
                });
                Some(usage)
            }
        };
        self.answers.add(time);
        if let Some((turn, usage)) = self.open_turn().zip(added) {
            turn.usage.add(usage);
        }
    }

    /// Whether it holds nothing but what another log already does. A fork takes
    /// its history along, and is no session of its own until it goes on.
    pub(super) fn copied(&self, all: &[&Session]) -> bool {
        let Some((call, id)) = self.calls.last().and_then(|c| Some((c, c.id.as_ref()?))) else {
            return false;
        };
        if self.turn.as_ref().is_some_and(|t| t.started > call.time) {
            return false;
        }
        // As in the ledger, the original names its own session or came first.
        fn rank<'a>(session: &'a Session, call: &Call) -> (bool, Option<Time>, Option<&'a Path>) {
            (call.moved, session.opened, session.log.as_deref())
        }
        all.iter().any(|other| {
            let mut calls = other.calls.iter().rev();
            calls
                .find(|c| c.id.as_ref() == Some(id))
                .is_some_and(|c| rank(other, c) < rank(self, call))
        })
    }
}
