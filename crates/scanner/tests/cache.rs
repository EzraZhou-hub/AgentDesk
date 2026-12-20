use agentdesk_ledger::{Ledger, Query};
use agentdesk_scanner::{Cancel, Mode, Outcome, Progress, Request, clear_cache};
use rusqlite::Connection;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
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

/// Same settings as Codex: level 3, one frame and no checksum.
fn pack(bytes: &[u8]) -> Vec<u8> {
    zstd::encode_all(bytes, 3).unwrap()
}

/// The first `keep` bytes stay readable. The block after them is cut in half.
fn cut(bytes: &[u8], keep: usize) -> Vec<u8> {
    let mut encoder = zstd::Encoder::new(Vec::new(), 3).unwrap();
    encoder.write_all(&bytes[..keep]).unwrap();
    encoder.flush().unwrap();
    let mark = encoder.get_ref().len();
    encoder.write_all(&bytes[keep..]).unwrap();
    let mut packed = encoder.finish().unwrap();
    packed.truncate(mark + (packed.len() - mark) / 2);
    packed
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
    fn archive(&self) -> PathBuf {
        self.root.join("a.jsonl.zst")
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
    fs::write(c.root.join("b.jsonl.zst"), pack(&original)).unwrap();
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

#[test]
fn archives_are_reused_until_their_bytes_change() {
    let c = Case::new();
    let packed = pack(&fixture("append/middle.jsonl"));
    fs::write(c.archive(), &packed).unwrap();
    let first = c.verify();
    assert_eq!(first.info.counts.full, 1);
    assert_eq!(result(&first.ledger)["confirmed"]["total"], 160);
    assert_eq!(c.verify().info.counts.unchanged, 1);
    // Nothing is unpacked next to the source.
    assert_eq!(fs::read(c.archive()).unwrap(), packed);
    assert_eq!(fs::read_dir(&c.root).unwrap().count(), 1);
    fs::write(c.archive(), pack(&fixture("append/current.jsonl"))).unwrap();
    let changed = c.verify();
    assert_eq!(changed.info.counts.full, 1);
    assert_eq!(result(&changed.ledger)["confirmed"]["total"], 202);
}

#[test]
fn compressing_and_restoring_a_log_neither_loses_nor_doubles_usage() {
    let c = Case::new();
    let check = |total: u64, removed: usize| {
        let out = c.verify();
        let report = result(&out.ledger);
        assert_eq!(report["confirmed"]["total"], total);
        assert_eq!(report["sources"].as_array().unwrap().len(), 1);
        assert_eq!(out.info.counts.removed, removed);
    };
    let idle = fixture("append/middle.jsonl");
    fs::write(c.file(), &idle).unwrap();
    check(160, 0);
    // Codex publishes the archive before it deletes the plain log.
    fs::write(c.archive(), pack(&idle)).unwrap();
    check(160, 0);
    fs::remove_file(c.file()).unwrap();
    check(160, 1);
    // Resuming restores the plain log, deletes the archive and then appends.
    fs::write(c.file(), &idle).unwrap();
    check(160, 1);
    fs::remove_file(c.archive()).unwrap();
    fs::write(c.file(), fixture("append/current.jsonl")).unwrap();
    check(202, 0);
}

#[test]
fn damaged_archives_are_flagged_without_failing_the_scan() {
    let c = Case::new();
    fs::write(c.file(), fixture("append/current.jsonl")).unwrap();
    let packed = pack(&fixture("minimal/a.jsonl"));
    let mut altered = packed.clone();
    altered[packed.len() / 2..].fill(0xff);
    let path = |name: &str| c.root.join(format!("{name}.jsonl.zst"));
    fs::write(path("altered"), altered).unwrap();
    fs::write(path("empty"), b"").unwrap();
    fs::write(path("foreign"), b"not an archive").unwrap();
    fs::write(path("short"), &packed[..packed.len() / 2]).unwrap();
    for unchanged in [0, 5] {
        let out = c.verify();
        assert_eq!(out.info.counts.unchanged, unchanged);
        let report = result(&out.ledger);
        assert_eq!(report["confirmed"]["total"], 202);
        assert_eq!(report["damaged"], 4);
        assert_eq!(report["duplicates"], 0);
        let flagged = report["events"].as_array().unwrap().iter();
        assert_eq!(
            flagged.filter(|e| e["rule"] == "damaged_archive").count(),
            4
        );
    }
    for name in ["altered", "empty", "foreign"] {
        fs::remove_file(path(name)).unwrap();
    }
    fs::write(path("short"), packed).unwrap();
    let repaired = result(&c.verify().ledger);
    assert_eq!(repaired["confirmed"]["total"], 2102);
    assert_eq!(repaired["damaged"], 0);
}

#[test]
fn damaged_copy_does_not_dispute_the_intact_log() {
    let c = Case::new();
    let full = fixture("append/current.jsonl");
    fs::write(c.file(), &full).unwrap();
    // The cut falls inside the last line, after two readable counts.
    fs::write(c.root.join("b.jsonl.zst"), cut(&full, full.len() - 40)).unwrap();
    let report = result(&c.verify().ledger);
    assert_eq!(report["confirmed"]["total"], 202);
    assert_eq!(report["review"], 1);
    let lost = &report["events"][3];
    assert_eq!(lost["rule"], "damaged_archive");
    assert_eq!(lost["line"], 6);
}

#[test]
fn a_log_that_codex_is_still_writing_is_not_a_failed_source() {
    let c = Case::new();
    let old = fixture("append/old.jsonl");
    let full = fixture("append/current.jsonl");
    fs::write(c.file(), &old).unwrap();
    let done = AtomicBool::new(false);
    thread::scope(|s| {
        s.spawn(|| {
            let mut log = fs::OpenOptions::new().append(true).open(c.file()).unwrap();
            // Limited, so that a failing scan cannot fill the disk.
            for _ in 0..100_000 {
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let row = br#"{"type":"event_msg","payload":{"type":"agent_message"}}"#;
                log.write_all(row).unwrap();
                log.write_all(b"\n").unwrap();
            }
            log.write_all(&full[old.len()..]).unwrap();
        });
        let scans: Vec<_> = (0..20)
            .map(|_| c.request(Mode::Refresh).run(&Cancel::default(), |_| {}))
            .map(|out| out.map_or("failed", |out| out.info.status))
            .collect();
        done.store(true, Ordering::Relaxed);
        assert_eq!(scans, ["fresh"; 20]);
    });
    assert_eq!(result(&c.verify().ledger)["confirmed"]["total"], 202);
}

#[test]
fn a_log_compressed_or_restored_during_the_scan_is_still_counted() {
    let c = Case::new();
    let log = fixture("append/current.jsonl");
    let scan = |from: &Path, to: &Path, bytes: &[u8]| {
        let out = c
            .request(Mode::Refresh)
            .run(&Cancel::default(), |p| {
                if matches!(p, Progress::Reading { completed: 0, .. }) {
                    fs::write(to, bytes).unwrap();
                    fs::remove_file(from).unwrap();
                }
            })
            .unwrap();
        assert_eq!(out.info.status, "fresh");
        let report = result(&out.ledger);
        assert_eq!(report["confirmed"]["total"], 202);
        assert_eq!(report["sources"].as_array().unwrap().len(), 1);
        assert_eq!(report, result(&c.verify().ledger));
    };
    fs::write(c.file(), &log).unwrap();
    scan(&c.file(), &c.archive(), &pack(&log));
    scan(&c.archive(), &c.file(), &log);
}
