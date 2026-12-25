//! Read-only, full-scan ledger. No session contents are retained in the report.
pub mod alerts;
pub mod claude;
mod input;
pub mod live;
pub mod quota;
mod reconcile;
mod report;

use chrono::{DateTime, Local, NaiveDate};
use input::{Issue, Observation};
pub use input::{Log, ReadMode, counterpart, discover};
pub use report::{Day, Filter, Group, Query, Report, Totals, query};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io,
    path::PathBuf,
};

/// The tool that wrote a log.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    #[default]
    Codex,
    Claude,
}

impl Tool {
    /// As in reports.
    pub fn code(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
    /// As its maker writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub reasoning_output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

fn sub(now: Option<u64>, before: Option<u64>) -> Result<Option<u64>, &'static str> {
    now.zip(before)
        .map(|(a, b)| a.checked_sub(b).ok_or("rollback"))
        .transpose()
}

fn agrees(a: Option<u64>, b: Option<u64>) -> bool {
    a.zip(b).is_none_or(|(a, b)| a == b)
}

impl Usage {
    fn total(self) -> Option<u64> {
        self.input_tokens.checked_add(self.output_tokens)
    }

    fn validate(self) -> Result<(), &'static str> {
        let total = self.total().ok_or("overflow")?;
        if self.total_tokens.is_some_and(|n| n != total) {
            return Err("total_mismatch");
        }
        if self
            .cached_input_tokens
            .is_some_and(|n| n > self.input_tokens)
            || self
                .reasoning_output_tokens
                .is_some_and(|n| n > self.output_tokens)
        {
            return Err("invalid_subset");
        }
        Ok(())
    }

    fn delta(self, prev: Self) -> Result<Self, &'static str> {
        let diff = Self {
            input_tokens: self
                .input_tokens
                .checked_sub(prev.input_tokens)
                .ok_or("rollback")?,
            output_tokens: self
                .output_tokens
                .checked_sub(prev.output_tokens)
                .ok_or("rollback")?,
            cached_input_tokens: sub(self.cached_input_tokens, prev.cached_input_tokens)?,
            reasoning_output_tokens: sub(
                self.reasoning_output_tokens,
                prev.reasoning_output_tokens,
            )?,
            total_tokens: sub(self.total_tokens, prev.total_tokens)?,
        };
        diff.validate()?;
        Ok(diff)
    }

    fn matches_last(self, last: Self) -> bool {
        last.validate().is_ok()
            && self.input_tokens == last.input_tokens
            && self.output_tokens == last.output_tokens
            && agrees(self.cached_input_tokens, last.cached_input_tokens)
            && agrees(self.reasoning_output_tokens, last.reasoning_output_tokens)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Included,
    Review,
    Excluded,
}

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub tool: Tool,
    pub file: PathBuf,
    pub line: usize,
    pub session: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub project: Option<String>,
    pub timestamp: Option<String>,
    pub day: Option<NaiveDate>,
    pub cumulative: Option<Usage>,
    pub derived_total: Option<u64>,
    pub last: Option<Usage>,
    /// The part of the input that was written to the cache, if the log says so.
    pub written: Option<u64>,
    pub baseline: Option<Usage>,
    pub baseline_line: Option<usize>,
    /// Set while the baseline is in an earlier log of the session.
    pub baseline_file: Option<PathBuf>,
    pub counted_total: Option<u64>,
    pub delta: Option<Usage>,
    pub status: Status,
    pub rule: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub tool: Tool,
    pub file: PathBuf,
    pub blake3: String,
    pub bytes: u64,
    pub duplicate_of: Option<PathBuf>,
    pub shared_with: Option<PathBuf>,
    pub shared_through_line: Option<usize>,
}

fn changed_context(prev: &Observation, cur: &Observation) -> bool {
    prev.model != cur.model
        || prev.project != cur.project
        || prev.time.map(|t| t.date_naive()) != cur.time.map(|t| t.date_naive())
}

fn classify_delta(
    event: &mut Event,
    diff: Usage,
    last_confirmed: Option<Usage>,
    previous: Option<&Observation>,
    obs: &Observation,
) {
    event.delta = Some(diff);
    let repeat = last_confirmed
        .zip(obs.last)
        .is_some_and(|(delta, last)| delta.matches_last(last));
    if diff.total() == Some(0) && (repeat || obs.last.is_none_or(|last| diff.matches_last(last))) {
        event.counted_total = Some(0);
        event.status = Status::Excluded;
        event.rule = "unchanged";
    } else if obs.last.is_some_and(|last| !diff.matches_last(last)) {
        event.rule = "last_conflict";
    } else if obs.time.is_none() {
        event.rule = "missing_time";
    } else if obs.last.is_none() && previous.is_some_and(|p| changed_context(p, obs)) {
        event.rule = "ambiguous_interval";
    } else {
        event.counted_total = diff.total();
        event.status = Status::Included;
        event.rule = "cumulative_delta";
    }
}

// Establish the sequence before applying any date filter. A conflict with a
// single-turn value does not invalidate the raw cumulative snapshot itself.
fn account(log: &Log, block: Option<&'static str>, events: &mut Vec<Event>) -> Option<Usage> {
    let mut elsewhere = log.start.as_ref().map(|start| &start.file);
    let mut previous = log.start.as_ref().map(|start| &start.record);
    let mut base = previous.map_or(log.baseline, |p| p.cumulative);
    let mut high_water = base;
    let mut last_confirmed = previous.and_then(|p| p.last);
    let mut frozen = block;
    let mut clean = block.is_none();
    for obs in &log.observations {
        let mut event = Event {
            tool: Tool::Codex,
            file: log.path.clone(),
            line: obs.line,
            session: log.session.clone(),
            model: obs.model.clone(),
            reasoning_effort: obs.reasoning_effort.clone(),
            project: obs.project.clone(),
            timestamp: obs.time.map(|t| t.to_rfc3339()),
            day: obs.time.map(|t| t.date_naive()),
            cumulative: obs.cumulative,
            derived_total: obs.cumulative.and_then(Usage::total),
            last: obs.last,
            written: None,
            baseline: base,
            baseline_line: base.and(previous).map(|p| p.line),
            baseline_file: base.and(elsewhere).cloned(),
            counted_total: None,
            delta: None,
            status: Status::Review,
            rule: "missing_baseline",
        };
        if obs.issue == Some(Issue::UnverifiedUsageRecord) {
            event.rule = "unverified_usage_record";
            event.baseline = None;
            event.baseline_line = None;
            event.baseline_file = None;
            events.push(event);
            continue;
        }
        if let Some(issue @ (Issue::OverlappingSession | Issue::DamagedArchive)) = obs.issue {
            event.rule = issue.code();
            base = None;
        } else if let Some(rule) = frozen.or(obs.issue.map(Issue::code)) {
            event.rule = rule;
            base = None;
        } else if let Some(now) = obs.cumulative {
            if let Err(rule) = now.validate() {
                event.rule = rule;
                base = None;
            } else if base.is_none()
                && high_water.is_some_and(|old| now.delta(old) == Err("rollback"))
            {
                event.rule = "rollback";
                frozen = Some("untrusted_sequence");
            } else if let Some(prev) = base.replace(now) {
                match now.delta(prev) {
                    Err(rule) => {
                        event.rule = rule;
                        base = None;
                        frozen = Some("untrusted_sequence");
                    }
                    Ok(diff) => {
                        classify_delta(&mut event, diff, last_confirmed, previous, obs);
                    }
                }
            }
        }
        high_water = base.or(high_water);
        match event.status {
            Status::Included => last_confirmed = event.delta,
            Status::Review => last_confirmed = None,
            Status::Excluded => {}
        }
        clean &= event.status != Status::Review;
        previous = Some(obs);
        elsewhere = None;
        events.push(event);
    }
    base.filter(|_| clean && !log.observations.is_empty())
}

#[derive(Default)]
pub struct Options {
    pub synthetic: bool,
    pub day: Option<NaiveDate>,
}

/// One immutable scan can serve multiple independent views without opening files again.
pub struct Ledger {
    scanned_at: String,
    roots: Vec<PathBuf>,
    sources: Vec<Source>,
    events: Vec<Event>,
    synthetic: bool,
}

/// Every log below the roots, and the folders that the roots stand for.
fn read_all<T>(
    roots: &[PathBuf],
    read: impl Fn(PathBuf, File) -> io::Result<T>,
) -> io::Result<(Vec<PathBuf>, Vec<T>)> {
    let roots: Vec<_> = roots
        .iter()
        .map(|p| p.canonicalize())
        .collect::<io::Result<BTreeSet<_>>>()?
        .into_iter()
        .collect();
    let logs = discover(&roots, || Ok(()))?
        .into_iter()
        .map(|path| {
            let file = File::open(&path)?;
            read(path, file)
        })
        .collect::<io::Result<_>>()?;
    Ok((roots, logs))
}

impl Ledger {
    pub fn read(roots: &[PathBuf], synthetic: bool) -> io::Result<Self> {
        let (roots, logs) = read_all(roots, |path, file| {
            Log::read(path, file, synthetic, None, || Ok(())).map(|(log, _)| log)
        })?;
        Ok(Self::from_logs(
            roots,
            logs,
            synthetic,
            Local::now().to_rfc3339(),
        ))
    }

    /// How many logs it goes by.
    pub fn files(&self) -> usize {
        self.sources.len()
    }

    pub fn scanned_at(&self) -> &str {
        &self.scanned_at
    }

    /// When the tool answered.
    pub fn answers(&self) -> quota::claude::Answers {
        let mut answers = quota::claude::Answers::default();
        for event in &self.events {
            let used = event.last.and_then(Usage::total).is_some_and(|n| n > 0);
            let time = event.timestamp.as_deref().filter(|_| used);
            if let Some(Ok(time)) = time.map(DateTime::parse_from_rfc3339) {
                answers.add(time.with_timezone(&Local));
            }
        }
        answers
    }

    pub fn from_logs(
        roots: Vec<PathBuf>,
        mut logs: Vec<Log>,
        synthetic: bool,
        scanned_at: String,
    ) -> Self {
        logs.sort_by(|a, b| a.path.cmp(&b.path));
        let sources = reconcile::reconcile(&mut logs);
        let mut events = Vec::new();
        // Only allow explicitly evidenced, one-level synthetic forks.
        logs.sort_by_key(|log| log.parent.is_some());
        let mut parents = HashMap::new();
        for log in logs {
            let block = if log.invalid_meta || log.session.is_none() {
                Some("invalid_session")
            } else if let Some(parent) = &log.parent {
                if log.baseline.is_some() && parents.get(parent) == log.baseline.as_ref() {
                    None
                } else {
                    Some("unknown_inheritance")
                }
            } else if log
                .baseline
                .is_some_and(|b| b.validate().is_err() || b.total() != Some(0))
            {
                Some("invalid_baseline")
            } else {
                None
            };
            if let Some(end) = account(&log, block, &mut events)
                && log.parent.is_none()
                && let Some(id) = log.session
            {
                parents.insert(id, end);
            }
        }
        Self {
            scanned_at,
            roots,
            synthetic,
            sources,
            events,
        }
    }
}

pub fn scan(roots: &[PathBuf], options: Options) -> io::Result<Report> {
    Ledger::read(roots, options.synthetic)?.query(Query {
        start: options.day,
        end: options.day,
        ..Query::default()
    })
}
