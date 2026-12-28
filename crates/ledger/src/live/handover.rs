//! What another assistant has to know to go on with a session. Its log is only
//! read for this when the user asks for it, and nothing of it is written down.
mod wording;

use super::{
    Session, State, Time,
    claude::blocks,
    steps::{Step, relative},
};
use crate::{
    Tool,
    claude::{self, NO_MODEL},
    input::{label, time},
};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader},
    mem,
    path::{Path, PathBuf},
};

/// Shows a box below a finished turn of Claude, just before its closing words.
const WRAP_UP: &str = "mcp__ccd_turn__wrap_up";

pub struct Handover {
    /// Who worked on it until now.
    pub tool: Tool,
    /// From the first request to the one that counts now.
    rounds: Vec<Round>,
    /// What was said since the last step of the work.
    answer: Answer,
    /// Whether the latest turn came to its end with that.
    ended: bool,
    /// The latest words about the request that counts now.
    said: Option<String>,
    summary: Option<Summary>,
    /// Whether the log goes on where another one ended. The first requests are
    /// only in its summary then.
    continued: bool,
    pub steps: Vec<Step>,
    /// Whether they were listed for that request.
    listed: bool,
    /// Files in the folder that were changed for it, going from there. The
    /// latest come first.
    pub files: Vec<String>,
    /// Those that were changed before and are still there.
    earlier: Vec<String>,
    /// Where the work goes on.
    pub folder: Option<String>,
    branch: Option<String>,
}

/// One request of the user with everything that belongs to it.
struct Round {
    /// What the assistant had said before.
    before: Answer,
    request: Request,
    more: Vec<More>,
    /// When the work on it began, unless it was already going on.
    since: Option<Time>,
}

struct Request {
    words: String,
    /// Not something that the program says for the user.
    own: bool,
    /// It was a button, which stands for a label and what is below it.
    chosen: bool,
    pictures: usize,
    /// Where they are, as far as the log says so.
    places: Vec<PathBuf>,
}

/// What came up before the work was done.
enum More {
    Added(Request),
    /// A question in a dialog and the answer to it.
    Settled(String, String),
}

/// What the assistant says when it is done.
#[derive(Default)]
struct Answer {
    words: Option<String>,
    /// From the box: how it ended, what is up to the user, and what the
    /// buttons send.
    recap: Option<String>,
    ask: Option<String>,
    buttons: Vec<String>,
}

/// What Claude Code writes for itself when its context is full.
struct Summary {
    words: String,
    at: Option<Time>,
    /// Whether the work that it is about still goes on.
    fresh: bool,
}

impl Request {
    fn new(words: String) -> Self {
        Self {
            words,
            own: true,
            chosen: false,
            pictures: 0,
            places: Vec::new(),
        }
    }
}

impl Answer {
    fn read(input: &Value) -> Self {
        let written = |actions: &Value| serde_json::from_str::<Value>(actions.as_str()?).ok();
        let actions = written(&input["actions"]).unwrap_or_else(|| input["actions"].clone());
        let button = |action: &Value| {
            let line = label(&action["line"]).unwrap_or_default();
            Some(format!("{}\n{line}", label(&action["label"])?))
        };
        Self {
            words: None,
            recap: label(&input["recap"]),
            ask: label(&input["ask"]),
            buttons: blocks(&actions).iter().filter_map(button).collect(),
        }
    }

    /// Whether a prompt is what one of the buttons sends.
    fn offers(&self, prompt: &str) -> bool {
        let same = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
        let label = |button: &str| button.lines().next().is_some_and(|l| same(l, prompt));
        self.buttons.iter().any(|b| same(b, prompt) || label(b))
    }

    /// All that it said, or at least how it ended.
    fn whole(&self) -> Option<&String> {
        self.words.as_ref().or(self.recap.as_ref())
    }
}

impl Handover {
    /// Read a whole log. The largest ones take about a second.
    pub fn read(tool: Tool, log: &Path) -> io::Result<Self> {
        let mut session = match tool {
            Tool::Codex => Session::codex(log, true),
            Tool::Claude => Session::claude(log, None, true),
        };
        let mut found = Self {
            tool,
            rounds: Vec::new(),
            answer: Answer::default(),
            ended: false,
            said: None,
            summary: None,
            continued: false,
            steps: Vec::new(),
            listed: false,
            files: Vec::new(),
            earlier: Vec::new(),
            folder: None,
            branch: None,
        };
        // What only says to go on has to do if there is nothing else.
        let mut nudge = None;
        let mut file = BufReader::with_capacity(1 << 20, File::open(log)?);
        let mut row = Vec::new();
        while file.read_until(b'\n', &mut row)? > 0 {
            // The last one may still be on its way.
            if let Ok(row) = serde_json::from_slice(&row) {
                let ended = session.take(&row) && session.finished();
                let request = match tool {
                    Tool::Codex => found.codex(&row),
                    Tool::Claude => found.claude(&row, log),
                };
                if let Some(request) = request {
                    nudge = found.ask(request, time(&row)).or(nudge);
                }
                found.ended |= ended;
                found.listed |= session.work.listed;
            }
            row.clear();
        }
        if let Some(request) = nudge.filter(|_| found.rounds.is_empty()) {
            found.rounds.push(Round::new(request));
        }
        if tool == Tool::Codex {
            found.folder.clone_from(&session.project);
        }
        found.sort_files(&session);
        found.steps = session.work.steps;
        Ok(found)
    }

    fn sort_files(&mut self, session: &Session) {
        let Some(folder) = self.folder.take() else {
            return;
        };
        let folder = folder.trim_start_matches(r"\\?\");
        let since = self.rounds.last().and_then(|round| round.since);
        let mut files: Vec<_> = session.work.files.iter().collect();
        files.sort_by(|(a, at), (b, bt)| (bt, a).cmp(&(at, b)));
        let mut seen = HashSet::new();
        for (file, at) in files {
            let Some(name) = relative(folder, file) else {
                continue;
            };
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            if since.is_none_or(|since| *at >= since) {
                self.files.push(name);
            } else if Path::new(file).exists() {
                self.earlier.push(name);
            }
        }
        self.folder = Some(folder.to_owned());
    }

    /// Whether the assistant is done with the request that counts now.
    fn answered(&self) -> bool {
        self.ended || self.answer.recap.is_some()
    }

    /// The user wrote something. As long as the work goes on it belongs to the
    /// same request, and is handed back if it only says to go on.
    fn ask(&mut self, request: Request, at: Option<Time>) -> Option<Request> {
        let answered = self.answered();
        let nudge = !answered && request.pictures == 0 && wording::goes_on(&request.words);
        if nudge || !request.own {
            return Some(request);
        }
        if let Some(round) = self.rounds.last_mut().filter(|_| !answered) {
            // The same words can stand in a log twice, once for the page and
            // once for the model.
            if round.latest().words != request.words {
                round.more.push(More::Added(request));
            }
            return None;
        }
        let mut round = Round::new(request);
        if answered {
            round.before = mem::take(&mut self.answer);
            round.request.chosen = round.before.offers(&round.request.words);
            round.since = at;
            (self.said, self.ended, self.listed) = (None, false, false);
            if let Some(summary) = &mut self.summary {
                summary.fresh = false;
            }
        }
        self.rounds.push(round);
        None
    }

    fn says(&mut self, words: String) {
        self.said = Some(words.clone());
        self.answer.words = Some(words);
    }

    fn claude(&mut self, row: &Value, log: &Path) -> Option<Request> {
        // Older versions wrote what helpers do into the same log.
        if row["isSidechain"] == true {
            return None;
        }
        if let Some(cwd) = label(&row["cwd"]) {
            let place = claude::workplace(&cwd, log);
            self.folder = place.or_else(|| self.folder.take()).or(Some(cwd));
        }
        let branch = label(&row["gitBranch"]).filter(|name| name != "HEAD");
        self.branch = branch.or_else(|| self.branch.take());
        let content = &row["message"]["content"];
        match row["type"].as_str() {
            Some("user") if row["isCompactSummary"] == true => {
                self.continued |= self.rounds.is_empty();
                self.summary = Some(Summary {
                    words: words(content),
                    at: time(row),
                    fresh: true,
                });
            }
            Some("user") => {
                if let Some(round) = self.rounds.last_mut() {
                    round.settle(&row["toolUseResult"]);
                    round.place(&words(content));
                }
                let own = row["appContinue"] != true && row["turnOrigin"] != "auto_continuation";
                return claude_prompt(row).map(|request| Request { own, ..request });
            }
            // Written while the assistant was busy.
            Some("attachment") => {
                let queued = &row["attachment"];
                let own = queued["type"] == "queued_command"
                    && queued["commandMode"] == "prompt"
                    && queued["isMeta"] != true
                    && (queued["origin"].is_null() || queued["origin"]["kind"] == "human");
                if own {
                    return written(&queued["prompt"]);
                }
            }
            Some("assistant") if row["message"]["model"] != NO_MODEL => {
                for block in blocks(content) {
                    if let Some(words) = label(&block["text"]) {
                        self.says(words);
                    } else if block["type"] != "tool_use" {
                        continue;
                    } else if block["name"] == WRAP_UP {
                        self.answer = Answer::read(&block["input"]);
                    } else {
                        // There was more to do.
                        self.answer = Answer::default();
                        self.ended = false;
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn codex(&mut self, row: &Value) -> Option<Request> {
        let p = &row["payload"];
        if row["type"] == "session_meta" && self.branch.is_none() {
            self.branch = label(&p["git"]["branch"]);
        }
        if row["type"] != "event_msg" {
            return None;
        }
        let item = &p["item"];
        match (p["type"].as_str(), item["type"].as_str()) {
            (Some("item_completed"), Some("UserMessage")) => {
                return codex_prompt(item).map(Request::new);
            }
            (Some("item_completed"), Some("AgentMessage")) => {
                let words = words(&item["content"]);
                if !words.is_empty() {
                    self.says(words);
                }
            }
            // So far as older versions wrote them.
            (Some("user_message"), _) => return label(&p["message"]).map(Request::new),
            (Some("agent_message"), _) => {
                if let Some(words) = label(&p["message"]) {
                    self.says(words);
                }
            }
            _ => {}
        }
        None
    }
}

impl Session {
    /// Whether the latest turn came to its normal end.
    fn finished(&self) -> bool {
        let end = self.turn.as_ref().and_then(|turn| turn.end.as_ref());
        end.is_some_and(|end| end.state == State::Finished)
    }
}

impl Round {
    fn new(request: Request) -> Self {
        Self {
            before: Answer::default(),
            request,
            more: Vec::new(),
            since: None,
        }
    }

    /// What the user wrote last.
    fn latest(&self) -> &Request {
        self.added().last().unwrap_or(&self.request)
    }

    fn added(&self) -> impl DoubleEndedIterator<Item = &Request> {
        self.more.iter().filter_map(|more| match more {
            More::Added(request) => Some(request),
            More::Settled(..) => None,
        })
    }

    /// Take in the answers of a dialog, if this is the result of one.
    fn settle(&mut self, result: &Value) {
        for question in blocks(&result["questions"]) {
            let Some(question) = label(&question["question"]) else {
                continue;
            };
            if let Some(answer) = label(&result["answers"][&question]) {
                self.more.push(More::Settled(question, answer));
            }
        }
    }

    /// A note behind a prompt says where its pictures are.
    fn place(&mut self, note: &str) {
        let added = self.more.iter_mut().rev().find_map(|more| match more {
            More::Added(request) => Some(request),
            More::Settled(..) => None,
        });
        let latest = added.unwrap_or(&mut self.request);
        let places = note.split("[Image: source: ").skip(1);
        let places = places.filter_map(|place| Some(place.split_once(']')?.0.into()));
        let missing = latest.pictures.saturating_sub(latest.places.len());
        latest.places.extend(places.take(missing));
    }
}

/// Take out what the program put into a prompt for the model.
fn plain(prompt: &str) -> String {
    const NOTE: (&str, &str) = ("<system-reminder>", "</system-reminder>");
    let (mut rest, mut words) = (prompt, String::new());
    while let Some((before, note)) = rest.split_once(NOTE.0) {
        words += before;
        rest = note.split_once(NOTE.1).map_or("", |(_, after)| after);
    }
    words += rest;
    words.trim().to_owned()
}

/// What stands between two tags.
fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
}

/// All the text of a message.
fn words(content: &Value) -> String {
    let texts = blocks(content).iter().filter_map(|b| b["text"].as_str());
    let texts = texts.chain(content.as_str());
    texts.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// What the user wrote and how many pictures came with it.
fn written(content: &Value) -> Option<Request> {
    let request = Request {
        pictures: blocks(content)
            .iter()
            .filter(|b| b["type"] == "image")
            .count(),
        ..Request::new(plain(&words(content)))
    };
    (request.pictures > 0 || !request.words.is_empty()).then_some(request)
}

fn claude_prompt(row: &Value) -> Option<Request> {
    let content = &row["message"]["content"];
    let own = row["isMeta"] != true
        && row["promptSource"] != "system"
        && !blocks(content).iter().any(|b| b["type"] == "tool_result");
    if !own {
        return None;
    }
    let request = written(content)?;
    // A command that the user typed can come with a wish.
    if let Some(name) = inside(&request.words, "command-name") {
        let wish = inside(&request.words, "command-args").filter(|wish| !wish.is_empty())?;
        return Some(Request::new(format!("{name} {wish}")));
    }
    let notes = [
        "[Request interrupted by user",
        "<task-notification>",
        "<local-command-",
        "<bash-",
        "<side-sessions-event",
        "<ci-monitor-event",
    ];
    let note = notes.iter().any(|note| request.words.starts_with(note));
    (!note).then_some(request)
}

fn codex_prompt(item: &Value) -> Option<String> {
    let parts = blocks(&item["content"]);
    let words = words(&item["content"]);
    if let Some(reply) = inside(&words, "send_user_message_question_reply") {
        let answers: Vec<Value> = serde_json::from_str(reply).ok()?;
        let line = |a: &Value| {
            Some(format!(
                "{} → {}",
                label(&a["question"])?,
                label(&a["answer"])?
            ))
        };
        let lines: Vec<_> = answers.iter().filter_map(line).collect();
        return (!lines.is_empty()).then(|| format!("回答它的问题：{}", lines.join("；")));
    }
    // Files and marked passages come first, under headings of their own.
    let (before, words) = match words.split_once("## My request:") {
        Some((before, request)) => (before, request.trim()),
        None => ("", words.as_str()),
    };
    let named = before.lines().filter_map(|line| line.strip_prefix("## "));
    let mut files: Vec<_> = named
        .filter_map(|line| Some(line.split_once(": ")?.1.trim()))
        .collect();
    for part in parts.iter().filter(|part| part["type"] == "local_image") {
        let path = part["path"].as_str().unwrap_or_default();
        let same = |file: &&str| file.replace('/', "\\") == path.replace('/', "\\");
        if !path.is_empty() && !files.iter().any(same) {
            files.push(path);
        }
    }
    let files = (!files.is_empty()).then(|| format!("（附带的文件：{}）", files.join("、")));
    let words = Some(words.to_owned()).filter(|words| !words.is_empty());
    match (words, files) {
        (Some(words), Some(files)) => Some(format!("{words}\n{files}")),
        (words, files) => words.or(files),
    }
}
