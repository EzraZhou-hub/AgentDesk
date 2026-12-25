use agentdesk_ledger::{
    Ledger, Query, ReadMode, Report, Status, Tool, claude, query, quota::claude::Answers,
};
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::{
    fs::{self, File, FileTimes, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tempfile::TempDir;

const MODEL: &str = "claude-opus-5-6";

/// New input, cache writes, cache reads, output and thinking.
type Tokens = [u64; 5];

struct Case {
    dir: TempDir,
}

impl Case {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("D--work-demo")).unwrap();
        Self { dir }
    }

    /// Logs are named after their session, those of helpers after both.
    fn path(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().canonicalize().unwrap().join("D--work-demo");
        match name.split_once('/') {
            Some((session, agent)) => folder
                .join(session)
                .join("subagents")
                .join(format!("agent-{agent}.jsonl")),
            None => folder.join(format!("{name}.jsonl")),
        }
    }

    /// The minute says when the file was created.
    fn write(&self, name: &str, minute: u64, rows: &[Value]) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create(&path).unwrap();
        for row in rows {
            writeln!(file, "{row}").unwrap();
        }
        let _time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_790_000_000 + 60 * minute);
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            file.set_times(FileTimes::new().set_created(_time)).unwrap();
        }
    }

    fn append(&self, name: &str, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(self.path(name))
            .unwrap();
        write!(file, "{text}").unwrap();
    }

    fn read(&self, name: &str, prior: Option<claude::Log>) -> (claude::Log, ReadMode) {
        let path = self.path(name);
        let file = File::open(&path).unwrap();
        claude::Log::read(path, file, prior, || Ok(())).unwrap()
    }

    fn ledger(&self) -> Ledger {
        claude::read(&[self.dir.path().into()], false).unwrap()
    }

    fn report(&self) -> Report {
        self.ledger().query(Query::default()).unwrap()
    }
}

/// One row of an answer. A row holds one block, with the usage of all of them.
fn row(session: &str, id: &str, second: u32, [new, write, read, out, thinking]: Tokens) -> Value {
    json!({"type": "assistant", "sessionId": session, "cwd": r"D:\work\demo", "effort": "max",
        "timestamp": format!("2026-12-15T02:00:{second:02}.000Z"),
        "message": {"id": id, "model": MODEL, "role": "assistant", "stop_reason": "tool_use", "usage": {
            "input_tokens": new, "cache_creation_input_tokens": write,
            "cache_read_input_tokens": read, "output_tokens": out,
            "output_tokens_details": {"thinking_tokens": thinking}}}})
}

fn plain(session: &str, id: &str, total: u64) -> Value {
    row(session, id, 1, [total, 0, 0, 0, 0])
}

fn with(mut row: Value, pointer: &str, value: Value) -> Value {
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    row.pointer_mut(parent).unwrap()[key] = value;
    row
}

/// What became of each answer: its log, line, rule and what it counted for.
fn events(report: &Report) -> Vec<(String, usize, &'static str, Option<u64>)> {
    let mut events: Vec<_> = report
        .events
        .iter()
        .map(|e| {
            let name = e.file.file_stem().unwrap().to_string_lossy();
            (name.into_owned(), e.line, e.rule, e.counted_total)
        })
        .collect();
    events.sort();
    events
}

fn event(
    log: &str,
    line: usize,
    rule: &'static str,
    counted: impl Into<Option<u64>>,
) -> (String, usize, &'static str, Option<u64>) {
    (log.into(), line, rule, counted.into())
}

#[test]
fn an_answer_counts_once_however_many_rows_it_has() {
    let case = Case::new();
    let tokens = [10, 20, 70, 5, 2];
    let rows = [
        json!({"type": "user", "message": {"role": "user", "content": "say \"assistant\""}}),
        row("a", "msg_1", 1, tokens),
        json!({"type": "user", "message": {"content": [{"type": "tool_result"}]}}),
        row("a", "msg_1", 2, tokens),
        row("a", "msg_1", 3, tokens),
        row("a", "msg_2", 4, [1, 0, 0, 1, 0]),
    ];
    case.write("a", 0, &rows);
    let report = case.report();
    assert_eq!(
        events(&report),
        [
            event("a", 2, "answer_usage", 105),
            event("a", 6, "answer_usage", 2)
        ]
    );
    let usage = report.confirmed;
    assert_eq!((usage.total, usage.input, usage.output), (107, 101, 6));
    assert_eq!(usage.cached_input, Some(70));
    assert_eq!(usage.reasoning_output, Some(2));
    let first = report.events.iter().find(|e| e.line == 2).unwrap();
    assert_eq!(
        (first.tool, first.status.clone()),
        (Tool::Claude, Status::Included)
    );
    assert_eq!(first.written, Some(20));
    assert_eq!(first.last, first.delta);
    assert_eq!(first.model.as_deref(), Some(MODEL));
    assert_eq!(first.reasoning_effort.as_deref(), Some("max"));
    assert_eq!(first.session.as_deref(), Some("a"));
    assert_eq!(first.project.as_deref(), Some(r"D:\work\demo"));
    assert!(first.timestamp.is_some() && first.day.is_some());
    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.sources[0].tool, Tool::Claude);
}

#[test]
fn a_row_with_more_usage_replaces_an_unfinished_one() {
    let case = Case::new();
    let rows = [
        row("a", "msg_1", 1, [10, 0, 0, 1, 0]),
        row("a", "msg_1", 2, [10, 0, 0, 9, 0]),
        row("a", "msg_1", 3, [10, 0, 0, 4, 0]),
    ];
    case.write("a", 0, &rows);
    assert_eq!(events(&case.report()), [event("a", 2, "answer_usage", 19)]);
}

#[test]
fn an_answer_that_was_cut_off_counts_as_far_as_it_was_recorded() {
    let case = Case::new();
    let bare = |id, tokens| {
        let row = row("a", id, 1, tokens);
        with(row, "/message/usage/output_tokens_details", Value::Null)
    };
    let cut = with(
        bare("msg_1", [2, 30, 60, 8, 0]),
        "/message/stop_reason",
        Value::Null,
    );
    let whole = row("a", "msg_2", 2, [0, 0, 0, 9, 4]);
    case.write("a", 0, &[cut, whole]);
    let report = case.report();
    assert_eq!(
        events(&report),
        [
            event("a", 1, "partial_answer", 100),
            event("a", 2, "answer_usage", 9)
        ]
    );
    assert_eq!((report.included, report.review), (2, 0));
    // The few tokens at its start leave the thinking of all others known.
    assert_eq!(report.confirmed.reasoning_output, Some(4));

    // A whole answer that does not tell leaves it unknown.
    case.write("a", 0, &[bare("msg_1", [2, 30, 60, 8, 0])]);
    let report = case.report();
    assert_eq!(events(&report), [event("a", 1, "answer_usage", 100)]);
    assert_eq!(report.confirmed.reasoning_output, None);
}

#[test]
fn copied_history_counts_in_its_own_session_only() {
    let case = Case::new();
    case.write("a", 5, &[plain("a", "msg_1", 100), plain("a", "msg_2", 10)]);
    // This one was created first, but its rows still name the session they came from.
    case.write("b", 1, &[plain("a", "msg_1", 100), plain("b", "msg_3", 1)]);
    // Rows can be renamed as well. Then the older file is the original.
    case.write("c", 9, &[plain("c", "msg_2", 10), plain("c", "msg_4", 2)]);
    // Some copies do not repeat the usage.
    case.write("d", 0, &[plain("d", "msg_4", 0), plain("d", "msg_5", 3)]);
    let report = case.report();
    assert_eq!(
        events(&report),
        [
            event("a", 1, "answer_usage", 100),
            event("a", 2, "answer_usage", 10),
            event("b", 1, "copied_history", None),
            event("b", 2, "answer_usage", 1),
            event("c", 1, "copied_history", None),
            event("c", 2, "answer_usage", 2),
            event("d", 1, "copied_history", None),
            event("d", 2, "answer_usage", 3),
        ]
    );
    assert_eq!((report.included, report.excluded, report.review), (5, 3, 0));
    let shared: Vec<_> = report
        .sources
        .iter()
        .map(|s| {
            let other = s.shared_with.as_ref();
            let other = other.map(|p| p.file_stem().unwrap().to_string_lossy().into_owned());
            (other, s.shared_through_line)
        })
        .collect();
    let with = |name: &str| (Some(name.to_owned()), Some(1));
    assert_eq!(shared, [(None, None), with("a"), with("a"), with("c")]);

    // Claude Code deletes old logs. What only a copy still knows counts there.
    fs::remove_file(case.path("a")).unwrap();
    let report = case.report();
    assert_eq!(report.confirmed.total, 116);
    let kept = report.events.iter().find(|e| e.counted_total == Some(100));
    assert_eq!(kept.unwrap().session.as_deref(), Some("a"));
}

#[test]
fn a_whole_copy_of_a_log_is_named_as_one() {
    let case = Case::new();
    case.write("a", 5, &[plain("a", "msg_1", 100)]);
    fs::create_dir(case.dir.path().join("backup")).unwrap();
    fs::copy(case.path("a"), case.dir.path().join("backup/a.jsonl")).unwrap();
    let report = case.report();
    assert_eq!((report.confirmed.total, report.duplicates), (100, 1));
    assert_eq!(report.events.len(), 1);
    let copy = report.sources.iter().find(|s| s.duplicate_of.is_some());
    assert_eq!(copy.unwrap().duplicate_of.as_ref(), Some(&case.path("a")));
}

#[test]
fn helpers_count_for_their_session() {
    let case = Case::new();
    case.write("a", 0, &[plain("a", "msg_1", 100)]);
    case.write("a/1", 1, &[plain("a", "msg_2", 10)]);
    // A fork takes the logs of its helpers along.
    case.write("b", 2, &[plain("a", "msg_1", 100)]);
    case.write("b/1", 2, &[plain("a", "msg_2", 10)]);
    let report = case.report();
    assert_eq!(report.confirmed.total, 110);
    assert_eq!(report.sessions.len(), 1);
    assert_eq!(report.sessions[0].name.as_deref(), Some("a"));
    let counted = report.events.iter().find(|e| e.counted_total == Some(10));
    assert_eq!(counted.unwrap().file, case.path("a/1"));
}

#[test]
fn subfolders_and_worktrees_belong_to_the_project() {
    let project = |cwd: &str, folder: &str| {
        let log = Path::new(r"C:\logs\projects").join(folder).join("a.jsonl");
        claude::project(cwd, &log)
    };
    for cwd in [
        r"D:\work\demo",
        r"D:\work\demo\src\deep",
        r"D:\work\demo\.claude\worktrees\x\src",
    ] {
        assert_eq!(project(cwd, "D--work-demo"), r"D:\work\demo", "{cwd}");
    }
    let tree = r"D:\work\demo\.claude\worktrees\x";
    let folder = "D--work-demo--claude-worktrees-x";
    assert_eq!(project(tree, folder), r"D:\work\demo");
    assert_eq!(project(&format!(r"{tree}\src"), folder), r"D:\work\demo");
    assert_eq!(project(r"D:\演示\a_b.c", "D-----a-b-c"), r"D:\演示\a_b.c");
    assert_eq!(
        project(r"D:\演示\a_b.c\src", "d-----a-b-c"),
        r"D:\演示\a_b.c"
    );
    // Somewhere else, or in a log that was moved.
    assert_eq!(project(r"D:\other\src", "D--work-demo"), r"D:\other\src");
    assert_eq!(project("", "D--work-demo"), "");
    // The logs of helpers are two folders further down.
    let helper = Path::new(r"C:\p\D--work-demo\a\subagents\agent-1.jsonl");
    assert_eq!(
        claude::project(r"D:\work\demo\src", helper),
        r"D:\work\demo"
    );
}

#[test]
fn what_cannot_be_counted_is_kept_for_review() {
    let case = Case::new();
    let good = || plain("a", "msg_0", 7);
    let tokens = "/message/usage/input_tokens";
    let rows = [
        good(),
        with(plain("a", "msg_1", 5), "/timestamp", Value::Null),
        plain("a", "msg_2", 0),
        with(plain("a", "msg_3", 5), "/message/usage", Value::Null),
        with(plain("a", "msg_4", 5), tokens, json!("five")),
        row("a", "msg_5", 1, [u64::MAX, 1, 0, 0, 0]),
        with(plain("a", "msg_6", 5), "/message/id", Value::Null),
        with(plain("a", "msg_7", 5), "/message", json!("changed")),
        // Written by the program itself, not by a model.
        with(
            plain("a", "msg_8", 0),
            "/message/model",
            json!("<synthetic>"),
        ),
        // Other rows can quote answers.
        json!({"type": "progress", "message": "x", "data": {"type": "assistant"}}),
    ];
    case.write("a", 0, &rows);
    case.append("a", "{\"type\":\"assistant\",\"mess{\"type\":\"user\"}\n");
    case.append("a", "{\"type\":\"user\",\"mess{\"type\":\"user\"}\n");
    case.append("a", "{\"type\":\"assistant\"");
    let report = case.report();
    assert_eq!(
        events(&report),
        [
            event("a", 1, "answer_usage", 7),
            event("a", 2, "missing_time", None),
            event("a", 3, "missing_info", None),
            event("a", 4, "missing_info", None),
            event("a", 5, "invalid_counts", None),
            event("a", 6, "invalid_counts", None),
            event("a", 7, "missing_info", None),
            event("a", 8, "unknown_format", None),
            event("a", 11, "invalid_json", None),
            event("a", 13, "unfinished_line", None),
        ]
    );
    assert_eq!((report.confirmed.total, report.review), (7, 9));
}

#[test]
fn only_new_rows_are_read() {
    let case = Case::new();
    case.write("a", 0, &[plain("a", "msg_1", 100)]);
    let state = |log: &claude::Log| serde_json::to_value(log).unwrap();
    let copy = |log: &claude::Log| serde_json::from_value(state(log)).unwrap();
    let fresh = || state(&case.read("a", None).0);

    let (first, mode) = case.read("a", None);
    assert_eq!(mode, ReadMode::Full);
    let (same, mode) = case.read("a", Some(copy(&first)));
    assert_eq!((mode, state(&same)), (ReadMode::Unchanged, state(&first)));

    // An answer can go on in rows that come later, and a row can be half written.
    case.append("a", &format!("{}\n", plain("a", "msg_1", 100)));
    case.append("a", &format!("{}\n", plain("a", "msg_2", 10)));
    let last = plain("a", "msg_3", 1).to_string();
    case.append("a", &last[..40]);
    let (grown, mode) = case.read("a", Some(copy(&first)));
    assert_eq!((mode, state(&grown)), (ReadMode::Appended, fresh()));
    case.append("a", &format!("{}\n", &last[40..]));
    let (whole, mode) = case.read("a", Some(copy(&grown)));
    assert_eq!((mode, state(&whole)), (ReadMode::Appended, fresh()));
    assert_eq!(case.report().confirmed.total, 111);
    assert_eq!(whole.bytes(), whole.offset());

    // Rows that changed are read again, whether the log grew or not.
    let text = fs::read_to_string(case.path("a")).unwrap();
    fs::write(
        case.path("a"),
        text.replace(":100,", ":200,") + &last + "\n",
    )
    .unwrap();
    let (changed, mode) = case.read("a", Some(copy(&whole)));
    assert_eq!((mode, state(&changed)), (ReadMode::Full, fresh()));
    let text = fs::read_to_string(case.path("a")).unwrap();
    fs::write(case.path("a"), text.replace(":200,", ":300,")).unwrap();
    let later = SystemTime::now() + Duration::from_secs(5);
    let file = OpenOptions::new().write(true).open(case.path("a")).unwrap();
    file.set_times(FileTimes::new().set_modified(later))
        .unwrap();
    let (changed, mode) = case.read("a", Some(copy(&changed)));
    assert_eq!((mode, state(&changed)), (ReadMode::Full, fresh()));
    assert_eq!(case.report().confirmed.total, 311);
}

#[test]
fn no_text_is_kept() {
    let case = Case::new();
    let secret = "secret-5967";
    let content = json!([{"type": "text", "text": secret},
        {"type": "tool_use", "name": secret, "input": {"command": secret}}]);
    let rows = [
        json!({"type": "custom-title", "customTitle": secret, "sessionId": "a"}),
        with(plain("a", "msg_1", 5), "/message/content", content),
        with(plain("a", "msg_2", 5), "/message/usage", json!(secret)),
    ];
    case.write("a", 0, &rows);
    case.append("a", &format!("{{\"type\":\"assistant\",\"x\":\"{secret}"));
    let snapshot = serde_json::to_string(&case.read("a", None).0).unwrap();
    assert!(snapshot.contains("msg_1") && !snapshot.contains(secret));
    let report = serde_json::to_string(&case.report()).unwrap();
    assert!(!report.contains(secret));
}

#[test]
fn two_tools_add_up_and_stay_apart() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let codex = Ledger::read(&[fixtures.join("minimal")], true).unwrap();
    let case = Case::new();
    case.write("a", 0, &[plain("a", "msg_1", 100)]);
    let claude = case.ledger();

    let alone = codex.query(Query::default()).unwrap();
    let both = query([&codex, &claude], Query::default()).unwrap();
    assert_eq!(both.confirmed.total, alone.confirmed.total + 100);
    let tools: Vec<_> = both
        .tools
        .iter()
        .map(|g| (g.name.as_deref().unwrap(), g.usage.total))
        .collect();
    assert_eq!(tools, [("codex", alone.confirmed.total), ("claude", 100)]);
    // They worked on the same day.
    let [day] = &both.daily[..] else {
        panic!("{:?}", both.daily)
    };
    assert_eq!(day.usage, both.confirmed);
    assert_eq!(day.split[&Tool::Codex], alone.confirmed);
    assert_eq!(day.split[&Tool::Claude].total, 100);
    // The page looks them up by their codes.
    let codes = serde_json::to_value(day).unwrap();
    assert_eq!(codes["split"]["claude"]["total"], 100);
    let models: Vec<_> = both
        .models
        .iter()
        .map(|g| Vec::from_iter(&g.tools))
        .collect();
    assert_eq!(models, [[&Tool::Codex], [&Tool::Claude]]);
    assert!(both.projects.iter().all(|g| g.tools.is_empty()));
    assert_eq!(both.sources.len(), alone.sources.len() + 1);
    assert_eq!(both.duplicates, alone.duplicates);
    let of = |report: &Report, tool| {
        let events = report.events.iter().filter(|e| e.tool == tool);
        serde_json::to_value(events.collect::<Vec<_>>()).unwrap()
    };
    assert_eq!(of(&both, Tool::Codex), of(&alone, Tool::Codex));
}

#[test]
fn the_sample_adds_up_by_hand() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/claude");
    let ledger = claude::read(&[root], true).unwrap();
    let report = ledger.query(Query::default()).unwrap();
    assert_eq!(report.confirmed.total, 260 + 290 + 110 + 325);
    assert_eq!((report.included, report.excluded, report.review), (4, 2, 0));
    let sessions: Vec<_> = report.sessions.iter().map(|g| g.usage.total).collect();
    assert_eq!(sessions, [660, 325]);
}

#[test]
fn the_ledger_knows_when_claude_answered() {
    let case = Case::new();
    let at = |id, tokens, time: &str| with(plain("a", id, tokens), "/timestamp", json!(time));
    let times = ["2026-12-14T02:00:01Z", "2026-12-15T09:31:05Z"];
    let rows = [
        at("msg_1", 5, times[0]),
        at("msg_2", 5, times[1]),
        // Neither says when something was used.
        at("msg_3", 5, "soon"),
        at("msg_4", 0, "2026-12-15T12:00:00Z"),
    ];
    case.write("a", 0, &rows);
    let mut known = Answers::default();
    for time in times {
        let time = DateTime::parse_from_rfc3339(time).unwrap();
        known.add(time.with_timezone(&Local));
    }
    assert_eq!(case.ledger().answers(), known);
}
