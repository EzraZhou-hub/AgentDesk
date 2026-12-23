use agentdesk_ledger::live::State;
use agentdesk_scanner::live::{Monitor, View};
use chrono::{DateTime, Local, TimeDelta, TimeZone};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const DESK: &str = r"D:\work\desk";

fn noon() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap()
}

/// Writes rows the way Codex does: one handle that stays open.
struct Codex {
    file: File,
    time: DateTime<Local>,
    total: u64,
}

impl Codex {
    fn create(dir: &Path, name: &str, time: DateTime<Local>) -> Self {
        fs::create_dir_all(dir).unwrap();
        let file = File::create_new(dir.join(name)).unwrap();
        let mut log = Self {
            file,
            time,
            total: 0,
        };
        log.row("session_meta", json!({"id": name, "cwd": DESK}));
        log
    }
    fn resume(path: &Path, time: DateTime<Local>, total: u64) -> Self {
        let file = OpenOptions::new().append(true).open(path).unwrap();
        Self { file, time, total }
    }
    fn row(&mut self, kind: &str, payload: Value) {
        let row = json!({"timestamp": self.time.to_rfc3339(), "type": kind, "payload": payload});
        writeln!(self.file, "{row}").unwrap();
    }
    fn event(&mut self, payload: Value) {
        self.row("event_msg", payload);
    }
    fn start(&mut self, turn: &str, model: &str) {
        self.event(json!({"type": "task_started", "turn_id": turn}));
        self.row(
            "turn_context",
            json!({"turn_id": turn, "model": model, "effort": "high", "cwd": DESK}),
        );
    }
    fn call(&mut self, tokens: u64) {
        self.total += tokens;
        let usage = |n: u64| json!({"input_tokens": n, "output_tokens": 0, "total_tokens": n});
        self.event(json!({"type": "token_count", "info": {
            "total_token_usage": usage(self.total), "last_token_usage": usage(tokens)}}));
    }
    fn end(&mut self, turn: &str) {
        self.event(
            json!({"type": "task_complete", "turn_id": turn, "last_agent_message": "secret-5967"}),
        );
    }
}

struct Case {
    _tmp: TempDir,
    root: PathBuf,
    monitor: Monitor,
}

impl Case {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("sessions");
        fs::create_dir(&root).unwrap();
        let monitor = Monitor::open(&root).unwrap();
        Self {
            _tmp: tmp,
            root,
            monitor,
        }
    }
    fn look(&mut self, now: DateTime<Local>) -> View {
        self.monitor.poll(now).unwrap();
        self.monitor.view(now)
    }
}

#[test]
fn rows_appear_while_codex_keeps_the_file_open() {
    let mut case = Case::new();
    let now = noon();
    assert!(case.look(now).live.workspaces.is_empty());
    let mut log = Codex::create(&case.root.join("2026/12/15"), "a.jsonl", now);
    log.start("t1", "gpt-x");
    let view = case.look(now);
    let space = &view.live.workspaces[0];
    assert_eq!(space.project.as_deref(), Some(DESK));
    assert_eq!(space.state, State::Running);
    assert_eq!(space.models[0].model.as_deref(), Some("gpt-x"));
    for (tokens, today) in [(100, 100), (40, 140), (7, 147)] {
        log.call(tokens);
        let view = case.look(now);
        assert_eq!(view.live.today.total, today);
        let model = &view.live.workspaces[0].models[0];
        assert_eq!(model.turn.as_ref().unwrap().total, today);
        assert_eq!(model.last.unwrap().input_tokens, tokens);
    }
    log.end("t1");
    let view = case.look(now);
    assert_eq!(view.live.workspaces[0].state, State::Idle);
    assert_eq!((view.live.today.total, view.unreadable), (147, 0));
}

#[test]
fn an_unfinished_row_waits_and_counts_once() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.call(100);
    let path = case.root.join("a.jsonl");
    let whole = fs::read(&path).unwrap();
    let cut = whole.len() - 30;
    fs::write(&path, &whole[..cut]).unwrap();
    for _ in 0..2 {
        assert_eq!(case.look(now).live.today.total, 0);
    }
    let mut rest = OpenOptions::new().append(true).open(&path).unwrap();
    rest.write_all(&whole[cut..]).unwrap();
    for _ in 0..2 {
        assert_eq!(case.look(now).live.today.total, 100);
    }
}

#[test]
fn old_sessions_stay_unread_until_resumed() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "old.jsonl", now - TimeDelta::days(5));
    log.start("t1", "gpt-old");
    log.call(5000);
    log.end("t1");
    let total = log.total;
    drop(log);
    let view = case.look(now);
    assert!(view.live.workspaces.is_empty() && view.live.calls.is_empty());

    let mut log = Codex::resume(&case.root.join("old.jsonl"), now, total);
    // Opening it is not work yet.
    log.event(json!({"type": "thread_settings_applied"}));
    assert!(case.look(now).live.workspaces.is_empty());
    // The model and folder are only named in the old part.
    log.event(json!({"type": "task_started", "turn_id": "t2"}));
    log.call(60);
    let view = case.look(now);
    let space = &view.live.workspaces[0];
    assert_eq!(
        (space.project.as_deref(), space.state),
        (Some(DESK), State::Running)
    );
    assert_eq!(space.models[0].model.as_deref(), Some("gpt-old"));
    assert_eq!(space.models[0].turn.as_ref().unwrap().total, 60);
    assert_eq!((view.live.today.total, view.live.calls.len()), (60, 1));
    assert_eq!(view.finished, 0, "old turns are not news");
}

#[test]
fn a_new_day_lets_go_of_finished_sessions() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.call(100);
    log.end("t1");
    assert_eq!(case.look(now).live.today.total, 100);
    let tomorrow = now + TimeDelta::days(1);
    let view = case.look(tomorrow);
    assert_eq!((view.live.today.total, view.live.calls.len()), (0, 0));
    log.time = tomorrow;
    log.start("t2", "gpt-x");
    log.call(30);
    let view = case.look(tomorrow);
    assert_eq!(view.live.today.total, 30);
    assert_eq!(view.live.workspaces[0].state, State::Running);
}

#[test]
fn rewritten_and_deleted_logs_do_not_double_count() {
    let mut case = Case::new();
    let now = noon();
    let path = case.root.join("a.jsonl");
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.call(100);
    let short = fs::read(&path).unwrap();
    log.call(50);
    assert_eq!(case.look(now).live.today.total, 150);
    drop(log);

    fs::write(&path, &short).unwrap();
    assert_eq!(case.look(now).live.today.total, 100);

    // A different file under the same name, longer than the one before.
    fs::remove_file(&path).unwrap();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t9", "gpt-y");
    for _ in 0..5 {
        log.call(1);
    }
    let view = case.look(now);
    assert_eq!((view.live.today.total, view.live.calls.len()), (5, 5));
    drop(log);

    fs::remove_file(&path).unwrap();
    let view = case.look(now);
    assert_eq!(view.live.today.total, 0);
    assert!(view.live.workspaces.is_empty());
}

#[test]
fn an_offline_folder_is_an_error_and_recovers() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.call(100);
    let total = log.total;
    drop(log);
    assert_eq!(case.look(now).live.today.total, 100);

    let away = case.root.with_file_name("away");
    fs::rename(&case.root, &away).unwrap();
    assert!(case.monitor.poll(now).is_err());
    assert!(Monitor::open(&case.root).is_err());
    assert_eq!(case.monitor.view(now).live.today.total, 100);

    fs::rename(&away, &case.root).unwrap();
    Codex::resume(&case.root.join("a.jsonl"), now, total).call(20);
    assert_eq!(case.look(now).live.today.total, 120);
}

#[test]
fn finished_turns_are_reported_after_the_first_look() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    for turn in ["t1", "t2"] {
        log.start(turn, "gpt-x");
        log.end(turn);
    }
    assert_eq!(case.look(now).finished, 0);
    log.start("t3", "gpt-x");
    assert_eq!(case.look(now).finished, 0);
    log.end("t3");
    assert_eq!(case.look(now).finished, 1);
    // A short session can start and end between two looks.
    let mut quick = Codex::create(&case.root, "b.jsonl", now);
    quick.start("q1", "codex-auto-review");
    quick.end("q1");
    assert_eq!(case.look(now).finished, 2);
    assert_eq!(case.look(now).finished, 2);
}

#[test]
fn snapshots_never_contain_conversation_text() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.row(
        "response_item",
        json!({"type": "message", "content": [{"text": "secret-5967"}]}),
    );
    log.call(100);
    log.end("t1");
    let text = serde_json::to_string(&case.look(now)).unwrap();
    assert!(!text.contains("secret-5967"));
    let view: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(view["today"]["total"], 100);
    assert_eq!(
        (&view["finished"], &view["unreadable"]),
        (&json!(0), &json!(0))
    );
}

#[test]
fn many_idle_logs_are_checked_in_batches() {
    let mut case = Case::new();
    let now = noon();
    for i in 0..600 {
        Codex::create(
            &case.root,
            &format!("{i:03}.jsonl"),
            now - TimeDelta::days(9),
        );
    }
    assert!(case.look(now).live.workspaces.is_empty());
    Codex::resume(&case.root.join("599.jsonl"), now, 0).start("t1", "gpt-x");
    let seen = (0..3).any(|_| !case.look(now).live.workspaces.is_empty());
    assert!(seen);
}

#[test]
fn archives_and_other_files_are_left_alone() {
    let mut case = Case::new();
    let now = noon();
    for name in ["old.jsonl.zst", "notes.txt"] {
        Codex::create(&case.root, name, now).start("t1", "gpt-x");
    }
    let view = case.look(now);
    assert!(view.live.workspaces.is_empty());
    assert_eq!(view.unreadable, 0);
}

#[cfg(windows)]
#[test]
fn one_locked_log_does_not_hide_the_others() {
    use std::os::windows::fs::OpenOptionsExt;
    let mut case = Case::new();
    let now = noon();
    for name in ["a.jsonl", "b.jsonl"] {
        let mut log = Codex::create(&case.root, name, now);
        log.start("t1", "gpt-x");
        log.call(100);
    }
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(case.root.join("a.jsonl"))
        .unwrap();
    let view = case.look(now);
    assert_eq!((view.live.today.total, view.unreadable), (100, 1));
    drop(lock);
    let view = case.look(now);
    assert_eq!((view.live.today.total, view.unreadable), (200, 0));
}

#[test]
fn quota_comes_from_official_logs_even_idle_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let reset = (noon() + TimeDelta::days(3)).timestamp();
    let log = |name: &str, provider: &str, time: DateTime<Local>, used: f64| {
        let at = time.to_rfc3339();
        let rows = [
            json!({"timestamp": at, "type": "session_meta",
                   "payload": {"id": name, "cwd": DESK, "model_provider": provider}}),
            json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": null,
                "rate_limits": {"limit_id": "codex", "secondary": null, "primary":
                    {"window_minutes": 10080, "used_percent": used, "resets_at": reset}}}}),
        ];
        fs::write(
            tmp.path().join(name),
            rows.map(|r| format!("{r}\n")).concat(),
        )
        .unwrap();
    };
    // Yesterday's log is otherwise left unread. A third party's limits are not ours.
    log("old.jsonl", "openai", noon() - TimeDelta::days(1), 40.0);
    log(
        "other.jsonl",
        "custom",
        noon() - TimeDelta::minutes(1),
        90.0,
    );
    let mut monitor = Monitor::open(tmp.path()).unwrap();
    monitor.poll(noon()).unwrap();
    let quota = monitor.view(noon()).quota.unwrap();
    let left: Vec<_> = quota.windows.iter().map(|w| (w.minutes, w.left)).collect();
    assert_eq!(left, [(10080, Some(60.0))]);
    assert!(quota.stale);
}
