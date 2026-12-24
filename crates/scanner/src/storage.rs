use crate::Kind;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

const ID: i32 = 0x41444B31; // ADK1

#[cfg(windows)]
fn info(file: &File) -> io::Result<winapi_util::file::Information> {
    winapi_util::file::information(file)
}

#[cfg(windows)]
pub(crate) fn identity(file: &File) -> io::Result<String> {
    let meta = info(file)?;
    Ok(format!(
        "{}:{}",
        meta.volume_serial_number(),
        meta.file_index()
    ))
}
#[cfg(unix)]
pub(crate) fn identity(file: &File) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok(format!("{}:{}", meta.dev(), meta.ino()))
}

pub(crate) fn overlaps(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    let (a, b) = (
        PathBuf::from(a.to_string_lossy().to_lowercase()),
        PathBuf::from(b.to_string_lossy().to_lowercase()),
    );
    a.starts_with(&b) || b.starts_with(&a)
}

fn regular(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                meta.is_file() && path.canonicalize()? == path,
                "缓存文件不能是链接或目录"
            );
            #[cfg(windows)]
            let links = info(&File::open(path)?)?.number_of_links();
            #[cfg(unix)]
            let links = {
                use std::os::unix::fs::MetadataExt;
                meta.nlink()
            };
            ensure!(links == 1, "缓存文件不能有硬链接");
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(crate) struct Store {
    pub db: Connection,
    path: PathBuf,
    _lock: File,
}

impl Store {
    pub fn open(data: &Path, create: bool) -> Result<Self> {
        let dir = data.join("data");
        if create && !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        ensure!(
            dir.is_dir() && dir.canonicalize()? == dir,
            "统计库目录不存在或被重定向"
        );
        let path = dir.join("usage.sqlite3");
        let lock_path = dir.join("scan.lock");
        regular(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock().context("扫描或缓存清理正在进行")?;
        let exists = regular(&path)?;
        ensure!(exists || create, "没有可用的统计缓存");
        if exists {
            let mut header = [0u8; 72];
            File::open(&path)?
                .read_exact(&mut header)
                .context("统计库文件无效")?;
            ensure!(
                &header[..16] == b"SQLite format 3\0" && header[68..] == ID.to_be_bytes(),
                "拒绝打开非 AgentDesk 统计库"
            );
        }
        for ext in ["-wal", "-shm", "-journal"] {
            let sidecar = dir.join(format!("usage.sqlite3{ext}"));
            ensure!(!regular(&sidecar)? || exists, "存在孤立的 SQLite 辅助文件");
        }
        let mut db = Connection::open(&path)?;
        if !exists {
            let tx = db.transaction()?;
            tx.pragma_update(None, "application_id", ID)?;
            tx.execute_batch(
                "
                CREATE TABLE scans (
                    scope TEXT PRIMARY KEY, rules INTEGER NOT NULL,
                    scanned_at TEXT NOT NULL, roots TEXT NOT NULL
                );
                CREATE TABLE files (
                    scope TEXT NOT NULL, path TEXT NOT NULL, identity TEXT NOT NULL,
                    bytes INTEGER NOT NULL, complete_offset INTEGER NOT NULL,
                    snapshot BLOB NOT NULL, PRIMARY KEY(scope,path)
                );
            ",
            )?;
            tx.commit()?;
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "temp_store", "MEMORY")?;
        Ok(Self {
            db,
            path,
            _lock: lock,
        })
    }

    pub fn clear(self) -> Result<()> {
        let owned: bool = self.db.query_row(
            "SELECT count(*)=2 FROM sqlite_schema WHERE type='table' AND name IN ('scans','files')",
            [],
            |r| r.get(0),
        )?;
        ensure!(owned, "统计库结构无法确认，已停止清理");
        self.db.close().map_err(|(_, err)| err)?;
        ensure!(regular(&self.path)?, "统计库不存在");
        fs::remove_file(&self.path)?;
        Ok(())
    }
}

pub(crate) fn file_aliases(db: &Connection, scope: &str) -> Result<Vec<crate::Binding>> {
    let mut stmt = db.prepare(
        "SELECT path, min(path) OVER (PARTITION BY identity) AS original
         FROM files WHERE scope=?1 ORDER BY path",
    )?;
    let mut rows = stmt.query([scope])?;
    let mut aliases = Vec::new();
    while let Some(row) = rows.next()? {
        let selected: String = row.get(0)?;
        let resolved: String = row.get(1)?;
        if selected != resolved {
            aliases.push(crate::Binding {
                selected: selected.into(),
                resolved: resolved.into(),
            });
        }
    }
    Ok(aliases)
}

pub(crate) fn cached<K: Kind>(
    db: &Connection,
    scope: &str,
    path: &str,
    id: &str,
) -> Result<Option<K>> {
    let data: Option<Vec<u8>> = db
        .query_row(
            "SELECT snapshot FROM files WHERE scope=?1 AND path=?2 AND identity=?3",
            params![scope, path, id],
            |row| row.get(0),
        )
        .optional()?;
    // A damaged serialized row is a cache miss. The source is still authoritative.
    Ok(data.and_then(|v| serde_json::from_slice(&v).ok()))
}

pub(crate) fn save(
    db: &Connection,
    scope: &str,
    path: &str,
    id: &str,
    log: &impl Kind,
) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO files VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            scope,
            path,
            id,
            log.bytes(),
            log.offset(),
            serde_json::to_vec(log)?
        ],
    )?;
    Ok(())
}

pub(crate) fn compatible<K: Kind>(db: &Connection, scope: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM scans WHERE scope=?1 AND rules=?2)",
        params![scope, K::RULES],
        |row| row.get(0),
    )?)
}
