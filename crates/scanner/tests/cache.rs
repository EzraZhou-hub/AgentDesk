use agentdesk_ledger::{Ledger, Query};
use agentdesk_scanner::{Cancel, Mode, Outcome, Progress, Request, clear_cache};
use rusqlite::Connection;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
};
use tempfile::TempDir;

struct Case {
    _tmp: TempDir,
    root: PathBuf,
    data: PathBuf,
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(name),
    )
    .unwrap()
}

fn result(ledger: &Ledger) -> serde_json::Value {
    let mut value = serde_json::to_value(ledger.query(Query::default()).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("scanned_at");
    value
}

impl Case {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("测试日志");
        let data = tmp.path().join("data-dir");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&data).unwrap();
        Self {
            _tmp: tmp,
            root,
            data,
        }
    }
    fn file(&self) -> PathBuf {
        self.root.join("a.jsonl")
    }
    fn db(&self) -> PathBuf {
        self.data.join("data/usage.sqlite3")
    }
    fn request(&self, mode: Mode) -> Request {
        Request {
            roots: vec![self.root.clone()],
            data_dir: self.data.clone(),
            synthetic: true,
            mode,
        }
    }
    fn scan(&self, mode: Mode) -> Outcome {
        self.request(mode).run(&Cancel::default(), |_| {}).unwrap()
    }
    fn verify(&self) -> Outcome {
        let out = self.scan(Mode::Refresh);
        assert_eq!(out.info.status, "fresh");
        let full = Ledger::read(std::slice::from_ref(&self.root), true).unwrap();
        assert_eq!(result(&out.ledger), result(&full));
        out
    }
}

#[test]
fn appended_counts_reuse_the_cached_turn_effort() {
    let c = Case::new();
    let input = String::from_utf8(fixture("minimal/a.jsonl"))
        .unwrap()
        .replace(
            r#""model":"sample-1""#,
            r#""model":"sample-1","effort":"medium""#,
        );
    let context: String = input.split_inclusive('\n').take(2).collect();
    fs::write(c.file(), context).unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    fs::write(c.file(), &input).unwrap();
    let out = c.verify();
    assert_eq!(out.info.counts.appended, 1);
    assert_eq!(
        result(&out.ledger)["events"][1]["reasoning_effort"],
        "medium"
    );
    assert_eq!(c.verify().info.counts.unchanged, 1);
}

#[test]
fn prefix_reuse_append_partial_rewrite_truncate_delete_and_rebuild() {
    let c = Case::new();
    let old = fixture("append/old.jsonl");
    let full = fixture("append/current.jsonl");
    let partial = fixture("partial/incomplete.jsonl");
    fs::write(c.file(), &partial).unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    let db = Connection::open(c.db()).unwrap();
    let offset: u64 = db
        .query_row("SELECT complete_offset FROM files", [], |r| r.get(0))
        .unwrap();
    assert_eq!(offset, old.len() as u64);
    drop(db);
    assert_eq!(c.verify().info.counts.unchanged, 1);
    let mut file = fs::OpenOptions::new().append(true).open(c.file()).unwrap();
    file.write_all(&full[partial.len()..]).unwrap();
    drop(file);
    let out = c.verify();
    assert_eq!(out.info.counts.appended, 1);
    assert_eq!(result(&out.ledger)["confirmed"]["total"], 202);
    let altered = String::from_utf8(full.clone())
        .unwrap()
        .replace("model-y", "model-z");
    assert_eq!(altered.len(), full.len());
    fs::write(c.file(), altered).unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    fs::write(c.file(), &old).unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    // Changing an old byte while growing the file must not qualify as append.
    fs::write(
        c.file(),
        String::from_utf8(full)
            .unwrap()
            .replace("model-x", "model-m"),
    )
    .unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    let rebuilt = c.scan(Mode::Rebuild);
    assert_eq!(rebuilt.info.counts.full, 1);
    assert_eq!(result(&rebuilt.ledger), result(&c.verify().ledger));
    fs::remove_file(c.file()).unwrap();
    let empty = c.verify();
    assert_eq!(empty.info.counts.removed, 1);
    assert_eq!(result(&empty.ledger)["confirmed"]["total"], 0);
}

#[test]
fn file_identity_and_independent_copy_that_grows() {
    let c = Case::new();
    let old = fixture("append/old.jsonl");
    fs::write(c.file(), &old).unwrap();
    c.verify();
    fs::rename(c.file(), c.root.join("retired.bak")).unwrap();
    fs::write(c.file(), &old).unwrap();
    assert_eq!(c.verify().info.counts.full, 1);
    let copy = c.root.join("copy.jsonl");
    fs::copy(c.file(), &copy).unwrap();
    assert_eq!(result(&c.verify().ledger)["duplicates"], 1);
    fs::write(copy, fixture("append/current.jsonl")).unwrap();
    let out = c.verify();
    assert_eq!(
        (out.info.counts.appended, out.info.counts.unchanged),
        (1, 1)
    );
    assert_eq!(result(&out.ledger)["confirmed"]["total"], 202);
}

#[test]
fn background_cancel_rolls_back_changes_and_blocks_concurrent_clear() {
    let c = Case::new();
    fs::write(c.file(), fixture("append/old.jsonl")).unwrap();
    let first = c.verify();
    fs::write(c.file(), fixture("append/current.jsonl")).unwrap();
    let (entered, ready) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let job = c.request(Mode::Refresh).start(move |p| {
        if matches!(p, Progress::Committing) {
            entered.send(()).unwrap();
            resume.recv().unwrap();
        }
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    assert!(clear_cache(&c.data).is_err());
    job.cancel.cancel();
    release.send(()).unwrap();
    assert!(job.wait().is_err());
    let previous = c.scan(Mode::Cached);
    assert_eq!(result(&previous.ledger), result(&first.ledger));
    assert_eq!(c.verify().info.counts.appended, 1);
}

#[test]
fn offline_and_partial_failures_keep_a_single_completed_batch() {
    let c = Case::new();
    fs::write(c.file(), fixture("append/old.jsonl")).unwrap();
    let b = c.root.join("b.jsonl");
    fs::write(&b, fixture("minimal/b.jsonl")).unwrap();
    let first = c.verify();
    let timestamp = first.ledger.query(Query::default()).unwrap().scanned_at;
    let away = c.root.with_file_name("offline");
    fs::rename(&c.root, &away).unwrap();
    let offline = c.scan(Mode::Refresh);
    assert_eq!(offline.info.status, "stale");
    assert_eq!(
        offline.ledger.query(Query::default()).unwrap().scanned_at,
        timestamp
    );
    assert_eq!(result(&first.ledger), result(&offline.ledger));
    fs::rename(away, &c.root).unwrap();
    fs::write(c.file(), fixture("append/current.jsonl")).unwrap();
    let partial = c
        .request(Mode::Refresh)
        .run(&Cancel::default(), |p| {
            if matches!(p, Progress::Reading { completed: 1, .. }) {
                fs::remove_file(&b).unwrap();
            }
        })
        .unwrap();
    assert_eq!(partial.info.status, "stale");
    assert_eq!(result(&partial.ledger), result(&first.ledger));
    let recovered = c.verify();
    assert_eq!(
        (
            recovered.info.counts.appended,
            recovered.info.counts.removed
        ),
        (1, 1)
    );
}

#[test]
fn cache_scope_rule_version_and_synthetic_mode_are_isolated() {
    let c = Case::new();
    fs::write(c.file(), fixture("minimal/a.jsonl")).unwrap();
    c.verify();
    let mut request = c.request(Mode::Cached);
    request.synthetic = false;
    assert!(request.run(&Cancel::default(), |_| {}).is_err());
    let mut request = c.request(Mode::Refresh);
    request.synthetic = false;
    let normal = request.run(&Cancel::default(), |_| {}).unwrap();
    assert_eq!(result(&normal.ledger)["confirmed"]["total"], 700);
    assert_eq!(
        result(&c.scan(Mode::Cached).ledger)["confirmed"]["total"],
        1900
    );
    let db = Connection::open(c.db()).unwrap();
    db.execute("UPDATE scans SET rules=-1", []).unwrap();
    drop(db);
    assert!(
        c.request(Mode::Cached)
            .run(&Cancel::default(), |_| {})
            .is_err()
    );
    assert_eq!(c.verify().info.counts.full, 1);
}

#[test]
fn cache_has_no_conversation_or_tool_text_and_clear_preserves_other_files() {
    let c = Case::new();
    let original = fixture("mixed/stream.jsonl");
    fs::write(c.file(), &original).unwrap();
    let prefs = c.data.join("settings.json");
    fs::write(&prefs, b"keep").unwrap();
    let first = c.verify();
    let db = fs::read(c.db()).unwrap();
    for secret in [
        "fake-conversation-5967",
        "fake-secret-5967",
        "exec_command_end",
    ] {
        assert!(!db.windows(secret.len()).any(|b| b == secret.as_bytes()));
    }
    clear_cache(&c.data).unwrap();
    assert!(!c.db().exists());
    assert_eq!(fs::read(&prefs).unwrap(), b"keep");
    assert_eq!(fs::read(c.file()).unwrap(), original);
    assert_eq!(result(&c.verify().ledger), result(&first.ledger));
}

#[test]
fn reject_overlap_and_foreign_databases_without_touching_them() {
    let c = Case::new();
    let mut request = c.request(Mode::Refresh);
    request.data_dir = c.root.clone();
    assert!(request.run(&Cancel::default(), |_| {}).is_err());
    assert!(!c.root.join("data").exists());
    let mut request = c.request(Mode::Refresh);
    request.roots.clear();
    assert!(request.run(&Cancel::default(), |_| {}).is_err());
    assert!(!c.data.join("data").exists());
    fs::create_dir(c.data.join("data")).unwrap();
    fs::write(c.db(), b"not ours").unwrap();
    assert!(clear_cache(&c.data).is_err());
    assert_eq!(fs::read(c.db()).unwrap(), b"not ours");
}

#[test]
fn process_interruption_before_commit_preserves_the_prior_ledger() {
    // Exit without running Rust destructors to exercise SQLite crash recovery.
    if let Some(data) = std::env::var_os("AGENTDESK_TEST_INTERRUPTION_DATA") {
        let request = Request {
            data_dir: data.into(),
            roots: vec![
                std::env::var_os("AGENTDESK_TEST_INTERRUPTION_ROOT")
                    .unwrap()
                    .into(),
            ],
            mode: Mode::Refresh,
            synthetic: true,
        };
        request
            .run(&Cancel::default(), |p| {
                if matches!(p, Progress::Committing) {
                    std::process::exit(42);
                }
            })
            .unwrap();
        panic!("expected interrupted commit");
    }
    let c = Case::new();
    fs::write(c.file(), fixture("append/old.jsonl")).unwrap();
    let prior = c.verify();
    fs::write(c.file(), fixture("append/current.jsonl")).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "process_interruption_before_commit_preserves_the_prior_ledger",
        ])
        .env("AGENTDESK_TEST_INTERRUPTION_DATA", &c.data)
        .env("AGENTDESK_TEST_INTERRUPTION_ROOT", &c.root)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
    assert_eq!(result(&c.scan(Mode::Cached).ledger), result(&prior.ledger));
    assert_eq!(c.verify().info.counts.appended, 1);
}

#[test]
fn cli_reports_progress_offline_status_and_cache_lifecycle() {
    let c = Case::new();
    fs::write(c.file(), fixture("minimal/a.jsonl")).unwrap();
    let cli = |flags: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
            .arg("--data-dir")
            .arg(&c.data)
            .args(flags)
            .arg("--synthetic")
            .arg(&c.root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        if flags.contains(&"--progress") {
            assert!(String::from_utf8_lossy(&output.stderr).contains("1/1"));
        }
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let first = cli(&["--progress"]);
    assert_eq!(first["cache"]["counts"]["full"], 1);
    assert_eq!(cli(&[])["cache"]["counts"]["unchanged"], 1);
    let rebuilt = cli(&["--rebuild"]);
    assert_eq!(rebuilt["cache"]["counts"]["full"], 1);
    fs::rename(&c.root, c.root.with_file_name("away")).unwrap();
    let offline = cli(&[]);
    assert_eq!(offline["cache"]["status"], "stale");
    assert_eq!(offline["scanned_at"], rebuilt["scanned_at"]);
    assert_eq!(offline["confirmed"], first["confirmed"]);
    assert_eq!(cli(&["--cached"])["cache"]["status"], "cached");
    let cleared = std::process::Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
        .arg("--data-dir")
        .arg(&c.data)
        .arg("--clear-cache")
        .output()
        .unwrap();
    assert!(cleared.status.success());
    assert!(!c.db().exists());
}
