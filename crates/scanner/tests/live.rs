use agentdesk_ledger::{
    Tool,
    live::{Stage, State},
    quota::{Age, claude::Answers},
};
use agentdesk_scanner::live::{Monitor, Plan, View, away, view};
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
        let monitor = Monitor::open(&root, Tool::Codex).unwrap();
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
    assert!(case.look(now).live.tasks.is_empty());
    let mut log = Codex::create(&case.root.join("2026/12/15"), "a.jsonl", now);
    log.start("t1", "gpt-x");
    let view = case.look(now);
    let task = &view.live.tasks[0];
    assert_eq!(task.project.as_deref(), Some(DESK));
    assert_eq!(task.state, State::Running);
    assert_eq!(task.models[0].model.as_deref(), Some("gpt-x"));
    let log_file = task.log.as_ref().unwrap();
    assert!(log_file.is_absolute() && log_file.ends_with("2026/12/15/a.jsonl"));
    for (tokens, today) in [(100, 100), (40, 140), (7, 147)] {
        log.call(tokens);
        let view = case.look(now);
        assert_eq!(view.live.today.total, today);
        let model = &view.live.tasks[0].models[0];
        assert_eq!(model.turn.as_ref().unwrap().total, today);
        assert_eq!(model.last.unwrap().input_tokens, tokens);
    }
    log.end("t1");
    let view = case.look(now);
    assert_eq!(view.live.tasks[0].state, State::Finished);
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

/// RUSTSEC-2026-0650. Needs the features of the desktop program, so it only
/// says something with `--workspace --all-features`.
#[test]
fn a_row_that_hides_its_depth_does_not_end_the_program() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    log.call(100);
    let mut deep = "1".to_string();
    for _ in 0..400 {
        let text = format!("{}{deep}{}", "[".repeat(120), "]".repeat(120));
        let text = text.replace('\\', r"\u005c").replace('"', r"\u0022");
        deep = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
    }
    let time = now.to_rfc3339();
    let row = format!(r#"{{"timestamp":"{time}","type":"response_item","payload":{deep}}}"#);
    writeln!(log.file, "{row}").unwrap();
    log.call(40);
    assert_eq!(case.look(now).live.today.total, 140);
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
    assert!(view.live.tasks.is_empty() && view.live.calls.is_empty());

    let mut log = Codex::resume(&case.root.join("old.jsonl"), now, total);
    // Opening it is not work yet.
    log.event(json!({"type": "thread_settings_applied"}));
    assert!(case.look(now).live.tasks.is_empty());
    // The model and folder are only named in the old part.
    log.event(json!({"type": "task_started", "turn_id": "t2"}));
    log.call(60);
    let view = case.look(now);
    let task = &view.live.tasks[0];
    assert_eq!(
        (task.project.as_deref(), task.state),
        (Some(DESK), State::Running)
    );
    assert_eq!(task.models[0].model.as_deref(), Some("gpt-old"));
    assert_eq!(task.models[0].turn.as_ref().unwrap().total, 60);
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
    assert_eq!(view.live.tasks[0].state, State::Running);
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
    assert!(view.live.tasks.is_empty());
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
    assert!(Monitor::open(&case.root, Tool::Codex).is_err());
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
fn names_are_read_only_when_asked_for() {
    let mut case = Case::new();
    let now = noon();
    Codex::create(&case.root, "a", now).start("t1", "gpt-x");
    fs::rename(case.root.join("a"), case.root.join("a.jsonl")).unwrap();
    let index = case.root.with_file_name("session_index.jsonl");
    let name = |view: View| view.live.tasks[0].name.clone();
    // Nothing needs the file to be there.
    case.monitor.show_names(true);
    assert_eq!(name(case.look(now)), None);
    let row = |id: &str, name: &str| format!("{}\n", json!({"id": id, "thread_name": name}));
    let rows = [row("a", "old name"), row("a", "name"), row("b", "other")];
    fs::write(&index, rows.concat() + "{\"id\": \"a\", tru\n").unwrap();
    case.monitor.show_names(false);
    assert_eq!(name(case.look(now)), None);
    case.monitor.show_names(true);
    assert_eq!(name(case.look(now)).as_deref(), Some("name"));
    let mut file = OpenOptions::new().append(true).open(&index).unwrap();
    file.write_all(row("a", "new name").as_bytes()).unwrap();
    assert_eq!(name(case.look(now)).as_deref(), Some("new name"));
    case.monitor.show_names(false);
    assert_eq!(name(case.look(now)), None);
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
    assert!(case.look(now).live.tasks.is_empty());
    Codex::resume(&case.root.join("599.jsonl"), now, 0).start("t1", "gpt-x");
    let seen = (0..3).any(|_| !case.look(now).live.tasks.is_empty());
    assert!(seen);
}

#[test]
fn catching_up_leaves_no_idle_log_for_later() {
    let mut case = Case::new();
    let now = noon();
    let name = |i| format!("{i:03}.jsonl");
    for i in 0..600 {
        Codex::create(&case.root, &name(i), now - TimeDelta::days(9));
    }
    case.monitor.catch_up(now).unwrap();
    for i in [0, 299, 300, 301, 599] {
        Codex::resume(&case.root.join(name(i)), now, 0).start("t1", "gpt-x");
    }
    case.monitor.catch_up(now).unwrap();
    assert_eq!(case.monitor.view(now).live.tasks.len(), 5);
}

#[test]
fn archives_and_other_files_are_left_alone() {
    let mut case = Case::new();
    let now = noon();
    for name in ["old.jsonl.zst", "notes.txt"] {
        Codex::create(&case.root, name, now).start("t1", "gpt-x");
    }
    let view = case.look(now);
    assert!(view.live.tasks.is_empty());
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
    let log = |name: &str, provider: &str, time: DateTime<Local>, limits: Value| {
        let at = time.to_rfc3339();
        let usage = json!({"input_tokens": 7, "output_tokens": 0, "total_tokens": 7});
        let info = json!({"total_token_usage": usage, "last_token_usage": usage});
        let rows = [
            json!({"timestamp": at, "type": "session_meta",
                   "payload": {"id": name, "cwd": DESK, "model_provider": provider}}),
            json!({"timestamp": at, "type": "event_msg",
                   "payload": {"type": "token_count", "info": info, "rate_limits": limits}}),
        ];
        fs::write(
            tmp.path().join(name),
            rows.map(|r| format!("{r}\n")).concat(),
        )
        .unwrap();
    };
    let week = |used: f64| {
        json!({"limit_id": "codex", "secondary": null, "primary":
            {"window_minutes": 10080, "used_percent": used, "resets_at": reset}})
    };
    let age = || {
        let mut monitor = Monitor::open(tmp.path(), Tool::Codex).unwrap();
        monitor.poll(noon()).unwrap();
        let quotas = monitor.view(noon()).quotas;
        let [quota] = &quotas[..] else {
            panic!("one tool has one quota: {quotas:?}");
        };
        let left: Vec<_> = quota.windows.iter().map(|w| (w.minutes, w.left)).collect();
        assert_eq!(left, [(10080, Some(60.0))]);
        assert!(quota.tool == Tool::Codex && quota.file.is_none());
        quota.age
    };
    // Yesterday's log is otherwise left unread. A third party's limits are not ours.
    log(
        "old.jsonl",
        "openai",
        noon() - TimeDelta::days(1),
        week(40.0),
    );
    let recent = noon() - TimeDelta::minutes(1);
    log("other.jsonl", "custom", recent, week(90.0));
    assert_eq!(age(), Age::Unused);
    // Another old one went on after that and does not say what is left.
    let credits = json!({"limit_id": "premium", "primary": null, "secondary": null});
    log(
        "later.jsonl",
        "openai",
        noon() - TimeDelta::hours(23),
        credits,
    );
    assert_eq!(age(), Age::Behind);
}

/// Writes rows the way Claude Code does: every row opens the file again.
struct Claude {
    path: PathBuf,
    time: DateTime<Local>,
}

impl Claude {
    fn create(root: &Path, id: &str, time: DateTime<Local>) -> Self {
        let folder = root.join("D--work-desk");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{id}.jsonl"));
        File::create_new(&path).unwrap();
        Self { path, time }
    }
    fn row(&self, mut row: Value) {
        row["timestamp"] = self.time.to_rfc3339().into();
        row["sessionId"] = self.path.file_stem().unwrap().to_str().into();
        row["cwd"] = DESK.into();
        self.write(&row);
    }
    fn write(&self, row: &Value) {
        let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
        writeln!(file, "{row}").unwrap();
    }
    fn prompt(&self) {
        let message = json!({"role": "user", "content": "secret-5967"});
        self.row(json!({"type": "user", "message": message}));
    }
    fn answer(&self, id: &str, stop: &str, tokens: u64) {
        let usage = json!({"input_tokens": tokens, "output_tokens": 0});
        let message = json!({"id": id, "model": "claude-opus-5-6", "role": "assistant",
            "content": [{"type": "text", "text": "secret-5967"}],
            "stop_reason": stop, "usage": usage});
        self.row(json!({"type": "assistant", "message": message}));
    }
    fn title(&self, title: &str) {
        self.write(&json!({"type": "custom-title", "customTitle": title}));
    }
}

/// Writes down used percentages the way the desktop app of Claude does.
fn record(file: &Path, version: u64, samples: &[(DateTime<Local>, u64, u64)]) {
    let row = |&(time, five, week): &(DateTime<Local>, u64, u64)| {
        json!({"t": time.timestamp_millis(), "org": "secret-5967",
            "u": {"fh": five, "sd": week}})
    };
    let rows: Vec<_> = samples.iter().map(row).collect();
    let text = json!({"version": version, "samples": rows}).to_string();
    fs::write(file, text).unwrap();
}

#[test]
fn claude_has_its_quota_in_a_file_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let ago = |minutes| noon() - TimeDelta::minutes(minutes);
    let [old, new] = ["old.json", "new.json"].map(|name| tmp.path().join(name));
    let places = vec![old.clone(), new.clone()];
    let plan = Plan::new(move || places.clone(), Answers::default());
    let monitor = Monitor::open(tmp.path(), Tool::Claude).unwrap();
    let mut monitor = monitor.with_plan(plan);
    let mut look = || {
        monitor.poll(noon()).unwrap();
        let view = monitor.view(noon());
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains("secret-5967")
        );
        assert!(view.quotas.iter().all(|q| q.tool == Tool::Claude));
        let quota = view.quotas.into_iter().next()?;
        let left: Vec<_> = quota.windows.iter().map(|w| w.left.unwrap()).collect();
        Some((quota.file.unwrap(), left))
    };
    assert_eq!(look(), None);
    record(&old, 2, &[(ago(60), 5, 6)]);
    assert_eq!(look(), Some((old.clone(), vec![95.0, 94.0])));
    // The app keeps it somewhere else now.
    record(&new, 2, &[(ago(30), 10, 20)]);
    let latest = Some((new.clone(), vec![90.0, 80.0]));
    assert_eq!(look(), latest);
    // While it is being written, it still says what it said before.
    for part in ["", "{\"version\": 2, \"samp"] {
        fs::write(&new, part).unwrap();
        assert_eq!(look(), latest);
    }
    record(&new, 2, &[(ago(30), 10, 20), (ago(5), 11, 21)]);
    assert_eq!(look(), Some((new.clone(), vec![89.0, 79.0])));
    // There is nothing to go by in a form that nobody knows.
    fs::remove_file(&old).unwrap();
    record(&new, 3, &[(ago(5), 11, 21)]);
    assert_eq!(look(), None);
    // Two writes at once can get the same time, so this one is longer.
    record(&new, 2, &[(ago(5), 11, 21), (ago(4), 12, 22)]);
    assert!(look().is_some());
    fs::remove_file(&new).unwrap();
    assert_eq!(look(), None);
}

#[test]
fn a_reset_goes_by_answers_from_before_and_in_the_log() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("usage.json");
    let midnight = noon() - TimeDelta::hours(12);
    let after = |minutes| midnight + TimeDelta::minutes(minutes);
    // The ledger knows of these. The logs of yesterday are not read again.
    let mut before = Answers::default();
    before.add(after(-600));
    before.add(after(-200));
    let places = vec![file.clone()];
    let plan = Plan::new(move || places.clone(), before);
    let root = tmp.path().join("projects");
    let mut log = Claude::create(&root, "a", after(130));
    let monitor = Monitor::open(&root, Tool::Claude).unwrap();
    let mut monitor = monitor.with_plan(plan);
    let mut resets = |minutes| {
        monitor.poll(after(minutes)).unwrap();
        let quota = monitor.view(after(minutes)).quotas.remove(0);
        quota.windows[0].resets
    };
    record(&file, 2, &[(after(30), 40, 50)]);
    assert_eq!(resets(31), Some(after(100)));
    log.prompt();
    log.answer("msg_1", "tool_use", 7);
    record(&file, 2, &[(after(30), 40, 50), (after(140), 2, 51)]);
    assert_eq!(resets(141), Some(after(130 + 300)));
    // It is not needed any more for what was known by then.
    log.time = after(150);
    fs::remove_file(&log.path).unwrap();
    assert_eq!(resets(151), Some(after(130 + 300)));
}

#[test]
fn both_tools_share_one_view() {
    let mut case = Case::new();
    let now = noon();
    let mut codex = Codex::create(&case.root, "a.jsonl", now);
    codex.start("t1", "gpt-x");
    codex.call(100);
    let root = case.root.with_file_name("projects");
    let log = Claude::create(&root, "b", now);
    log.prompt();
    log.answer("msg_1", "tool_use", 40);
    let mut claude = Monitor::open(&root, Tool::Claude).unwrap();
    claude.poll(now).unwrap();
    case.monitor.poll(now).unwrap();

    let both = view(&[&case.monitor, &claude], now);
    assert_eq!(both.tools, [Tool::Codex, Tool::Claude]);
    let mut tasks: Vec<_> = both.live.tasks.iter().map(|t| (t.tool, t.state)).collect();
    tasks.sort_by_key(|t| t.0);
    let running = |tool| (tool, State::Running);
    assert_eq!(tasks, [running(Tool::Codex), running(Tool::Claude)]);
    assert_eq!(both.live.today.total, 140);
    let split: Vec<_> = both.live.split.iter().map(|p| p.today.total).collect();
    assert_eq!(split, [100, 40]);
    let text = serde_json::to_string(&both).unwrap();
    assert!(!text.contains("secret-5967"));

    // Turns that end in either of them leave the ledger behind.
    codex.end("t1");
    log.answer("msg_2", "end_turn", 2);
    claude.poll(now).unwrap();
    let both = view(&[&case.monitor, &claude], now);
    assert_eq!((both.finished, both.live.today.total), (1, 142));
    case.monitor.poll(now).unwrap();
    assert_eq!(view(&[&case.monitor, &claude], now).finished, 2);
    // Each can be watched alone.
    assert_eq!(claude.view(now).tools, [Tool::Claude]);
    assert_eq!(claude.view(now).live.today.total, 42);
}

#[test]
fn old_claude_logs_stay_unread_whatever_they_end_with() {
    let tmp = tempfile::tempdir().unwrap();
    let now = Local::now();
    let mut log = Claude::create(tmp.path(), "a", now - TimeDelta::days(5));
    log.prompt();
    log.answer("msg_1", "end_turn", 5000);
    // The last rows carry no time.
    log.title("secret-5967");
    let mut monitor = Monitor::open(tmp.path(), Tool::Claude).unwrap();
    let mut look = || {
        monitor.poll(now).unwrap();
        monitor.view(now).live
    };
    assert!(look().tasks.is_empty());
    log.time = now;
    log.prompt();
    log.answer("msg_2", "tool_use", 60);
    let live = look();
    assert_eq!((live.today.total, live.calls.len()), (60, 1));
    assert_eq!(live.tasks[0].opened.unwrap().date_naive(), now.date_naive());
}

#[test]
fn turning_names_on_reads_them_from_the_log() {
    let tmp = tempfile::tempdir().unwrap();
    let now = noon();
    let log = Claude::create(tmp.path(), "a", now);
    log.title("old name");
    log.prompt();
    log.answer("msg_1", "end_turn", 7);
    let mut monitor = Monitor::open(tmp.path(), Tool::Claude).unwrap();
    let mut look = |on: Option<bool>| {
        if let Some(on) = on {
            monitor.show_names(on);
        }
        monitor.poll(now).unwrap();
        let view = monitor.view(now);
        assert_eq!((view.finished, view.live.today.total), (0, 7));
        view.live.tasks[0].name.clone()
    };
    assert_eq!(look(None), None);
    assert_eq!(look(Some(true)).as_deref(), Some("old name"));
    log.title("name");
    assert_eq!(look(Some(true)).as_deref(), Some("name"));
    assert_eq!(look(Some(false)), None);
}

/// When this process was created, as Windows tells the time.
#[cfg(windows)]
fn born() -> u64 {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) };
    assert_ne!(ok, 0);
    u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime)
}

#[cfg(windows)]
#[test]
fn an_open_session_is_known_by_its_process() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("projects");
    let registry = tmp.path().join("sessions");
    fs::create_dir(&registry).unwrap();
    let start = noon();
    let log = Claude::create(&root, "a", start);
    log.prompt();
    let after = |seconds| start + TimeDelta::seconds(seconds);
    let pid = std::process::id();
    let file = registry.join(format!("{pid}.json"));
    let entry = |born: u64, status: &str, waits: Option<&str>, since: i64| {
        let entry = json!({"pid": pid, "sessionId": "a", "procStart": born.to_string(),
            "startedAt": start.timestamp_millis(), "status": status,
            "statusUpdatedAt": after(since).timestamp_millis(),
            "waitingFor": waits, "name": "secret-5967"});
        fs::write(&file, entry.to_string()).unwrap();
    };
    // Keys are kept next to the entries.
    fs::write(registry.join(format!("{pid}.key")), "secret-5967").unwrap();
    fs::write(registry.join("notes.json"), "{\"sessionId\": \"a\"}").unwrap();
    let mut monitor = Monitor::open(&root, Tool::Claude).unwrap();
    let mut look = |seconds| {
        let now = after(seconds);
        monitor.poll(now).unwrap();
        let view = monitor.view(now);
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains("secret-5967")
        );
        let task = view.live.tasks.first();
        task.map(|t| (t.state, (t.since - start).num_seconds(), t.pid))
    };
    let running = Some((State::Running, 0, Some(pid)));
    assert_eq!(look(1), Some((State::Running, 0, None)));
    assert_eq!(look(1000), Some((State::Stalled, 0, None)));

    entry(born(), "busy", None, 0);
    assert_eq!(look(1000), running);
    for (waits, state) in [
        (Some("permission prompt"), State::Approval),
        (Some("sandbox request"), State::Approval),
        (Some("worker request"), State::Approval),
        (Some("input needed"), State::Asking),
        (None, State::Asking),
    ] {
        entry(born(), "waiting", waits, 60);
        assert_eq!(look(90), Some((state, 60, Some(pid))), "{waits:?}");
    }
    // The user opened that one, and work can go on behind it.
    entry(born(), "waiting", Some("dialog open"), 60);
    assert_eq!(look(90), running);
    // An entry that is just being written says nothing new.
    entry(born(), "waiting", Some("input needed"), 60);
    look(90);
    fs::write(&file, "{\"pid\": ").unwrap();
    assert_eq!(look(90), Some((State::Asking, 60, Some(pid))));
    entry(born(), "idle", None, 60);
    assert_eq!(look(90), Some((State::Interrupted, 60, Some(pid))));

    entry(born(), "busy", None, 0);
    assert_eq!(look(90), running);
    fs::remove_file(&file).unwrap();
    assert_eq!(look(90), Some((State::Interrupted, 0, None)));
}

#[cfg(windows)]
#[test]
fn an_entry_of_another_process_says_that_its_own_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("projects");
    fs::create_dir(tmp.path().join("sessions")).unwrap();
    let now = noon();
    for id in ["reused", "ended", "foreign"] {
        Claude::create(&root, id, now).prompt();
    }
    let entry = |pid: u32, id: &str, born: String| {
        let time = now.timestamp_millis();
        let entry = json!({"pid": pid, "sessionId": id, "procStart": born,
            "startedAt": time, "status": "busy", "statusUpdatedAt": time});
        let file = tmp.path().join(format!("sessions/{pid}.json"));
        fs::write(file, entry.to_string()).unwrap();
    };
    // Process ids are used again. No process has an odd one.
    entry(std::process::id(), "reused", (born() - 1).to_string());
    entry(u32::MAX, "ended", born().to_string());
    // A process in a virtual machine has another way to tell the time.
    entry(3, "foreign", "123456".into());
    let mut monitor = Monitor::open(&root, Tool::Claude).unwrap();
    monitor.poll(now).unwrap();
    let mut tasks: Vec<_> = monitor.view(now).live.tasks;
    tasks.sort_by(|a, b| a.id.cmp(&b.id));
    let states: Vec<_> = tasks
        .iter()
        .map(|t| (t.id.as_deref().unwrap(), t.state))
        .collect();
    assert_eq!(
        states,
        [
            ("ended", State::Interrupted),
            ("foreign", State::Running),
            ("reused", State::Interrupted)
        ]
    );
}

#[cfg(windows)]
#[test]
fn an_entry_without_a_status_leaves_it_to_the_log() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("projects");
    fs::create_dir(tmp.path().join("sessions")).unwrap();
    let start = noon();
    Claude::create(&root, "a", start).prompt();
    let pid = std::process::id();
    let entry = |born: u64| {
        let entry = json!({"pid": pid, "sessionId": "a", "procStart": born.to_string(),
            "startedAt": start.timestamp_millis()});
        let file = tmp.path().join(format!("sessions/{pid}.json"));
        fs::write(file, entry.to_string()).unwrap();
    };
    let mut monitor = Monitor::open(&root, Tool::Claude).unwrap();
    let mut look = |seconds| {
        let now = start + TimeDelta::seconds(seconds);
        monitor.poll(now).unwrap();
        monitor.view(now).live.tasks[0].state
    };
    // As it is for a moment after a session was opened.
    entry(born());
    assert_eq!(look(1), State::Running);
    assert_eq!(look(1000), State::Stalled);
    // That the process ended is clear without it.
    entry(born() - 1);
    assert_eq!(look(1), State::Interrupted);
}

#[test]
fn a_night_away_is_remembered_until_someone_is_back() {
    let at = |day, hour, minute| {
        let time = Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
        time.unwrap()
    };
    let (left, back) = (at(15, 21, 0), at(16, 8, 30));
    for remembers in [true, false] {
        let mut case = Case::new();
        let tmp = tempfile::tempdir().unwrap();
        let mut claude = Monitor::open(tmp.path(), Tool::Claude).unwrap();
        let index = case.root.with_file_name("session_index.jsonl");
        fs::write(index, "{\"id\": \"a.jsonl\", \"thread_name\": \"name\"}\n").unwrap();
        case.monitor.show_names(true);
        let mut look = |now| {
            for monitor in [&mut case.monitor, &mut claude] {
                monitor.remember(remembers.then_some(left));
                monitor.poll(now).unwrap();
            }
            let past = away(&[&case.monitor, &claude], (left, back), now);
            let tasks = past.tasks.into_iter();
            let tasks: Vec<_> = tasks
                .map(|did| (did.task.tool, did.task.name, did.used.total))
                .collect();
            (tasks, past.used.total)
        };
        assert_eq!(look(left), (vec![], 0));
        let mut log = Codex::create(&case.root, "a.jsonl", at(15, 20, 0));
        log.start("t1", "gpt-x");
        log.call(5);
        log.time = at(15, 21, 30);
        log.call(100);
        log.end("t1");
        let other = Claude::create(tmp.path(), "b", at(15, 22, 0));
        other.prompt();
        other.answer("msg_1", "end_turn", 7);
        let both = vec![
            (Tool::Claude, None, 7),
            (Tool::Codex, Some("name".to_owned()), 100),
        ];
        assert_eq!(look(at(15, 22, 1)), (both.clone(), 107));
        // The next morning.
        look(at(16, 3, 0));
        let morning = look(back);
        if remembers {
            assert_eq!(morning, (both, 107));
        } else {
            assert_eq!(morning, (vec![], 0));
        }
        let today = view(&[&case.monitor, &claude], back).live;
        assert_eq!((today.today.total, today.tasks.len()), (0, 0));
    }
}

#[test]
fn what_steps_say_is_read_only_when_asked_for() {
    let mut case = Case::new();
    let now = noon();
    let mut log = Codex::create(&case.root, "a.jsonl", now);
    log.start("t1", "gpt-x");
    let plan = r#"{"plan":[{"step":"secret-5967","status":"in_progress"}]}"#;
    let call = json!({"type": "function_call", "name": "update_plan", "call_id": "c",
        "arguments": plan});
    log.row("response_item", call);
    log.row(
        "response_item",
        json!({"type": "function_call_output", "call_id": "c", "output": "ok"}),
    );
    for on in [false, true, false] {
        case.monitor.show_names(on);
        let view = case.look(now);
        let steps = &view.live.tasks[0].steps;
        assert_eq!((steps.len(), steps[0].stage), (1, Stage::Doing));
        assert_eq!(steps[0].text.is_some(), on);
        let text = serde_json::to_string(&view).unwrap();
        assert_eq!(text.contains("secret-5967"), on);
    }
}
