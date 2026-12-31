//! Claude Code logs. Every answer comes with its own usage, so nothing has to be
//! worked out from running totals. The format is internal to Claude Code and can
//! change. What does not fit any more goes to review instead of counting as zero.
use crate::{
    Event, Ledger, ReadMode, Source, Status, Tool, Usage,
    input::{Issue, hash_bytes, label, storable},
    read_all,
};
use chrono::{DateTime, Local};
use memchr::memmem;
use serde::{Deserialize, Serialize};
use serde_json::{Value, error::Category};
use std::{
    collections::{HashMap, hash_map::Entry},
    fs::File,
    io::{self, BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Every row of an answer holds this. In text the quotes would be escaped.
const ANSWER: &[u8] = b"\"assistant\"";
/// Named as the model of messages that Claude Code writes itself.
pub(crate) const NO_MODEL: &str = "<synthetic>";
/// Logs of helpers are kept in a folder of this name.
const HELPERS: &str = "subagents";

/// What counts in one log file. Holds no text of the conversation.
#[derive(Default, Serialize, Deserialize)]
pub struct Log {
    path: PathBuf,
    digest: String,
    bytes: u64,
    /// End of the last complete row.
    offset: u64,
    lines: usize,
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    answers: Vec<Answer>,
}

/// One answer of a model, in however many rows it was written.
#[derive(Serialize, Deserialize)]
struct Answer {
    id: Option<String>,
    line: usize,
    time: Option<DateTime<Local>>,
    session: Option<String>,
    project: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    /// Unknown if it says zero. No answer is free.
    usage: Option<Usage>,
    /// The part of the input that was written to the cache.
    written: Option<u64>,
    /// Without its end, the usage covers the input and the first few tokens.
    partial: bool,
    issue: Option<Issue>,
}

#[derive(Deserialize)]
struct Kind<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(default)]
    timestamp: Value,
    #[serde(default)]
    session_id: Value,
    #[serde(default)]
    cwd: Value,
    #[serde(default)]
    effort: Value,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    id: Value,
    #[serde(default)]
    model: Value,
    #[serde(default)]
    stop_reason: Value,
    #[serde(default)]
    usage: Value,
}

#[derive(Deserialize)]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    output_tokens_details: Option<Details>,
}

#[derive(Deserialize)]
struct Details {
    thinking_tokens: Option<u64>,
}

/// The usage of an answer in the terms of the ledger, where the input includes
/// whatever came from the cache, and what was written to the cache.
pub(crate) fn usage(tokens: &Value) -> Option<(Usage, Option<u64>)> {
    let t = Tokens::deserialize(tokens).ok()?;
    let (written, read) = (t.cache_creation_input_tokens, t.cache_read_input_tokens);
    let input = t
        .input_tokens
        .checked_add(written.unwrap_or_default())?
        .checked_add(read.unwrap_or_default())?;
    let usage = Usage {
        input_tokens: input,
        output_tokens: t.output_tokens,
        cached_input_tokens: read,
        reasoning_output_tokens: t.output_tokens_details.and_then(|d| d.thinking_tokens),
        total_tokens: None,
    };
    usage.validate().ok()?;
    Some((usage, written))
}

/// The session that a log belongs to, going by where it is.
pub(crate) fn owner(log: &Path) -> Option<&str> {
    helped(log).or_else(|| log.file_stem()?.to_str())
}

/// The session whose helper wrote the log.
pub(crate) fn helped(log: &Path) -> Option<&str> {
    let mut folders = log.ancestors().skip(1);
    folders.find(|dir| dir.file_name().is_some_and(|name| name == HELPERS))?;
    folders.next()?.file_name()?.to_str()
}

/// Claude Code names the folder of a project after its path.
fn encode(path: &Path) -> String {
    let letter = |unit: u16| u8::try_from(unit).is_ok_and(|b| b.is_ascii_alphanumeric());
    path.to_string_lossy()
        .encode_utf16()
        .map(|unit| {
            if letter(unit) {
                char::from(unit as u8)
            } else {
                '-'
            }
        })
        .collect()
}

/// The folder that the log is named after, if this one is in it.
fn home<'a>(cwd: &'a Path, log: &Path) -> Option<&'a Path> {
    let homes: Vec<_> = log
        .ancestors()
        .skip(1)
        .filter_map(|dir| dir.file_name()?.to_str())
        .collect();
    let is_home = |dir: &&Path| {
        let name = encode(dir);
        !name.is_empty() && homes.iter().any(|home| home.eq_ignore_ascii_case(&name))
    };
    cwd.ancestors().find(is_home)
}

/// Where the work of a session goes on, if this folder tells. A worktree has
/// files of its own.
pub(crate) fn workplace(cwd: &str, log: &Path) -> Option<String> {
    let cwd = Path::new(cwd);
    let tree = cwd.ancestors().find(|dir| {
        let parent = dir.parent();
        parent.is_some_and(|parent| parent.ends_with(".claude/worktrees"))
    });
    let place = tree.or_else(|| home(cwd, log))?;
    Some(place.to_string_lossy().into_owned())
}

/// The project a row belongs to. A session can move on to other folders, but its
/// log stays with the one it was started in. Worktrees belong to their project.
pub fn project(cwd: &str, log: &Path) -> String {
    let cwd = Path::new(cwd);
    let root = home(cwd, log).unwrap_or(cwd);
    let trees = root
        .ancestors()
        .find(|dir| dir.ends_with(".claude/worktrees"));
    let root = trees.and_then(|dir| dir.parent()?.parent()).unwrap_or(root);
    root.to_string_lossy().into_owned()
}

impl Answer {
    fn broken(line: usize, issue: Issue) -> Self {
        Self {
            id: None,
            line,
            time: None,
            session: None,
            project: None,
            model: None,
            effort: None,
            usage: None,
            written: None,
            partial: false,
            issue: Some(issue),
        }
    }

    fn read(bytes: &[u8], line: usize, log: &Path) -> Option<Self> {
        match serde_json::from_slice::<Kind>(bytes) {
            Ok(row) if row.kind == Some("assistant") => {}
            Err(e) if e.classify() != Category::Data => {
                return Some(Self::broken(line, Issue::InvalidJson));
            }
            // Other rows can quote answers.
            _ => return None,
        }
        let Ok(row) = serde_json::from_slice::<Row>(bytes) else {
            return Some(Self::broken(line, Issue::UnknownFormat));
        };
        let Message {
            id,
            model,
            stop_reason,
            usage,
        } = row.message;
        if model == NO_MODEL {
            return None;
        }
        let id = label(&id);
        let mut issue = id.is_none().then_some(Issue::MissingInfo);
        let mut counts = None;
        if !usage.is_null() {
            counts = self::usage(&usage);
            if counts.is_none() {
                issue = Some(Issue::InvalidCounts);
            }
        }
        let (mut usage, written) = counts.filter(|(usage, _)| usage.total() != Some(0)).unzip();
        let partial = stop_reason.is_null();
        if let Some(usage) = &mut usage
            && partial
        {
            // Unknown, but no more than the few tokens of output next to it.
            usage.reasoning_output_tokens.get_or_insert(0);
        }
        let time = row.timestamp.as_str().and_then(|t| {
            let time = DateTime::parse_from_rfc3339(t).ok()?;
            Some(time.with_timezone(&Local))
        });
        Some(Self {
            id,
            line,
            time,
            session: label(&row.session_id),
            project: label(&row.cwd).map(|cwd| project(&cwd, log)),
            model: label(&model),
            effort: label(&row.effort),
            usage,
            written: written.flatten(),
            partial,
            issue,
        })
    }

    fn total(&self) -> Option<u64> {
        self.usage.and_then(Usage::total)
    }
}

impl Log {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Caller must bind prior state to the same file identity and rules. These
    /// logs add up to gigabytes, so one with the same length and time is taken
    /// as it was. In one that grew, every byte that was read before is verified.
    pub fn read(
        path: PathBuf,
        mut file: File,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        let info = file.metadata()?;
        let (size, modified) = (info.len(), storable(info.modified()));
        let mut hash = blake3::Hasher::new();
        let mut mode = ReadMode::Full;
        let mut log = Self {
            path,
            ..Self::default()
        };
        if let Some(mut old) = prior.filter(|p| p.path == log.path && p.offset <= p.bytes) {
            if size == old.bytes && modified.is_some() && modified == old.modified {
                return Ok((old, ReadMode::Unchanged));
            }
            if size > old.bytes {
                hash_bytes(&mut file, &mut hash, old.offset, &check)?;
                let mut complete = hash.clone();
                hash_bytes(&mut file, &mut complete, old.bytes - old.offset, &check)?;
                if complete.finalize().to_hex().as_str() == old.digest {
                    old.answers
                        .pop_if(|a| a.issue == Some(Issue::UnfinishedLine));
                    old.bytes = old.offset;
                    log = old;
                    mode = ReadMode::Appended;
                } else {
                    hash.reset();
                }
            }
        }
        file.seek(SeekFrom::Start(log.bytes))?;
        (log.created, log.modified) = (storable(info.created()), modified);
        let rest = io::Read::take(file, size - log.bytes);
        log.follow(BufReader::with_capacity(1 << 20, rest), hash, check)?;
        if log.bytes != size {
            return Err(io::Error::other("扫描期间文件被截断"));
        }
        Ok((log, mode))
    }

    /// Continue with every remaining row. `hash` covers the rows before.
    fn follow(
        &mut self,
        mut reader: impl BufRead,
        mut hash: blake3::Hasher,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let answer = memmem::Finder::new(ANSWER);
        let mut known: HashMap<_, _> = self
            .answers
            .iter()
            .enumerate()
            .filter_map(|(i, a)| Some((a.id.clone()?, i)))
            .collect();
        let mut row = Vec::new();
        loop {
            check()?;
            row.clear();
            if reader.read_until(b'\n', &mut row)? == 0 {
                break;
            }
            hash.update(&row);
            self.bytes += row.len() as u64;
            let line = self.lines + 1;
            if !row.ends_with(b"\n") {
                self.answers
                    .push(Answer::broken(line, Issue::UnfinishedLine));
                break;
            }
            self.offset = self.bytes;
            self.lines = line;
            if answer.find(&row).is_none() {
                continue;
            }
            let Some(answer) = Answer::read(&row, line, &self.path) else {
                continue;
            };
            // Every row of an answer repeats its usage.
            match answer.id.clone().map(|id| known.entry(id)) {
                Some(Entry::Occupied(at)) => {
                    let old = &mut self.answers[*at.get()];
                    if answer.total() > old.total() {
                        *old = answer;
                    }
                }
                Some(Entry::Vacant(at)) => {
                    at.insert(self.answers.len());
                    self.answers.push(answer);
                }
                None => self.answers.push(answer),
            }
        }
        self.digest = hash.finalize().to_hex().to_string();
        Ok(())
    }
}

/// Like `Ledger::read`, for the logs of Claude Code.
pub fn read(roots: &[PathBuf], synthetic: bool) -> io::Result<Ledger> {
    let (roots, logs) = read_all(roots, |path, file| {
        Log::read(path, file, None, || Ok(())).map(|(log, _)| log)
    })?;
    Ok(ledger(roots, logs, synthetic, Local::now().to_rfc3339()))
}

/// Count each answer once. A conversation that goes on in another log takes its
/// history along, under the id of the old session or under its own.
pub fn ledger(
    roots: Vec<PathBuf>,
    mut logs: Vec<Log>,
    synthetic: bool,
    scanned_at: String,
) -> Ledger {
    logs.sort_by(|a, b| (a.created, &a.path).cmp(&(b.created, &b.path)));
    let mut whole = HashMap::new();
    let mut sources: Vec<_> = logs
        .iter()
        .map(|log| Source {
            tool: Tool::Claude,
            file: log.path.clone(),
            blake3: log.digest.clone(),
            bytes: log.bytes,
            duplicate_of: match whole.entry((log.bytes, &log.digest)) {
                Entry::Occupied(first) => Some(PathBuf::clone(first.get())),
                Entry::Vacant(first) => {
                    first.insert(log.path.clone());
                    None
                }
            },
            shared_with: None,
            shared_through_line: None,
        })
        .collect();

    // Older logs come first, so a later one has to be a better match.
    let mut origins = HashMap::new();
    for (at, log) in logs.iter().enumerate() {
        if sources[at].duplicate_of.is_some() {
            continue;
        }
        for answer in &log.answers {
            let Some(id) = answer.id.as_deref() else {
                continue;
            };
            let moved = answer.session.as_deref() != owner(&log.path);
            let rank = (answer.usage.is_none(), moved);
            let origin = origins.entry(id).or_insert((rank, at));
            if rank < origin.0 {
                *origin = (rank, at);
            }
        }
    }

    let mut events = Vec::new();
    for (at, log) in logs.iter().enumerate() {
        if sources[at].duplicate_of.is_some() {
            continue;
        }
        for answer in &log.answers {
            let origin = answer.id.as_deref().map(|id| origins[id].1);
            let mut event = Event {
                tool: Tool::Claude,
                file: log.path.clone(),
                line: answer.line,
                session: answer.session.clone(),
                model: answer.model.clone(),
                reasoning_effort: answer.effort.clone(),
                project: answer.project.clone(),
                timestamp: answer.time.map(|t| t.to_rfc3339()),
                day: answer.time.map(|t| t.date_naive()),
                cumulative: None,
                derived_total: None,
                last: answer.usage,
                written: answer.written,
                baseline: None,
                baseline_line: None,
                baseline_file: None,
                counted_total: None,
                delta: None,
                status: Status::Review,
                rule: Issue::MissingInfo.code(),
            };
            if let Some(origin) = origin.filter(|origin| *origin != at) {
                event.status = Status::Excluded;
                event.rule = "copied_history";
                sources[at].shared_with = Some(logs[origin].path.clone());
                sources[at].shared_through_line = Some(answer.line);
            } else if let Some(issue) = answer.issue {
                event.rule = issue.code();
            } else if answer.usage.is_some() && answer.time.is_none() {
                event.rule = "missing_time";
            } else if answer.usage.is_some() {
                event.status = Status::Included;
                event.rule = if answer.partial {
                    "partial_answer"
                } else {
                    "answer_usage"
                };
                event.delta = answer.usage;
                event.counted_total = answer.total();
            }
            events.push(event);
        }
    }
    sources.sort_by(|a, b| a.file.cmp(&b.file));
    Ledger {
        scanned_at,
        roots,
        sources,
        events,
        synthetic,
    }
}
