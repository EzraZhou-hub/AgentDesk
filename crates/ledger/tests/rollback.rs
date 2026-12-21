//! Codex goes on in a new log when a conversation is rolled back.
use agentdesk_ledger::{Ledger, Log, Query, Report};
use std::path::{Path, PathBuf};

const SESSION: &str = "019b0000-0000-7000-8000-000000000001";
const SECOND: &str = "019b0000-0000-7000-8000-000000000002";
const THIRD: &str = "019b0000-0000-7000-8000-000000000003";

/// A log in the form Codex writes it.
struct Draft {
    id: &'static str,
    name: String,
    text: String,
    /// Where the log ends before its first call and after each one.
    ends: Vec<usize>,
}

impl Draft {
    fn first() -> Self {
        Self::open(SESSION, "null")
    }

    /// Goes on from where `source` stood after its first `calls` calls.
    fn after(source: &Self, calls: usize, id: &'static str) -> Self {
        let base = format!(
            r#"{{"thread_id":"{}","end_ordinal_exclusive":{},"end_byte_offset":{}}}"#,
            source.id,
            calls + 2,
            source.ends[calls]
        );
        Self::open(id, &base)
    }

    fn open(id: &'static str, base: &str) -> Self {
        let text = format!(
            r#"{{"timestamp":"2026-12-10T01:00:00Z","type":"session_meta","payload":{{"id":"{SESSION}","cwd":"D:\\work","history_mode":"paginated","history_base":{base}}}}}
{{"timestamp":"2026-12-10T01:00:00Z","type":"turn_context","payload":{{"cwd":"D:\\work","model":"m"}}}}
"#
        );
        let name = if id == SESSION {
            format!("rollout-2026-12-10T09-00-00-{SESSION}.jsonl")
        } else {
            format!("rollout-2026-12-10T09-30-00-{SESSION}_{id}.jsonl")
        };
        Self {
            id,
            name,
            ends: vec![text.len()],
            text,
        }
    }

    fn named(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// The minute it finished, the running total after it, and its own usage.
    fn call(mut self, minute: u32, total: u64, last: u64) -> Self {
        self.ends.push(0);
        self.row(&format!(
            r#"{{"timestamp":"2026-12-10T01:{minute:02}:00Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{},"last_token_usage":{}}}}}}}"#,
            usage(total),
            usage(last)
        ))
    }

    /// The other row about a call, which Codex writes before the count.
    fn record(self, total: u64, last: u64) -> Self {
        self.row(&format!(
            r#"{{"timestamp":"2026-12-10T01:03:00Z","type":"token_usage_record","payload":{{"model":"m","usage":{},"thread_token_usage":{}}}}}"#,
            usage(last),
            usage(total)
        ))
    }

    fn row(mut self, text: &str) -> Self {
        self.text += text;
        self.text.push('\n');
        *self.ends.last_mut().unwrap() = self.text.len();
        self
    }
}

fn usage(n: u64) -> String {
    format!(
        r#"{{"input_tokens":{n},"cached_input_tokens":0,"output_tokens":0,"reasoning_output_tokens":0,"total_tokens":{n}}}"#
    )
}

fn report(logs: &[&Draft]) -> Report {
    let logs = logs
        .iter()
        .map(|d| Log::sample(PathBuf::from(&d.name), d.text.as_bytes()).unwrap())
        .collect();
    Ledger::from_logs(vec![], logs, false, String::new())
        .query(Query::default())
        .unwrap()
}

/// The rule and the counted tokens of every record, in log order.
fn rows(report: &Report) -> Vec<(&str, Option<u64>)> {
    report
        .events
        .iter()
        .map(|e| (e.rule, e.counted_total))
        .collect()
}

#[test]
fn a_log_that_goes_on_from_the_last_call_is_counted() {
    let first = Draft::first().call(1, 100, 100).call(2, 250, 150);
    let second = Draft::after(&first, 2, SECOND)
        .call(3, 300, 50)
        .call(4, 380, 80);
    let report = report(&[&first, &second]);
    assert_eq!(
        rows(&report),
        [
            ("missing_baseline", None),
            ("cumulative_delta", Some(150)),
            ("cumulative_delta", Some(50)),
            ("cumulative_delta", Some(80)),
        ]
    );
    assert_eq!(report.confirmed.total, 280);
}

#[test]
fn calls_before_and_after_a_rollback_are_all_counted() {
    let first = Draft::first()
        .call(1, 100, 100)
        .call(2, 250, 150)
        .call(3, 600, 350);
    // The third call is undone, but its tokens were used.
    let second = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .call(5, 380, 80);
    assert_eq!(
        rows(&report(&[&first, &second])),
        [
            ("missing_baseline", None),
            ("cumulative_delta", Some(150)),
            ("cumulative_delta", Some(350)),
            ("cumulative_delta", Some(50)),
            ("cumulative_delta", Some(80)),
        ]
    );
}

/// Three calls, of which a rollback usually keeps the first two.
fn original() -> Draft {
    Draft::first()
        .call(1, 100, 100)
        .call(2, 250, 150)
        .call(3, 600, 350)
}

/// Only the log that raises the doubt goes to review.
#[track_caller]
fn assert_doubted(first: &Draft, second: &Draft) {
    let report = report(&[first, second]);
    let (known, doubted) = report.events.split_at(first.ends.len() - 1);
    assert_eq!(doubted.len(), second.ends.len() - 1);
    assert!(doubted.iter().all(|e| e.rule == "overlapping_session"));
    assert!(known.iter().all(|e| e.rule != "overlapping_session"));
    assert_eq!(report.confirmed.total, 500);
}

#[test]
fn a_log_written_while_an_earlier_one_goes_on_stays_in_review() {
    let first = Draft::first()
        .call(1, 100, 100)
        .call(2, 250, 150)
        .call(5, 600, 350);
    let second = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .call(6, 380, 80);
    assert_doubted(&first, &second);
}

#[test]
fn a_first_call_that_does_not_fit_the_position_stays_in_review() {
    let first = original();
    let below = Draft::after(&first, 2, SECOND)
        .call(4, 240, 50)
        .call(5, 320, 80);
    assert_doubted(&first, &below);
    let gap = Draft::after(&first, 2, SECOND)
        .call(4, 320, 50)
        .call(5, 400, 80);
    assert_doubted(&first, &gap);
    // Nothing explains why this one does not start at zero.
    let unexplained = Draft::open(SECOND, "null")
        .call(4, 300, 50)
        .call(5, 380, 80);
    assert_doubted(&first, &unexplained);
}

#[test]
fn history_copied_into_a_later_log_is_not_counted_twice() {
    let copy = Draft::open(SECOND, "null")
        .call(11, 100, 100)
        .call(12, 250, 150)
        .call(13, 600, 350);
    assert_doubted(&original(), &copy);
}

#[test]
fn logs_that_codex_did_not_name_stay_in_review_together() {
    let first = original();
    let second = || {
        Draft::after(&first, 2, SECOND)
            .call(4, 300, 50)
            .call(5, 380, 80)
    };
    let odd = format!("rollout-2026-12-10T09-30-00-{SESSION}_backup.jsonl");
    for name in ["copy.jsonl", odd.as_str()] {
        let report = report(&[&first, &second().named(name)]);
        assert_eq!(report.confirmed.total, 0, "{name}");
        assert!(
            report
                .events
                .iter()
                .all(|e| e.rule == "overlapping_session"),
            "{name}"
        );
    }
}

#[test]
fn a_conversation_rolled_back_to_its_beginning_starts_like_a_new_one() {
    let second = Draft::open(SECOND, "null").call(4, 50, 50).call(5, 130, 80);
    assert_eq!(
        rows(&report(&[&original(), &second]))[3..],
        [("missing_baseline", None), ("cumulative_delta", Some(80)),]
    );
}

#[test]
fn a_position_is_found_across_logs_without_calls_and_in_older_logs() {
    let first = original();
    // Stopped before its first call finished, then rolled back again.
    let stopped = Draft::after(&first, 2, SECOND);
    let third = Draft::after(&stopped, 0, THIRD).call(6, 300, 50);
    let through = report(&[&first, &stopped, &third]);
    assert_eq!(rows(&through)[3..], [("cumulative_delta", Some(50))]);

    let second = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .call(5, 380, 80);
    let third = Draft::after(&first, 1, THIRD)
        .call(6, 160, 60)
        .call(7, 230, 70);
    let report = report(&[&first, &second, &third]);
    assert_eq!(
        rows(&report),
        [
            ("missing_baseline", None),
            ("cumulative_delta", Some(150)),
            ("cumulative_delta", Some(350)),
            ("cumulative_delta", Some(50)),
            ("cumulative_delta", Some(80)),
            ("cumulative_delta", Some(60)),
            ("cumulative_delta", Some(70)),
        ]
    );
    assert_eq!(report.confirmed.total, 760);
}

#[test]
fn a_count_repeated_at_the_start_of_the_next_log_adds_nothing() {
    let first = original();
    let second = Draft::after(&first, 2, SECOND)
        .call(4, 250, 150)
        .call(5, 300, 50);
    assert_eq!(
        rows(&report(&[&first, &second]))[3..],
        [("unchanged", Some(0)), ("cumulative_delta", Some(50))]
    );
}

#[test]
fn without_the_earlier_log_only_the_first_call_stays_in_review() {
    let first = original();
    let missing = Draft::after(&first, 3, SECOND).call(4, 650, 50);
    let third = Draft::after(&missing, 1, THIRD)
        .call(5, 710, 60)
        .call(6, 780, 70);
    assert_eq!(
        rows(&report(&[&first, &third]))[3..],
        [("missing_baseline", None), ("cumulative_delta", Some(70)),]
    );
}

#[test]
fn an_older_copy_of_a_later_log_changes_nothing() {
    let first = original();
    let begun = Draft::after(&first, 2, SECOND).call(4, 300, 50);
    let old = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .named(&format!("backup/{}", begun.name));
    let second = begun.call(5, 380, 80);
    let report = report(&[&old, &first, &second]);
    assert_eq!((report.confirmed.total, report.review), (630, 1));
    assert_eq!(
        report.sources[0].shared_with.as_ref(),
        Some(&report.sources[2].file)
    );
}

#[test]
fn the_first_call_after_a_rollback_names_the_record_it_builds_on() {
    let first = original();
    let second = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .call(5, 380, 80);
    let report = report(&[&first, &second]);
    let [.., one, two] = report.events.as_slice() else {
        unreachable!()
    };
    assert_eq!(one.baseline.unwrap().input_tokens, 250);
    assert_eq!(
        (one.baseline_file.as_deref(), one.baseline_line),
        (Some(Path::new(&first.name)), Some(4))
    );
    // The next one builds on its own log again.
    assert_eq!(
        (two.baseline_file.as_deref(), two.baseline_line),
        (None, Some(3))
    );
}

#[test]
fn a_call_that_straddles_the_position_counts_once() {
    let first = Draft::first()
        .call(1, 100, 100)
        .call(2, 250, 150)
        .record(600, 350);
    let second = Draft::after(&first, 2, SECOND)
        .record(300, 50)
        .call(4, 300, 50);
    let first = first.call(3, 600, 350);
    let report = report(&[&first, &second]);
    assert_eq!(
        rows(&report),
        [
            ("missing_baseline", None),
            ("cumulative_delta", Some(150)),
            ("unverified_usage_record", None),
            ("cumulative_delta", Some(350)),
            ("unverified_usage_record", None),
            ("cumulative_delta", Some(50)),
        ]
    );
    assert_eq!(
        report.events[5].baseline_file.as_deref(),
        Some(Path::new(&first.name))
    );
}

#[test]
fn a_position_whose_total_is_in_doubt_leaves_the_first_call_in_review() {
    let start_unknown = [("missing_baseline", None), ("cumulative_delta", Some(80))];
    // The row that cannot be read may have held a later total.
    let first = Draft::first()
        .call(1, 100, 100)
        .call(2, 250, 150)
        .row("{broken");
    let second = Draft::after(&first, 2, SECOND)
        .call(4, 300, 50)
        .call(5, 380, 80);
    assert_eq!(rows(&report(&[&first, &second]))[3..], start_unknown);
    // Two headers that lead to each other lead nowhere.
    let to =
        |id| format!(r#"{{"thread_id":"{id}","end_ordinal_exclusive":1,"end_byte_offset":9}}"#);
    let second = Draft::open(SECOND, &to(THIRD));
    let third = Draft::open(THIRD, &to(SECOND))
        .call(4, 300, 50)
        .call(5, 380, 80);
    assert_eq!(
        rows(&report(&[&original(), &second, &third]))[3..],
        start_unknown
    );
}
