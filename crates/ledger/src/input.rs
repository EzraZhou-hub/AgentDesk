use crate::Usage;
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Normalized file snapshot. Contains no raw line bytes or conversation data.
#[derive(Default, Serialize, Deserialize)]
pub struct Log {
    /// Length and time of the file when it was read, compressed or not. Caches
    /// from before 0.6.1 do not have it.
    #[serde(default)]
    version: Option<(u64, SystemTime)>,
    offset: u64,
    lines: usize,
    project: Option<String>,
    model: Option<String>,
    turn_id: Option<String>,
    reasoning_effort: Option<String>,
    /// Digest of the archive file. Everything else describes its decoded rows.
    archive: Option<String>,
    pub(crate) path: PathBuf,
    pub(crate) digest: String,
    pub(crate) bytes: u64,
    pub(crate) session: Option<String>,
    pub(crate) parent: Option<String>,
    pub(crate) baseline: Option<Usage>,
    pub(crate) continues: Option<Position>,
    /// Found by comparing the logs of a session, so it is never cached.
    #[serde(skip)]
    pub(crate) start: Option<Start>,
    pub(crate) invalid_meta: bool,
    pub(crate) observations: Vec<Observation>,
}

/// Where a log goes on from after a conversation was rolled back. Codex calls
/// the first field a thread, but means the id in the file name of that log.
#[derive(Serialize, Deserialize)]
pub(crate) struct Position {
    #[serde(rename = "thread_id")]
    pub(crate) log: String,
    #[serde(rename = "end_byte_offset")]
    pub(crate) end: u64,
}

/// The record in an earlier log that holds the running total at that position.
pub(crate) struct Start {
    pub(crate) file: PathBuf,
    pub(crate) record: Observation,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
pub(crate) enum Issue {
    UnfinishedLine,
    InvalidJson,
    UnknownFormat,
    MissingInfo,
    InvalidCounts,
    UnverifiedUsageRecord,
    OverlappingSession,
    DamagedArchive,
}

impl Issue {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::UnfinishedLine => "unfinished_line",
            Self::InvalidJson => "invalid_json",
            Self::UnknownFormat => "unknown_format",
            Self::MissingInfo => "missing_info",
            Self::InvalidCounts => "invalid_counts",
            Self::UnverifiedUsageRecord => "unverified_usage_record",
            Self::OverlappingSession => "overlapping_session",
            Self::DamagedArchive => "damaged_archive",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Observation {
    // Includes context, metadata and every intervening byte, not just counts.
    pub(crate) prefix: blake3::Hash,
    pub(crate) line: usize,
    /// Byte offset right after the row.
    pub(crate) end: u64,
    pub(crate) time: Option<DateTime<Local>>,
    pub(crate) project: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) reasoning_effort: Option<String>,
    pub(crate) cumulative: Option<Usage>,
    pub(crate) last: Option<Usage>,
    pub(crate) issue: Option<Issue>,
}

pub(crate) fn label(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn reasoning_effort(payload: &Value) -> Option<String> {
    label(&payload["effort"]).or_else(|| label(&payload["reasoning_effort"]))
}

/// A turn can keep its effort in the collaboration settings instead.
pub(crate) fn turn_effort(payload: &Value) -> Option<String> {
    reasoning_effort(payload)
        .or_else(|| label(&payload["collaboration_mode"]["settings"]["reasoning_effort"]))
}

pub(crate) fn time(row: &Value) -> Option<DateTime<Local>> {
    let time = DateTime::parse_from_rfc3339(row["timestamp"].as_str()?).ok()?;
    Some(time.with_timezone(&Local))
}

/// The time of a file, unless it is from before 1970. Some tools leave one when
/// they copy or unpack, and no cache could hold it.
pub(crate) fn storable(time: io::Result<SystemTime>) -> Option<SystemTime> {
    let time = time.ok()?;
    time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(time)
}

/// Only complaints from the decoder count. A failed disk read or allocation
/// says nothing about the archive and must not be remembered as damage.
fn is_damage(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::UnexpectedEof
        || err.get_ref().is_some_and(|e| e.is::<zstd::Error>())
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadMode {
    Full,
    Appended,
    /// The same rows in a file with another time, which is worth keeping.
    Verified,
    Unchanged,
}

pub(crate) fn hash_bytes(
    file: &mut impl Read,
    hash: &mut blake3::Hasher,
    mut remaining: u64,
    check: &impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut buf = [0; 65536];
    while remaining > 0 {
        check()?;
        let n = remaining.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        hash.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(())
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
    /// The id Codex gave this log. The first log of a session shares the id of
    /// the session. Every later one adds its own to the file name.
    pub(crate) fn id(&self) -> Option<&str> {
        let name = self.path.file_name()?.to_str()?;
        let name = name.strip_suffix(".zst").unwrap_or(name);
        let name = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
        let session = self.session.as_deref()?;
        // The ids follow a time such as 2026-12-10T09-00-00 and a hyphen.
        match name.get(20..)?.strip_prefix(session)? {
            "" => Some(session),
            own => own.strip_prefix('_').filter(|id| {
                id.len() == 36 && id.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit())
            }),
        }
    }
    /// The archive could not be decoded to its end. Earlier rows are usable.
    pub(crate) fn damaged(&self) -> bool {
        self.observations
            .last()
            .is_some_and(|o| o.issue == Some(Issue::DamagedArchive))
    }

    /// Caller must bind prior state to the same file identity, mode and rules.
    /// A file with the same length and time is taken as it was. In any other,
    /// every byte that was read before is verified, including any unfinished tail.
    pub fn read(
        path: PathBuf,
        file: File,
        synthetic: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        let info = file.metadata()?;
        let size = info.len();
        let version = storable(info.modified()).map(|time| (size, time));
        let prior = match prior {
            Some(old) if old.path == path && version.is_some() && old.version == version => {
                return Ok((old, ReadMode::Unchanged));
            }
            prior => prior,
        };
        let (mut log, mode) = if is_archive(&path) {
            Self::unpack(path, file, size, synthetic, prior, check)?
        } else {
            Self::parse(path, file, size, synthetic, prior, check)?
        };
        log.version = version;
        Ok((log, mode))
    }

    /// Decode an archive only if its own bytes changed. Rows are streamed,
    /// so memory holds the longest line rather than the whole log.
    fn unpack(
        path: PathBuf,
        mut file: File,
        size: u64,
        synthetic: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        let mut hash = blake3::Hasher::new();
        hash_bytes(&mut file, &mut hash, size, &check)?;
        let archive = Some(hash.finalize().to_hex().to_string());
        if let Some(old) = prior.filter(|p| p.path == path && p.archive == archive) {
            return Ok((old, ReadMode::Verified));
        }
        file.rewind()?;
        hash.reset();
        let mut reader = BufReader::new(zstd::Decoder::new(file.take(size))?);
        let log = Log {
            path,
            archive,
            ..Self::default()
        };
        let log = Self::follow(log, &mut reader, hash, synthetic, check)?;
        Ok((log, ReadMode::Full))
    }

    pub fn sample(path: PathBuf, bytes: &[u8]) -> io::Result<Self> {
        Self::parse(
            path,
            io::Cursor::new(bytes),
            bytes.len() as u64,
            true,
            None,
            || Ok(()),
        )
        .map(|(log, _)| log)
    }

    fn parse(
        path: PathBuf,
        mut file: impl Read + Seek,
        size: u64,
        synthetic: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        file.rewind()?;
        let mut hash = blake3::Hasher::new();
        let mut mode = ReadMode::Full;
        let mut log = Log {
            path,
            ..Self::default()
        };
        if let Some(mut old) =
            prior.filter(|p| p.path == log.path && p.offset <= p.bytes && p.bytes <= size)
        {
            hash_bytes(&mut file, &mut hash, old.offset, &check)?;
            let mut complete = hash.clone();
            hash_bytes(&mut file, &mut complete, old.bytes - old.offset, &check)?;
            if complete.finalize().to_hex().as_str() == old.digest {
                if size == old.bytes {
                    return Ok((old, ReadMode::Verified));
                }
                file.seek(SeekFrom::Start(old.offset))?;
                old.observations
                    .pop_if(|o| o.issue == Some(Issue::UnfinishedLine));
                old.bytes = old.offset;
                log = old;
                mode = ReadMode::Appended;
            } else {
                file.rewind()?;
                hash.reset();
            }
        }
        let mut reader = BufReader::new(file.take(size - log.bytes));
        let log = Self::follow(log, &mut reader, hash, synthetic, check)?;
        if log.bytes != size {
            return Err(io::Error::other("扫描期间文件被截断"));
        }
        Ok((log, mode))
    }

    /// Continue `log` with every remaining row. `hash` covers the rows before.
    fn follow(
        mut log: Self,
        reader: &mut impl BufRead,
        mut hash: blake3::Hasher,
        synthetic: bool,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        let (mut project, mut model) = (log.project.take(), log.model.take());
        let mut bytes = Vec::new();
        let mut line = log.lines;
        loop {
            check()?;
            bytes.clear();
            let read = reader.read_until(b'\n', &mut bytes);
            let damaged = read.as_ref().is_err_and(is_damage);
            if !damaged && read? == 0 {
                break;
            }
            hash.update(&bytes);
            log.bytes += bytes.len() as u64;
            line += 1;
            let row = if bytes.ends_with(b"\n") {
                log.offset = log.bytes;
                log.lines = line;
                serde_json::from_slice::<Value>(&bytes).ok()
            } else {
                None
            };
            if let Some(row) = &row {
                let p = &row["payload"];
                match row["type"].as_str() {
                    Some("session_meta") => {
                        if log.session.is_some() || !log.observations.is_empty() {
                            log.invalid_meta = true;
                        }
                        log.session = label(&p["id"]);
                        log.parent = label(&p["forked_from_id"]);
                        log.invalid_meta |= log.session.is_none()
                            || (!p["forked_from_id"].is_null() && log.parent.is_none());
                        log.continues = serde_json::from_value(p["history_base"].clone()).ok();
                        project = label(&p["cwd"]);
                        model = None;
                        log.turn_id = None;
                        log.reasoning_effort = None;
                        if synthetic {
                            log.baseline =
                                serde_json::from_value(p["agentdesk_fixture"]["baseline"].clone())
                                    .ok();
                        }
                        continue;
                    }
                    Some("turn_context") => {
                        project = label(&p["cwd"]);
                        model = label(&p["model"]);
                        log.turn_id = label(&p["turn_id"]);
                        log.reasoning_effort = turn_effort(p);
                        continue;
                    }
                    Some("event_msg") if p["type"].as_str().is_some_and(|t| t != "token_count") => {
                        continue;
                    }
                    Some(
                        "response_item"
                        | "compacted"
                        | "dynamic_tools_updated"
                        | "inter_agent_communication"
                        | "inter_agent_communication_metadata"
                        | "world_state"
                        | "retained_context"
                        | "security_risk_score"
                        | "realtime_item",
                    ) => continue,
                    _ => {}
                }
            }
            let mut obs = Observation {
                prefix: hash.finalize(),
                line,
                end: log.bytes,
                time: None,
                project: project.clone(),
                model: model.clone(),
                reasoning_effort: log.reasoning_effort.clone(),
                cumulative: None,
                last: None,
                issue: None,
            };
            if damaged {
                obs.issue = Some(Issue::DamagedArchive);
            } else if !bytes.ends_with(b"\n") {
                obs.issue = Some(Issue::UnfinishedLine);
            } else if let Some(row) = row {
                obs.time = time(&row);
                let p = &row["payload"];
                match row["type"].as_str() {
                    Some("event_msg") if p["type"] == "token_count" => {
                        let info = &p["info"];
                        let total = &info["total_token_usage"];
                        let last = &info["last_token_usage"];
                        obs.cumulative = serde_json::from_value(total.clone()).ok();
                        obs.last = serde_json::from_value(last.clone()).ok();
                        if info.is_null() {
                            obs.issue = Some(Issue::MissingInfo);
                        } else if obs.cumulative.is_none()
                            || (!last.is_null() && obs.last.is_none())
                        {
                            obs.issue = Some(Issue::InvalidCounts);
                        }
                    }
                    // This is a distinct stream. Never merge a response record
                    // with the session's token_count sequence on numeric similarity.
                    Some("token_usage_record") => {
                        obs.cumulative =
                            serde_json::from_value(p["thread_token_usage"].clone()).ok();
                        obs.last = serde_json::from_value(p["usage"].clone()).ok();
                        obs.model = label(&p["model"]);
                        // A response can belong to a different model or turn.
                        let same_turn = log
                            .turn_id
                            .as_deref()
                            .zip(p["turn_id"].as_str())
                            .is_none_or(|(a, b)| a == b);
                        if let Some(effort) = reasoning_effort(p) {
                            obs.reasoning_effort = Some(effort);
                        } else if !same_turn || obs.model != model || model.is_none() {
                            obs.reasoning_effort = None;
                        }
                        obs.issue = Some(Issue::UnverifiedUsageRecord);
                    }
                    _ => obs.issue = Some(Issue::UnknownFormat),
                }
            } else {
                obs.issue = Some(Issue::InvalidJson);
            }
            if matches!(obs.issue, Some(Issue::InvalidJson | Issue::UnknownFormat)) {
                project = None;
                model = None;
                log.turn_id = None;
                log.reasoning_effort = None;
            }
            log.observations.push(obs);
            if damaged {
                break;
            }
        }
        log.digest = hash.finalize().to_hex().to_string();
        log.project = project;
        log.model = model;
        Ok(log)
    }
}

#[cfg(windows)]
fn is_link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn is_link(meta: &fs::Metadata) -> bool {
    meta.is_symlink()
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(wanted))
}

/// Codex compresses idle sessions from X.jsonl to X.jsonl.zst.
fn is_archive(path: &Path) -> bool {
    has_extension(path, "zst") && has_extension(&path.with_extension(""), "jsonl")
}

/// The name of the same session after Codex compresses or restores it.
pub fn counterpart(path: &Path) -> PathBuf {
    if is_archive(path) {
        path.with_extension("")
    } else {
        path.with_added_extension("zst")
    }
}

// Only an explicitly selected root may resolve through a junction.
pub fn discover(roots: &[PathBuf], check: impl Fn() -> io::Result<()>) -> io::Result<Vec<PathBuf>> {
    let mut paths = std::collections::BTreeSet::new();
    let mut dirs = roots.to_vec();
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            // Old sessions can be cleaned up after their folder was listed. If
            // a root is gone as well, nothing is known about the logs.
            Err(e) if e.kind() == io::ErrorKind::NotFound && roots.iter().all(|r| r.exists()) => {
                continue;
            }
            entries => entries?,
        };
        for entry in entries {
            check()?;
            let entry = entry?;
            // Windows lists these with the name. Asking by path would open every file.
            let meta = entry.metadata()?;
            let path = entry.path();
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                dirs.push(path);
            } else if meta.is_file() && (has_extension(&path, "jsonl") || is_archive(&path)) {
                paths.insert(path);
            }
        }
    }
    // Codex publishes one form before it deletes the other, and reads the
    // plain log itself while both exist.
    let replaced = |path: &Path| is_archive(path) && paths.contains(&counterpart(path));
    Ok(paths.iter().filter(|p| !replaced(p)).cloned().collect())
}
