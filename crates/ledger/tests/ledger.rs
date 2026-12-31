use agentdesk_ledger::{
    Filter, Ledger, Log, Options, Query, Report, Status, Totals, discover, scan,
};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

fn sample(name: &str) -> Report {
    scan(
        &[fixture(name)],
        Options {
            synthetic: true,
            day: None,
        },
    )
    .unwrap()
}

#[test]
fn minimal_matches_hand_ledger_and_preserves_evidence() {
    let report = sample("minimal");
    assert_eq!(
        report.confirmed,
        Totals {
            total: 1900,
            input: 1600,
            output: 300,
            cached_input: Some(900),
            reasoning_output: Some(80)
        }
    );
    assert_eq!(
        (report.review, report.duplicates, report.sources.len()),
        (1, 1, 3)
    );
    assert_eq!(report.events.len(), 3);
    let [a1, a2, b] = report.events.as_slice() else {
        unreachable!()
    };
    assert_eq!((a1.line, a2.line, b.line), (3, 4, 2));
    assert_eq!(a1.delta.unwrap().input_tokens, 1000);
    assert_eq!(a2.baseline, a1.cumulative);
    assert_eq!(a2.delta.unwrap().output_tokens, 100);
    assert_eq!(b.cumulative.unwrap().cached_input_tokens, None);
    assert_eq!(b.rule, "missing_baseline");
    assert_eq!(b.status, Status::Review);
    assert_eq!(report.sources[2].duplicate_of.as_ref(), Some(&a1.file));
    assert_eq!(report.sessions[0].name.as_deref(), Some("A"));
    assert_eq!(report.projects[0].usage, report.confirmed);
    assert_eq!(report.models[0].usage, report.confirmed);
}

#[test]
fn effort_tracks_turns_without_splitting_models_or_changing_usage() {
    let lines = r#"{"type":"session_meta","payload":{"id":"s"}}
{"type":"turn_context","payload":{"turn_id":"a","model":"m","effort":"high","collaboration_mode":{"settings":{"reasoning_effort":"low"}}}}
{"type":"token_usage_record","payload":{"turn_id":"a","model":"m"}}
{"type":"token_usage_record","payload":{"turn_id":"b","model":"m"}}
{"type":"token_usage_record","payload":{"turn_id":"a","model":"other"}}
{"type":"token_usage_record","payload":{"model":"other","reasoning_effort":"low"}}
{"timestamp":"2026-12-15T02:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":0,"output_tokens":0}}}}
{"timestamp":"2026-12-15T02:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10,"output_tokens":1}}}}
{"type":"turn_context","payload":{"model":"m","collaboration_mode":{"settings":{"reasoning_effort":"xhigh"}}}}
{"timestamp":"2026-12-15T02:02:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":20,"output_tokens":2}}}}
{"type":"turn_context","payload":{"model":"m","effort":" "}}
{"timestamp":"2026-12-15T02:03:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":30,"output_tokens":3}}}}
"#;
    let log = Log::sample("turns.jsonl".into(), lines.as_bytes()).unwrap();
    let report = Ledger::from_logs(vec![], vec![log], true, String::new())
        .query(Query::default())
        .unwrap();
    let efforts: Vec<_> = report
        .events
        .iter()
        .map(|e| e.reasoning_effort.as_deref())
        .collect();
    assert_eq!(
        efforts,
        [
            Some("high"),
            None,
            None,
            Some("low"),
            Some("high"),
            Some("high"),
            Some("xhigh"),
            None
        ]
    );
    assert_eq!(report.confirmed.total, 33);
    assert_eq!(report.models.len(), 1);
    assert_eq!(
        report.models[0].reasoning_efforts,
        [Some("high".into()), Some("xhigh".into()), None].into()
    );
}

#[test]
fn mixed_protocols_do_not_double_count_or_break_the_cumulative_baseline() {
    let report = scan(&[fixture("mixed")], Options::default()).unwrap();
    assert_eq!((report.confirmed.total, report.review), (20, 2));
    assert_eq!(report.events.len(), 3);
    assert_eq!(report.events[1].rule, "unverified_usage_record");
    assert_eq!(report.events[1].status, Status::Review);
    assert_eq!(report.events[2].baseline, report.events[0].cumulative);
    assert_eq!(report.events[2].model.as_deref(), Some("sample-1"));
    let json = serde_json::to_string(&report).unwrap();
    assert!(!json.contains("fake-secret-5967") && !json.contains("fake-conversation-5967"));
}

#[test]
fn multiple_distinct_versions_of_the_same_session_require_review() {
    let report = scan(
        &[fixture("fork"), fixture("fork-unknown")],
        Options {
            synthetic: true,
            day: None,
        },
    )
    .unwrap();
    assert_eq!(
        (report.confirmed.total, report.duplicates, report.review),
        (100000, 1, 4)
    );
    assert!(
        report
            .events
            .iter()
            .skip(1)
            .all(|e| e.rule == "overlapping_session")
    );
}

#[test]
fn regular_mode_never_trusts_fixture_assertions() {
    let report = scan(&[fixture("minimal")], Options::default()).unwrap();
    assert_eq!((report.confirmed.total, report.review), (700, 2));
    assert_eq!(report.events[0].rule, "missing_baseline");
}

#[test]
fn fork_requires_matching_parent_snapshot() {
    let confirmed = sample("fork");
    assert_eq!((confirmed.confirmed.total, confirmed.review), (180000, 0));
    assert_eq!(
        confirmed
            .sessions
            .iter()
            .map(|g| g.usage.total)
            .collect::<Vec<_>>(),
        [100000, 50000, 30000]
    );
    let unknown = sample("fork-unknown");
    assert_eq!((unknown.confirmed.total, unknown.review), (100000, 2));
    assert_eq!(unknown.events[1].rule, "unknown_inheritance");
}

#[test]
fn date_filter_keeps_previous_baseline_and_separates_undated_rows() {
    let all = sample("edge");
    let day = all
        .events
        .iter()
        .find(|e| e.session.as_deref() == Some("cross") && e.line == 5)
        .unwrap()
        .day;
    let report = scan(
        &[fixture("edge")],
        Options {
            synthetic: true,
            day,
        },
    )
    .unwrap();
    let second = report
        .models
        .iter()
        .find(|g| g.name.as_deref() == Some("sample-2"))
        .unwrap();
    assert_eq!(second.usage.total, 35);
    assert_eq!(report.undated, all.undated);
    assert_eq!(report.confirmed.total, all.confirmed.total - 110);
    assert!(
        all.projects
            .iter()
            .any(|g| g.name.as_deref() == Some("D:\\other\\alpha") && g.usage.total == 35)
    );
}

#[test]
fn edge_cases_preserve_unknowns_and_reject_conflicts() {
    let report = sample("edge");
    assert_eq!(
        (report.confirmed.total, report.review, report.excluded),
        (220, 10, 1)
    );
    assert_eq!(report.confirmed.cached_input, None);
    for rule in [
        "last_conflict",
        "invalid_json",
        "unfinished_line",
        "rollback",
        "untrusted_sequence",
        "total_mismatch",
        "missing_time",
        "ambiguous_interval",
        "unknown_format",
        "missing_baseline",
    ] {
        assert!(
            report
                .events
                .iter()
                .any(|e| e.rule == rule && e.status == Status::Review),
            "{rule}"
        );
    }
    let filled = report
        .events
        .iter()
        .find(|e| e.rule == "total_mismatch")
        .unwrap();
    assert_eq!(filled.derived_total, Some(0));
    assert_eq!(filled.cumulative.unwrap().total_tokens, Some(200000));
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("sample-private-text")
    );
}

fn compressed(session: &str) -> Report {
    Ledger::read(&[fixture("compressed")], true)
        .unwrap()
        .query(Query {
            session: Filter::Exact(session.into()),
            ..Query::default()
        })
        .unwrap()
}

#[test]
fn compressed_log_is_counted_with_the_same_evidence() {
    let report = compressed("packed-only");
    assert_eq!(
        (report.confirmed.total, report.included, report.review),
        (160, 2, 0)
    );
    let [first, second] = report.events.as_slice() else {
        unreachable!()
    };
    assert!(first.file.ends_with("only.jsonl.zst"));
    assert_eq!((first.line, first.counted_total), (3, Some(60)));
    assert_eq!(
        (second.baseline_line, second.line, second.counted_total),
        (Some(3), 4, Some(100))
    );
}

#[test]
fn plain_log_wins_while_its_archive_still_exists() {
    let report = compressed("packed-both");
    assert_eq!((report.confirmed.total, report.included), (150, 3));
    assert!(report.events.iter().all(|e| e.file.ends_with("both.jsonl")));
    let files: Vec<_> = report
        .sources
        .iter()
        .map(|s| s.file.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(files, ["both.jsonl", "damaged.jsonl.zst", "only.jsonl.zst"]);
}

#[test]
fn damaged_archive_keeps_its_readable_part_and_asks_for_review() {
    let report = compressed("packed-damaged");
    assert_eq!(
        (report.confirmed.total, report.included, report.review),
        (70, 2, 1)
    );
    let lost = report.events.last().unwrap();
    assert_eq!((lost.rule, lost.line), ("damaged_archive", 5));
    assert_eq!((&lost.status, lost.day), (&Status::Review, None));
}

#[test]
fn a_folder_that_is_cleaned_up_meanwhile_does_not_fail_the_scan() {
    // The root has two folders. The third entry is in the one that is opened
    // first, and by then the other one is listed but not opened.
    let look = |clean_up: fn(&Path)| {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        for name in ["a", "b"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("log.jsonl"), "").unwrap();
        }
        let seen = Cell::new(0);
        discover(std::slice::from_ref(&root), || {
            seen.set(seen.get() + 1);
            if seen.get() == 3 {
                clean_up(&root);
            }
            Ok(())
        })
    };
    let logs = look(|root| fs::remove_dir_all(root.join("a")).unwrap()).unwrap();
    assert_eq!(logs.len(), 1);
    assert!(logs[0].ends_with("b/log.jsonl"));
    // Without its root nothing is known about the logs.
    assert!(look(|root| fs::remove_dir_all(root).unwrap()).is_err());
}
