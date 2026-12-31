//! Follows logs while they grow. Reads new rows only, stores nothing.
pub use crate::plan::Plan;

use crate::{open_source, registry::Registry};
use agentdesk_ledger::{
    Tool, discover,
    live::{Live, Past, Session, Task, needed, past, stamp, summarize},
    quota::{Quota, Shown, claude::Answers},
};
use chrono::{DateTime, Local};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    mem,
    path::{Path, PathBuf},
    slice,
    time::SystemTime,
};

type Time = DateTime<Local>;

/// Holds the last row of almost every log.
const TAIL: u64 = 64 * 1024;
/// Room for the first row of a log, which can carry long instructions.
const HEAD: u64 = 4 * 1024 * 1024;
/// Idle logs looked at per poll. Folder listings do not show that an open file
/// has grown, so each look has to open the log.
const BATCH: usize = 256;
/// More than enough for the names of all sessions.
const INDEX: u64 = 16 * 1024 * 1024;

#[derive(Serialize)]
pub struct View {
    /// The tools that are watched.
    pub tools: Vec<Tool>,
    /// Turns that ended while watching. A change means the ledger is behind.
    pub finished: u64,
    /// Logs that could not be read at the last look.
    pub unreadable: usize,
    /// The subscription of each tool, as far as it is known.
    pub quotas: Vec<Shown>,
    #[serde(flatten)]
    pub live: Live,
}

#[derive(Default)]
struct Tail {
    id: String,
    /// Zero until the first look.
    len: u64,
    /// End of the last complete row that was read.
    offset: u64,
    /// Kept for logs with recent rows. Others are read once they grow.
    session: Option<Session>,
    failed: bool,
}

/// What Codex calls each session. It makes these up from the conversation.
#[derive(Default)]
struct Names {
    /// Length and time of the file when it was read.
    version: Option<(u64, SystemTime)>,
    names: HashMap<String, String>,
}

impl Names {
    /// The file is optional and only there to help, so nothing here is an error.
    fn refresh(&mut self, file: &Path) -> io::Result<()> {
        let file = File::open(file)?;
        let info = file.metadata()?;
        let version = Some((info.len(), info.modified()?));
        if version == self.version {
            return Ok(());
        }
        let mut rows = Vec::new();
        file.take(INDEX).read_to_end(&mut rows)?;
        for row in rows.split(|b| *b == b'\n') {
            let Ok(row) = serde_json::from_slice::<Value>(row) else {
                continue;
            };
            // Later rows rename a session.
            if let (Some(id), Some(name)) = (row["id"].as_str(), row["thread_name"].as_str()) {
                self.names.insert(id.into(), name.trim().into());
            }
        }
        self.version = version;
        Ok(())
    }
}

pub struct Monitor {
    tool: Tool,
    root: PathBuf,
    logs: BTreeMap<PathBuf, Tail>,
    round: usize,
    finished: u64,
    started: bool,
    /// What Codex told its sessions. Outlives them.
    quota: Quota,
    /// Claude Code is not told. Its quota is kept elsewhere.
    plan: Option<Plan>,
    /// Codex keeps names in a file of their own, Claude Code in its logs.
    names: Option<Names>,
    /// Since when nobody has been watching. Nothing newer is forgotten.
    left: Option<Time>,
    registry: Registry,
}

impl Monitor {
    pub fn open(root: &Path, tool: Tool) -> io::Result<Self> {
        Ok(Self {
            tool,
            root: root.canonicalize()?,
            logs: BTreeMap::new(),
            round: 0,
            finished: 0,
            started: false,
            quota: Quota::default(),
            plan: None,
            names: None,
            left: None,
            registry: Registry::default(),
        })
    }

    /// Watch the subscription of Claude, too.
    pub fn with_plan(self, plan: Plan) -> Self {
        let plan = Some(plan);
        Self { plan, ..self }
    }

    /// Take in answers that a later scan has found. Nothing is read again, so
    /// nothing becomes news.
    pub fn learn(&mut self, answers: Answers) {
        if let Some(plan) = &mut self.plan {
            plan.add(answers);
        }
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Look up what the tool calls each session and its steps. Off until asked for.
    pub fn show_names(&mut self, on: bool) {
        if on != self.names.is_some() {
            self.names = on.then(Names::default);
            // They are in the rows that were read already.
            self.logs.clear();
            self.started = false;
        }
    }

    /// Hold on to everything that happened since then, however old it gets.
    pub fn remember(&mut self, left: Option<Time>) {
        self.left = left;
    }

    /// Take in everything written since the last poll. A folder that cannot be
    /// listed is an error and changes nothing.
    pub fn poll(&mut self, now: Time) -> io::Result<()> {
        self.look(now, BATCH)
    }

    /// The same for whoever does not poll all the time. It leaves no idle log
    /// for later.
    pub fn catch_up(&mut self, now: Time) -> io::Result<()> {
        self.look(now, usize::MAX)
    }

    fn look(&mut self, now: Time, batch: usize) -> io::Result<()> {
        let roots = slice::from_ref(&self.root);
        let paths = discover(roots, || Ok(()))?;
        // Before the logs, which then know at least as much.
        let programs = match self.tool {
            Tool::Codex => HashMap::new(),
            Tool::Claude => self.registry.look(&self.root),
        };
        if let Some(plan) = &mut self.plan {
            plan.look();
        }
        let mut known = mem::take(&mut self.logs);
        // Codex only compresses sessions that have been idle for days.
        self.logs = paths
            .into_iter()
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| !x.eq_ignore_ascii_case("zst"))
            })
            .map(|p| {
                let tail = known.remove(&p).unwrap_or_default();
                (p, tail)
            })
            .collect();

        let idle = self.logs.values().filter(|t| t.idle()).count();
        let rounds = idle.div_ceil(batch).max(1);
        self.round = (self.round + 1) % rounds;
        let mut nth = 0;
        for (path, tail) in &mut self.logs {
            if tail.idle() {
                nth += 1;
                if nth % rounds != self.round {
                    continue;
                }
            }
            let new = |created| match self.tool {
                Tool::Codex => Session::codex(path, self.names.is_some()),
                Tool::Claude => Session::claude(path, created, self.names.is_some()),
            };
            let news = |time| needed(time, now, self.left);
            match tail.follow(path, roots, news, new, &mut self.quota) {
                Ok(ended) if self.started => self.finished += ended,
                // A log can be gone by now. The next poll no longer lists it.
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    tail.failed = true;
                    continue;
                }
                _ => {}
            }
            tail.failed = false;
            if self.tool == Tool::Claude
                && let Some(session) = &mut tail.session
            {
                let program = session.opened_as().and_then(|id| programs.get(id));
                session.note(program.copied().unwrap_or_default());
                if let Some(plan) = &mut self.plan {
                    plan.add(session.take_answers());
                }
            }
            tail.forget(now, self.left);
        }
        self.started = true;
        if let Some(names) = &mut self.names
            && self.tool == Tool::Codex
        {
            let _ = names.refresh(&self.root.with_file_name("session_index.jsonl"));
        }
        Ok(())
    }

    pub fn view(&self, now: Time) -> View {
        view(&[self], now)
    }

    fn quota(&self, now: Time) -> Option<Shown> {
        match &self.plan {
            Some(plan) => plan.view(now),
            None => self.quota.view(now),
        }
    }

    fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.logs.values().filter_map(|t| t.session.as_ref())
    }

    /// What Codex calls a session is not in its log.
    fn name(&self, task: &mut Task) {
        let names = self.names.as_ref().filter(|_| self.tool == Tool::Codex);
        if let Some((Names { names, .. }, id)) = names.zip(task.id.as_ref())
            && task.tool == self.tool
        {
            task.name = names.get(id).filter(|name| !name.is_empty()).cloned();
        }
    }
}

/// What happened while nobody was watching, seen from now.
pub fn away(monitors: &[&Monitor], span: (Time, Time), now: Time) -> Past {
    let mut past = past(monitors.iter().flat_map(|m| m.sessions()), span, now);
    for monitor in monitors {
        past.tasks
            .iter_mut()
            .for_each(|t| monitor.name(&mut t.task));
    }
    past
}

/// One picture of everything that is watched.
pub fn view(monitors: &[&Monitor], now: Time) -> View {
    let mut live = summarize(monitors.iter().flat_map(|m| m.sessions()), now);
    for monitor in monitors {
        live.tasks.iter_mut().for_each(|t| monitor.name(t));
    }
    let logs = monitors.iter().flat_map(|m| m.logs.values());
    View {
        tools: monitors.iter().map(|m| m.tool).collect(),
        finished: monitors.iter().map(|m| m.finished).sum(),
        unreadable: logs.filter(|t| t.failed).count(),
        quotas: monitors.iter().filter_map(|m| m.quota(now)).collect(),
        live,
    }
}

impl Tail {
    fn idle(&self) -> bool {
        self.session.is_none() && self.len > 0
    }

    /// Read what was added. Returns how many turns ended in it.
    fn follow(
        &mut self,
        path: &Path,
        roots: &[PathBuf],
        news: impl Fn(Time) -> bool,
        new: impl Fn(Option<Time>) -> Session,
        quota: &mut Quota,
    ) -> io::Result<u64> {
        // Most logs are idle, and their length settles it.
        if self.idle() && File::open(path)?.metadata()?.len() == self.len {
            return Ok(0);
        }
        let (mut file, id) = open_source(path, roots)?;
        let len = file.metadata()?.len();
        if id != self.id || len < self.len {
            // First look, or the log was replaced or rewritten.
            let end = last_rows(&mut file, len)?;
            let quiet = last_stamp(&end).is_some_and(|t| !news(t));
            *self = Self {
                id,
                ..Self::default()
            };
            if quiet {
                self.len = len;
                // It is not read further, but it may hold the latest quota.
                recall(&mut file, &end, quota)?;
            }
        }
        if len == self.len {
            return Ok(0);
        }
        // Rows that were there before are history, even when read only now.
        let known = self.len;
        let created = || file.metadata()?.created().map(Time::from);
        let session = self.session.get_or_insert_with(|| new(created().ok()));
        let mut reader = BufReader::with_capacity(TAIL as usize, file);
        reader.seek(SeekFrom::Start(self.offset))?;
        let mut row = Vec::new();
        let mut ended = 0;
        // An unfinished row is read again once the rest has arrived.
        while reader.read_until(b'\n', &mut row)? > 0 && row.ends_with(b"\n") {
            if session.apply(&row) && self.offset >= known {
                ended += 1;
            }
            self.offset += row.len() as u64;
            row.clear();
        }
        quota.merge(session.take_quota());
        self.len = len;
        Ok(ended)
    }

    fn forget(&mut self, now: Time, left: Option<Time>) {
        if let Some(session) = &mut self.session {
            session.prune(now, left);
            if !session.active(now, left) {
                self.session = None;
                self.offset = 0;
            }
        }
    }
}

/// The end of a log, holding its last rows.
fn last_rows(file: &mut File, len: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut end = Vec::new();
    file.take(TAIL).read_to_end(&mut end)?;
    Ok(end)
}

/// When the last complete row was written. Unknown if it is too long to fit.
fn last_stamp(end: &[u8]) -> Option<Time> {
    // The first piece can start inside a row, the last can be unfinished.
    end.split(|b| *b == b'\n').rev().find_map(stamp)
}

/// Take the quota readings at the end of an idle log. Its first row, which
/// names the provider, goes in first.
fn recall(file: &mut File, end: &[u8], quota: &mut Quota) -> io::Result<()> {
    const KEY: &[u8] = b"\"rate_limits\"";
    let mut rows = end
        .split_inclusive(|b| *b == b'\n')
        .filter(|row| row.ends_with(b"\n") && row.windows(KEY.len()).any(|w| w == KEY))
        .peekable();
    if rows.peek().is_none() {
        return Ok(());
    }
    file.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    BufReader::new(file.take(HEAD)).read_until(b'\n', &mut head)?;
    let mut session = Session::default();
    session.apply(&head);
    for row in rows {
        session.apply(row);
    }
    quota.merge(session.take_quota());
    Ok(())
}
