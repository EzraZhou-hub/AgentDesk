//! Local scan coordination and persistence. The ledger itself has no database dependency.
pub mod live;
mod plan;
mod registry;
mod storage;

use agentdesk_ledger::{Ledger, Log, ReadMode, Tool, claude, counterpart, discover};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned, de::IgnoredAny};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use storage::Store;

/// What is kept of one log between scans. Each tool has its own rules.
pub(crate) trait Kind: Serialize + DeserializeOwned {
    /// Raised whenever old records no longer fit.
    const RULES: i64;
    fn read(
        path: PathBuf,
        file: File,
        synthetic: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)>;
    fn path(&self) -> &Path;
    fn bytes(&self) -> u64;
    fn offset(&self) -> u64;
    fn ledger(roots: Vec<PathBuf>, logs: Vec<Self>, synthetic: bool, scanned_at: String) -> Ledger;
}

impl Kind for Log {
    const RULES: i64 = 4;
    fn read(
        path: PathBuf,
        file: File,
        synthetic: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        Self::read(path, file, synthetic, prior, check)
    }
    fn path(&self) -> &Path {
        self.path()
    }
    fn bytes(&self) -> u64 {
        self.bytes()
    }
    fn offset(&self) -> u64 {
        self.offset()
    }
    fn ledger(roots: Vec<PathBuf>, logs: Vec<Self>, synthetic: bool, scanned_at: String) -> Ledger {
        Ledger::from_logs(roots, logs, synthetic, scanned_at)
    }
}

impl Kind for claude::Log {
    const RULES: i64 = 1;
    fn read(
        path: PathBuf,
        file: File,
        _: bool,
        prior: Option<Self>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Self, ReadMode)> {
        Self::read(path, file, prior, check)
    }
    fn path(&self) -> &Path {
        self.path()
    }
    fn bytes(&self) -> u64 {
        self.bytes()
    }
    fn offset(&self) -> u64 {
        self.offset()
    }
    fn ledger(roots: Vec<PathBuf>, logs: Vec<Self>, synthetic: bool, scanned_at: String) -> Ledger {
        claude::ledger(roots, logs, synthetic, scanned_at)
    }
}

/// The tool that wrote the logs in a folder, going by the first one that tells.
pub fn recognize(root: &Path) -> io::Result<Option<Tool>> {
    #[derive(Deserialize)]
    struct Row {
        payload: Option<IgnoredAny>,
        #[serde(rename = "sessionId")]
        session: Option<IgnoredAny>,
    }
    for path in discover(&[root.canonicalize()?], || Ok(()))? {
        // Only Codex compresses its logs.
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("zst"))
        {
            return Ok(Some(Tool::Codex));
        }
        // The first rows are enough, however long they are.
        let mut rows = BufReader::new(File::open(path)?.take(4 << 20));
        let mut row = Vec::new();
        while rows.read_until(b'\n', &mut row)? > 0 {
            match serde_json::from_slice(&row) {
                Ok(Row {
                    payload: Some(_), ..
                }) => return Ok(Some(Tool::Codex)),
                Ok(Row {
                    session: Some(_), ..
                }) => return Ok(Some(Tool::Claude)),
                _ => row.clear(),
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Refresh,
    Rebuild,
    Cached,
}

pub struct Request {
    pub tool: Tool,
    pub roots: Vec<PathBuf>,
    pub data_dir: PathBuf,
    pub synthetic: bool,
    pub mode: Mode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub selected: PathBuf,
    pub resolved: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Counts {
    pub full: usize,
    pub appended: usize,
    pub unchanged: usize,
    pub removed: usize,
}

#[derive(Debug, Serialize)]
pub struct ScanInfo {
    pub bindings: Vec<Binding>,
    /// Alternate file paths for the same physical file, separate from content copies.
    pub file_aliases: Vec<Binding>,
    pub status: &'static str,
    pub counts: Counts,
    pub warning: Option<String>,
}

pub struct Outcome {
    pub ledger: Ledger,
    pub info: ScanInfo,
}

#[derive(Clone, Copy, Debug)]
pub enum Progress {
    Discovering,
    Reading { completed: usize, total: usize },
    Committing,
}

#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    fn check(&self) -> io::Result<()> {
        if self.cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "扫描已取消，未提交新结果",
            ))
        } else {
            Ok(())
        }
    }
}

pub struct Job {
    pub cancel: Cancel,
    thread: JoinHandle<Result<Outcome>>,
}
impl Job {
    pub fn wait(self) -> Result<Outcome> {
        self.thread
            .join()
            .map_err(|_| anyhow::anyhow!("扫描线程异常退出"))?
    }
}

#[derive(Debug)]
struct SourceError;
impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("来源离线、无权限或扫描期间发生变化")
    }
}
impl std::error::Error for SourceError {}

pub fn clear_cache(data: &Path) -> Result<()> {
    Store::open(&data.canonicalize()?, false)?.clear()
}

fn real_roots(bindings: &[Binding]) -> Vec<PathBuf> {
    bindings
        .iter()
        .map(|b| b.resolved.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn previous<K: Kind>(
    db: &Connection,
    scope: &str,
    synthetic: bool,
    warning: Option<String>,
) -> Result<Outcome> {
    ensure!(
        storage::compatible::<K>(db, scope)?,
        "当前来源和解析规则没有已完成的扫描"
    );
    let (timestamp, roots): (String, String) = db.query_row(
        "SELECT scanned_at,roots FROM scans WHERE scope=?1",
        [scope],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let bindings: Vec<Binding> = serde_json::from_str(&roots)?;
    let mut statement = db.prepare("SELECT snapshot FROM files WHERE scope=?1 ORDER BY path")?;
    let mut rows = statement.query([scope])?;
    let mut logs: Vec<K> = Vec::new();
    while let Some(row) = rows.next()? {
        logs.push(serde_json::from_slice(&row.get::<_, Vec<u8>>(0)?)?);
    }
    Ok(Outcome {
        ledger: K::ledger(real_roots(&bindings), logs, synthetic, timestamp),
        info: ScanInfo {
            bindings,
            file_aliases: storage::file_aliases(db, scope)?,
            status: if warning.is_some() { "stale" } else { "cached" },
            warning,
            counts: Counts::default(),
        },
    })
}

impl Request {
    pub fn start(self, progress: impl FnMut(Progress) + Send + 'static) -> Job {
        let cancel = Cancel::default();
        let worker = cancel.clone();
        let thread = thread::spawn(move || self.run(&worker, progress));
        Job { cancel, thread }
    }

    pub fn run(self, cancel: &Cancel, progress: impl FnMut(Progress)) -> Result<Outcome> {
        match self.tool {
            Tool::Codex => self.scan::<Log>(cancel, progress),
            Tool::Claude => self.scan::<claude::Log>(cancel, progress),
        }
    }

    fn scan<K: Kind>(self, cancel: &Cancel, mut progress: impl FnMut(Progress)) -> Result<Outcome> {
        cancel.check()?;
        ensure!(!self.roots.is_empty(), "请显式选择至少一个来源目录");
        let data = self.data_dir.canonicalize().context("数据目录必须已存在")?;
        ensure!(data.is_dir(), "无效的数据目录");
        let selected = self
            .roots
            .iter()
            .map(std::path::absolute)
            .collect::<io::Result<BTreeSet<_>>>()?;
        // The exact authorization set and parsing mode form a separate cache scope.
        // Codex came first and has no name in it, which keeps its old caches good.
        let scope = match self.tool {
            Tool::Codex => serde_json::to_string(&(&selected, self.synthetic))?,
            tool => serde_json::to_string(&(&selected, self.synthetic, tool))?,
        };
        let mut bindings = Vec::new();
        let mut unavailable = None;
        for root in selected {
            match root.canonicalize() {
                Ok(real) => {
                    ensure!(!storage::overlaps(&data, &real), "数据目录不能与日志源重叠");
                    ensure!(real.is_dir(), "来源必须为目录");
                    bindings.push(Binding {
                        selected: root,
                        resolved: real,
                    });
                }
                Err(err) => unavailable = Some(err),
            }
        }
        let create = self.mode != Mode::Cached && unavailable.is_none();
        let mut store = Store::open(&data, create).with_context(|| {
            if unavailable.is_some() {
                "来源不可用，且无法打开上次缓存"
            } else {
                "无法打开统计缓存"
            }
        })?;
        if self.mode == Mode::Cached {
            return previous::<K>(&store.db, &scope, self.synthetic, None);
        }
        let attempt = if let Some(err) = unavailable {
            Err(err).context(SourceError)
        } else {
            self.refresh::<K>(&mut store.db, &scope, bindings, cancel, &mut progress)
        };
        match attempt {
            Err(err) if err.is::<SourceError>() => {
                cancel.check()?;
                if !storage::compatible::<K>(&store.db, &scope)? {
                    return Err(err);
                }
                previous::<K>(&store.db, &scope, self.synthetic, Some(format!("{err:#}")))
            }
            outcome => outcome,
        }
    }

    fn refresh<K: Kind>(
        &self,
        db: &mut Connection,
        scope: &str,
        bindings: Vec<Binding>,
        cancel: &Cancel,
        progress: &mut impl FnMut(Progress),
    ) -> Result<Outcome> {
        let roots = real_roots(&bindings);
        progress(Progress::Discovering);
        let paths = discover(&roots, || cancel.check()).context(SourceError)?;
        cancel.check()?;
        let total = paths.len();
        progress(Progress::Reading {
            completed: 0,
            total,
        });
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reuse = self.mode == Mode::Refresh && storage::compatible::<K>(&tx, scope)?;
        let mut counts = Counts::default();
        let mut logs = Vec::with_capacity(total);
        // A transaction is the staging batch. Even deletion stays invisible until commit.
        tx.execute_batch("CREATE TEMP TABLE seen(path TEXT PRIMARY KEY)")?;
        let read = |path: &Path| -> Result<(String, K, ReadMode)> {
            let key = path.to_str().context("来源路径编码无效")?;
            let (file, id) = open_source(path, &roots).context(SourceError)?;
            let old = if reuse {
                storage::cached(&tx, scope, key, &id)?
            } else {
                None
            };
            let before = file.metadata().context(SourceError)?;
            let (log, mode) = K::read(path.into(), file, self.synthetic, old, || cancel.check())
                .context(SourceError)?;
            let (after, current_id) = open_source(path, &roots).context(SourceError)?;
            let after = after.metadata().context(SourceError)?;
            // The tool can append at any time. The part that was read stays valid
            // and the next refresh picks up the rest.
            let intact = after.len() > before.len()
                || (after.len() == before.len() && before.modified().ok() == after.modified().ok());
            if id != current_id || !intact {
                return Err(SourceError.into());
            }
            Ok((id, log, mode))
        };
        for path in paths {
            cancel.check()?;
            let mut source = read(&path);
            // Codex can compress or restore a session after it was discovered.
            if source.is_err()
                && let Some(other) = swapped(&path)
            {
                source = read(&other);
            }
            let (id, log, mode) = source?;
            let key = log.path().to_str().context("来源路径编码无效")?;
            match mode {
                ReadMode::Full => counts.full += 1,
                ReadMode::Appended => counts.appended += 1,
                ReadMode::Verified | ReadMode::Unchanged => counts.unchanged += 1,
            }
            if mode != ReadMode::Unchanged {
                storage::save(&tx, scope, key, &id, &log)?;
            }
            tx.execute("INSERT INTO seen VALUES(?1)", [key])?;
            logs.push(log);
            progress(Progress::Reading {
                completed: logs.len(),
                total,
            });
        }
        cancel.check()?;
        for b in &bindings {
            if b.selected.canonicalize().context(SourceError)? != b.resolved {
                return Err(SourceError.into());
            }
        }
        counts.removed = tx.execute(
            "DELETE FROM files WHERE scope=?1 AND path NOT IN (SELECT path FROM seen)",
            [scope],
        )?;
        let timestamp = Local::now().to_rfc3339();
        tx.execute(
            "INSERT OR REPLACE INTO scans VALUES(?1,?2,?3,?4)",
            params![
                scope,
                K::RULES,
                timestamp,
                serde_json::to_string(&bindings)?
            ],
        )?;
        let ledger = K::ledger(roots, logs, self.synthetic, timestamp);
        let file_aliases = storage::file_aliases(&tx, scope)?;
        progress(Progress::Committing);
        cancel.check()?;
        tx.commit()?;
        Ok(Outcome {
            ledger,
            info: ScanInfo {
                bindings,
                file_aliases,
                counts,
                status: "fresh",
                warning: None,
            },
        })
    }
}

/// The other form of a log, once it has taken the place of `path`.
fn swapped(path: &Path) -> Option<PathBuf> {
    let other = counterpart(path);
    (!path.exists() && other.exists()).then_some(other)
}

fn open_source(path: &Path, roots: &[PathBuf]) -> io::Result<(File, String)> {
    let real = path.canonicalize()?;
    if real != path || !roots.iter().any(|root| real.starts_with(root)) {
        return Err(io::Error::other("来源路径已重定向"));
    }
    let file = File::open(path)?;
    let id = storage::identity(&file)?;
    Ok((file, id))
}
