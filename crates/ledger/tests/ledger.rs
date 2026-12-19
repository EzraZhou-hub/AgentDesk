use agentdesk_ledger::{Options, Report, Status, Totals, scan};
use std::path::PathBuf;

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
