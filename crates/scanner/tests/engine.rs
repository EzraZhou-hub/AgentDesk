use agentdesk_ledger::{Filter, Ledger, Query, Status, Totals};
use chrono::{DateTime, Days, Local, NaiveDate};
use std::fs;
use std::{
    path::PathBuf,
    process::{Command, Output},
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn ledger(name: &str) -> Ledger {
    Ledger::read(&[fixture(name)], true).unwrap()
}

// The end date follows the fixture instant even on machines outside UTC+08.
fn end() -> NaiveDate {
    DateTime::parse_from_rfc3339("2026-12-15T10:00:00+08:00")
        .unwrap()
        .with_timezone(&Local)
        .date_naive()
}

fn week() -> Query {
    Query {
        start: Some(end() - Days::new(6)),
        end: Some(end()),
        ..Query::default()
    }
}

#[test]
fn weekly_manual_ledger_reconciles_across_every_dimension() {
    let report = ledger("week").query(week()).unwrap();
    assert_eq!(
        report.confirmed,
        Totals {
            total: 562,
            input: 460,
            output: 102,
            cached_input: Some(268),
            reasoning_output: Some(24)
        }
    );
    assert_eq!((report.included, report.review, report.excluded), (5, 0, 0));
    assert_eq!(
        report
            .daily
            .iter()
            .map(|d| d.usage.total)
            .collect::<Vec<_>>(),
        [200, 42, 320]
    );
    assert_eq!(report.projects.len(), 2);
    assert_eq!(report.projects[0].name.as_deref(), Some(r"D:\work\demo"));
    assert_eq!(report.projects[0].usage.total, 422);
    assert_eq!(report.models[0].name.as_deref(), Some("model-y"));
    assert_eq!(report.models[0].usage.total, 222);
    assert_eq!(report.models[2].name, None);
    assert_eq!(report.sessions[0].name.as_deref(), Some("week-a"));
    assert_eq!(report.sessions[0].usage.total, 322);
    for dimension in [&report.projects, &report.sessions, &report.models] {
        assert_eq!(
            dimension.iter().map(|g| g.usage.total).sum::<u128>(),
            report.confirmed.total
        );
        assert!(
            dimension
                .windows(2)
                .all(|w| w[0].usage.total >= w[1].usage.total)
        );
    }
    let first = &report.events[0];
    assert_eq!(
        (first.baseline_line, first.line, first.counted_total),
        (Some(3), 4, Some(100))
    );
    assert_eq!(first.baseline.unwrap().total_tokens, Some(60));
}

#[test]
fn drill_down_and_reset_on_one_snapshot() {
    let data = ledger("week");
    let report = data
        .query(Query {
            start: Some(end()),
            end: Some(end()),
            project: Filter::Exact(r"D:\work\demo".to_owned()),
            model: Filter::Exact("model-y".into()),
            session: Filter::Exact("week-a".into()),
        })
        .unwrap();
    assert_eq!(report.events.len(), 1);
    assert_eq!(report.confirmed.total, 180);
    assert_eq!(report.events[0].line, 7);
    assert_eq!(report.events[0].baseline_line, Some(6));
    assert_eq!(report.daily[0].usage, report.confirmed);
    assert_eq!(report.sessions[0].usage, report.confirmed);
    let unknown = data
        .query(Query {
            model: Filter::Unknown,
            ..week()
        })
        .unwrap();
    assert_eq!(unknown.confirmed.total, 140);
    assert_eq!(unknown.models[0].name, None);
    assert_eq!(unknown.projects[0].name.as_deref(), Some(r"D:\other\demo"));
    let all = data.query(Query::default()).unwrap();
    assert_eq!(all.confirmed.total, 622);
    assert_eq!(all.scanned_at, report.scanned_at);
    assert!(
        data.query(Query {
            start: Some(end()),
            end: Some(end() - Days::new(1)),
            ..week()
        })
        .is_err()
    );
}

#[test]
fn three_versions_of_an_appended_file_count_once() {
    let report = ledger("append").query(Query::default()).unwrap();
    assert_eq!(
        (report.confirmed.total, report.review, report.included),
        (202, 0, 3)
    );
    assert_eq!(report.sources.len(), 3);
    assert_eq!(report.duplicates, 0);
    assert_eq!(report.sources[1].shared_through_line, Some(4));
    assert_eq!(report.sources[2].shared_through_line, Some(3));
    assert_eq!(
        report.sources[1].shared_with.as_ref(),
        Some(&report.sources[0].file)
    );
    assert!(
        report
            .events
            .iter()
            .all(|e| e.file.ends_with("current.jsonl"))
    );
}

#[test]
fn incomplete_copy_cannot_override_a_complete_observation() {
    let report = Ledger::read(&[fixture("partial"), fixture("append")], true)
        .unwrap()
        .query(Query::default())
        .unwrap();
    assert_eq!(
        (report.confirmed.total, report.review, report.included),
        (202, 1, 3)
    );
    let pending = report
        .events
        .iter()
        .find(|e| e.status == Status::Review)
        .unwrap();
    assert_eq!((pending.rule, pending.line), ("unfinished_line", 4));
    assert!(pending.file.ends_with("incomplete.jsonl"));
}

#[test]
fn rollback_after_a_gap_cannot_count_a_second_recovery_to_the_same_total() {
    let data = Ledger::read(&[fixture("checks")], false).unwrap();
    let report = data
        .query(Query {
            session: Filter::Exact("rollback-gap".into()),
            ..Query::default()
        })
        .unwrap();
    assert_eq!(report.confirmed.total, 50);
    assert_eq!(
        report.events.iter().map(|e| e.rule).collect::<Vec<_>>(),
        [
            "missing_baseline",
            "cumulative_delta",
            "invalid_json",
            "rollback",
            "untrusted_sequence"
        ]
    );
}

#[test]
fn distinguish_repeated_last_usage_from_an_inconsistent_new_value() {
    let data = Ledger::read(&[fixture("checks")], false).unwrap();
    let report = data
        .query(Query {
            session: Filter::Exact("last-value".into()),
            ..Query::default()
        })
        .unwrap();
    assert_eq!(report.confirmed.total, 30);
    assert_eq!(report.events[2].status, Status::Excluded);
    assert_eq!(report.events[2].counted_total, Some(0));
    assert_eq!(report.events[3].rule, "last_conflict");
    assert_eq!(report.events[3].counted_total, None);
}

#[test]
fn divergent_tails_do_not_erase_the_confirmed_prefix() {
    let report = ledger("diverged").query(Query::default()).unwrap();
    assert_eq!(
        (report.confirmed.total, report.review, report.included),
        (160, 2, 2)
    );
    for e in report.events.iter().filter(|e| e.status == Status::Review) {
        assert_eq!(
            (e.rule, e.line, e.counted_total),
            ("overlapping_session", 6, None)
        );
    }
    assert_eq!(
        report
            .sources
            .iter()
            .filter_map(|s| s.shared_through_line)
            .collect::<Vec<_>>(),
        [4]
    );
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
        .arg("--synthetic")
        .args(args)
        .arg(fixture("week"))
        .output()
        .unwrap()
}

#[test]
fn cli_periods_filters_and_text_output_match_the_same_ledger() {
    let day = end().to_string();
    for (args, total) in [
        (vec!["--day", day.as_str()], 320),
        (vec!["--day", &day, "--days", "7"], 562),
        (vec!["--days", "30", "--day", &day], 622),
        (vec!["--unknown-model"], 140),
        (
            vec![
                "--project",
                r"D:\work\demo",
                "--session",
                "week-a",
                "--model",
                "model-x",
            ],
            160,
        ),
        (vec!["--unknown-project"], 0),
    ] {
        let output = cli(&args);
        assert!(output.status.success());
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["confirmed"]["total"], total);
    }
    let text = cli(&["--text", "--day", &day, "--days", "7"]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    for label in [
        "确认用量  562",
        "项目排名",
        "模型排名",
        "会话排名",
        "基线第 3 行",
        "（未知）",
    ] {
        assert!(text.contains(label), "{label}");
    }
}

#[test]
fn cli_names_the_log_that_holds_the_baseline() {
    let output = Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
        .arg("--text")
        .arg(fixture("rolled-back"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("确认用量  2150"));
    let evidence: Vec<_> = text.lines().filter(|l| l.contains("基线")).collect();
    let [_, _, _, elsewhere, own] = evidence.as_slice() else {
        panic!("{evidence:?}");
    };
    assert!(
        elsewhere.contains("00000000000a.jsonl 第 4 行"),
        "{elsewhere}"
    );
    assert!(own.contains("基线第 3 行"), "{own}");
}

#[test]
fn cli_reads_claude_logs_by_their_own_rules() {
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
            .args(args)
            .arg(fixture("claude"))
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let report: serde_json::Value = serde_json::from_str(&run(&["--claude"])).unwrap();
    assert_eq!(report["confirmed"]["total"], 985);
    assert_eq!(report["tools"][0]["name"], "claude");
    let text = run(&["--claude", "--text"]);
    for label in [
        "确认用量  985  输入 855  输出 130  缓存输入 445  推理输出 24",
        "纳入 4 条  待核对 0 条  排除 2 条",
        "纳入  260  每次回答的用量",
        "第 3 行  输入 210  输出 50  缓存写入 200",
        "排除  —  另一份日志已计入",
        "复制的历史  ",
    ] {
        assert!(text.contains(label), "{label}\n{text}");
    }
    assert!(!text.contains("共享前缀") && !text.contains("输入差"));
}

#[test]
fn cli_rejects_conflicting_and_invalid_flags() {
    for args in [
        &["--days", "0"][..],
        &["--unknown-model", "--model", "model-x"],
        &["--day", "2026-02-30"],
        &["--day", "today", "--day", "today"],
    ] {
        let output = cli(args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}
#[test]
fn cli_restarts_and_source_order_do_not_change_the_report_or_logs() {
    fn run(dirs: &[&str]) -> serde_json::Value {
        let output = Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
            .arg("--synthetic")
            .args(dirs.iter().map(|s| fixture(s)))
            .output()
            .unwrap();
        assert!(output.status.success());
        let mut report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        report.as_object_mut().unwrap().remove("scanned_at");
        report
    }
    fn snapshot() -> std::collections::BTreeMap<PathBuf, blake3::Hash> {
        ["minimal", "edge"]
            .into_iter()
            .flat_map(|name| fs::read_dir(fixture(name)).unwrap())
            .map(|entry| {
                let path = entry.unwrap().path();
                let hash = blake3::hash(&fs::read(&path).unwrap());
                (path, hash)
            })
            .collect()
    }
    let before = snapshot();
    let a = run(&["minimal", "edge"]);
    let b = run(&["edge", "minimal", "minimal"]);
    assert_eq!(a, b);
    assert_eq!(a["confirmed"]["total"], 2120);
    assert_eq!(snapshot(), before);
}

#[test]
fn cli_points_out_damaged_archives_and_still_reports() {
    let run = |format: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_agentdesk-ledger"))
            .arg("--synthetic")
            .args(format)
            .arg(fixture("compressed"))
            .output()
            .unwrap();
        assert!(output.status.success());
        let warning = String::from_utf8(output.stderr).unwrap();
        assert!(warning.contains("1 份压缩日志损坏或不完整"), "{warning}");
        String::from_utf8(output.stdout).unwrap()
    };
    let text = run(&["--text"]);
    assert!(text.contains("确认用量  380"));
    assert!(text.contains("压缩包损坏或不完整"));
    let report: serde_json::Value = serde_json::from_str(&run(&[])).unwrap();
    assert_eq!(report["damaged"], 1);
}
