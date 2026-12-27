use agentdesk_ledger::{
    live::{Action, Client, Failure, Live, Session, Stage, State, current, past, stamp, summarize},
    quota::Age,
};
use chrono::{DateTime, Local, TimeDelta, TimeZone};
use serde_json::{Value, json};

const DESK: &str = r"D:\work\desk";

// Local clock times keep the dates right in every time zone.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .unwrap()
}

fn after(time: DateTime<Local>, seconds: i64) -> DateTime<Local> {
    time + TimeDelta::seconds(seconds)
}

fn row(time: DateTime<Local>, kind: &str, payload: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"timestamp": time.to_rfc3339(), "type": kind, "payload": payload}))
        .unwrap()
}

fn event(time: DateTime<Local>, payload: Value) -> Vec<u8> {
    row(time, "event_msg", payload)
}

fn usage(input: u64) -> Value {
    json!({"input_tokens": input, "cached_input_tokens": input / 2, "output_tokens": 0,
        "reasoning_output_tokens": 0, "total_tokens": input})
}

fn header(meta: Value) -> Session {
    let mut s = Session::default();
    s.apply(&row(at(1, 9, 0), "session_meta", meta));
    s
}

fn open(id: &str) -> Session {
    header(json!({"id": id, "cwd": DESK}))
}

fn helper(id: &str, parent: &str) -> Session {
    header(json!({"id": id, "cwd": DESK, "parent_thread_id": parent}))
}

fn start(s: &mut Session, time: DateTime<Local>, turn: &str, model: &str, effort: &str) {
    assert!(!s.apply(&event(
        time,
        json!({"type": "task_started", "turn_id": turn, "model_context_window": 1000})
    )));
    assert!(!s.apply(&row(
        time,
        "turn_context",
        json!({"turn_id": turn, "model": model, "effort": effort, "cwd": DESK})
    )));
}

fn call(s: &mut Session, time: DateTime<Local>, total: u64, last: u64) {
    assert!(!s.apply(&event(
        time,
        json!({"type": "token_count", "info": {"total_token_usage": usage(total),
            "last_token_usage": usage(last), "model_context_window": 1000}})
    )));
}

fn end(s: &mut Session, time: DateTime<Local>, kind: &str, turn: &str) -> bool {
    s.apply(&event(time, json!({"type": kind, "turn_id": turn})))
}

fn tool(s: &mut Session, time: DateTime<Local>, call: &str, name: &str, text: &str) {
    let (kind, key) = match name {
        "exec" | "apply_patch" => ("custom_tool_call", "input"),
        _ => ("function_call", "arguments"),
    };
    s.apply(&row(
        time,
        "response_item",
        json!({"type": kind, "name": name, "call_id": call, key: text}),
    ));
}

fn output(s: &mut Session, time: DateTime<Local>, call: &str, text: &str) {
    s.apply(&row(
        time,
        "response_item",
        json!({"type": "function_call_output", "call_id": call, "output": text}),
    ));
}

/// What the only session is doing, and since when.
fn doing(s: &Session, now: DateTime<Local>) -> Option<(State, DateTime<Local>)> {
    let live = summarize([s], now);
    live.tasks.first().map(|t| (t.state, t.since))
}

fn chart_total(live: &Live) -> u128 {
    live.chart.iter().flat_map(|s| &s.minutes).sum()
}

#[test]
fn a_turn_is_running_until_its_end_record() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    let live = summarize([&s], after(t, 5));
    let task = &live.tasks[0];
    assert_eq!(task.id.as_deref(), Some("a"));
    assert_eq!(task.project.as_deref(), Some(DESK));
    assert_eq!((task.state, task.since), (State::Running, t));
    let model = &task.models[0];
    assert_eq!(model.model.as_deref(), Some("gpt-x"));
    assert_eq!(model.reasoning_effort.as_deref(), Some("high"));
    assert_eq!((model.sessions, model.last), (1, None));
    assert_eq!(model.turn.as_ref().unwrap().total, 0);

    call(&mut s, after(t, 10), 400, 400);
    let live = summarize([&s], after(t, 12));
    assert_eq!(live.tasks[0].seen, after(t, 10));
    let model = &live.tasks[0].models[0];
    assert_eq!(model.turn.as_ref().unwrap().total, 400);
    assert_eq!(model.last.unwrap().input_tokens, 400);
    assert_eq!(model.context, Some(0.4));
    assert_eq!(live.recent.total, 400);
    let json = serde_json::to_value(&live).unwrap();
    assert_eq!(json["tasks"][0]["state"], "running");
    assert_eq!(json["calls"][0]["usage"]["cached_input_tokens"], 200);

    for (kind, turn, state) in [
        ("task_complete", "t1", State::Finished),
        ("turn_aborted", "t2", State::Interrupted),
    ] {
        assert!(end(&mut s, after(t, 100), kind, turn));
        assert!(!end(&mut s, after(t, 101), kind, turn), "ends only once");
        assert_eq!(doing(&s, after(t, 130)), Some((state, after(t, 100))));
        start(&mut s, after(t, 60), "t2", "gpt-x", "high");
    }
}

#[test]
fn a_new_turn_replaces_one_that_never_ended() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "lost", "gpt-x", "high");
    call(&mut s, after(t, 5), 100, 100);
    start(&mut s, after(t, 60), "next", "gpt-y", "low");
    call(&mut s, after(t, 65), 130, 30);
    assert!(
        !end(&mut s, after(t, 66), "task_complete", "lost"),
        "too late"
    );
    let live = summarize([&s], after(t, 70));
    let task = &live.tasks[0];
    assert_eq!(task.state, State::Running);
    assert_eq!((task.since, task.models.len()), (after(t, 60), 1));
    assert_eq!(task.models[0].model.as_deref(), Some("gpt-y"));
    assert_eq!(task.models[0].turn.as_ref().unwrap().total, 30);
    assert_eq!(live.today.total, 130);
}

#[test]
fn each_call_counts_once_and_inherited_history_does_not() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    call(&mut s, after(t, 5), 61_000_000, 120);
    // Codex writes the same counts again when only the rate limits changed.
    call(&mut s, after(t, 6), 61_000_000, 120);
    call(&mut s, after(t, 9), 61_000_080, 80);
    let live = summarize([&s], after(t, 10));
    assert_eq!((live.today.total, live.calls.len()), (200, 2));
    assert_eq!(live.calls[0].usage.input_tokens, 80, "newest first");
    let model = &live.tasks[0].models[0];
    assert_eq!(model.turn.as_ref().unwrap().total, 200);
    assert_eq!(chart_total(&live), 200);
}

#[test]
fn two_sessions_of_one_project_stay_apart() {
    let t = at(15, 10, 0);
    let opened = |id: &str, time: DateTime<Local>| {
        // The header can be written long after the session was opened.
        header(json!({"id": id, "cwd": DESK, "timestamp": time.to_rfc3339()}))
    };
    let (mut a, mut b) = (opened("a", at(14, 9, 0)), opened("b", t));
    start(&mut a, t, "t1", "gpt-x", "high");
    call(&mut a, after(t, 25), 300, 300);
    start(&mut b, after(t, 20), "t2", "gpt-x", "high");
    call(&mut b, after(t, 30), 50, 50);
    let look = |a: &Session, b: &Session, now| -> Vec<_> {
        let live = summarize([a, b], now);
        let row = |t: &agentdesk_ledger::live::Task| {
            let turn = t.models[0].turn.as_ref().unwrap().total;
            (t.id.clone().unwrap(), t.opened, t.state, t.since, turn)
        };
        live.tasks.iter().map(row).collect()
    };
    let first = ("a".into(), Some(at(14, 9, 0)));
    let second = ("b".into(), Some(t));
    assert_eq!(
        look(&a, &b, after(t, 40)),
        [
            (first.0, first.1, State::Running, t, 300),
            (second.0, second.1, State::Running, after(t, 20), 50),
        ],
        "the longest running one keeps the first place"
    );
    end(&mut a, after(t, 50), "task_complete", "t1");
    let rows = look(&a, &b, after(t, 60));
    assert_eq!(rows[0].2, State::Running);
    assert_eq!((rows[0].0.as_str(), rows[0].4), ("b", 50));
    assert_eq!((rows[1].0.as_str(), rows[1].2), ("a", State::Finished));
}

#[test]
fn helpers_belong_to_the_session_they_work_for() {
    let t = at(15, 10, 0);
    let (mut main, mut agent) = (open("a"), helper("b", "a"));
    let mut reviewer = helper("r", "b");
    start(&mut main, t, "t1", "gpt-x", "high");
    call(&mut main, after(t, 5), 300, 300);
    start(&mut agent, after(t, 10), "t2", "gpt-x", "high");
    call(&mut agent, after(t, 12), 40, 40);
    start(&mut reviewer, after(t, 20), "t3", "codex-review", "low");
    let live = summarize([&main, &agent, &reviewer], after(t, 30));
    assert_eq!(live.tasks.len(), 1);
    let task = &live.tasks[0];
    assert_eq!((task.id.as_deref(), task.since), (Some("a"), t));
    let rows: Vec<_> = task
        .models
        .iter()
        .map(|m| (m.model.as_deref().unwrap(), m.turn.as_ref().unwrap().total))
        .collect();
    assert_eq!(rows, [("gpt-x", 300), ("gpt-x", 40), ("codex-review", 0)]);

    // Two reviews by one model add up.
    let mut second = helper("r2", "a");
    start(&mut second, after(t, 21), "t4", "codex-review", "low");
    let live = summarize([&main, &agent, &reviewer, &second], after(t, 30));
    assert_eq!(live.tasks[0].models.len(), 3);
    assert_eq!(live.tasks[0].models[2].sessions, 2);

    // The user answers a helper in the session it works for.
    tool(&mut agent, after(t, 40), "c1", "request_user_input", "{}");
    let live = summarize([&main, &agent, &reviewer], after(t, 45));
    let task = &live.tasks[0];
    assert_eq!((task.state, task.since), (State::Asking, after(t, 40)));
    assert_eq!(task.models[0].state, State::Running);
    // What else a helper does says nothing about the session itself.
    output(&mut agent, after(t, 50), "c1", "{}");
    end(&mut main, after(t, 60), "task_complete", "t1");
    let live = summarize([&main, &agent, &reviewer], after(t, 70));
    let task = &live.tasks[0];
    assert_eq!((task.state, task.since), (State::Finished, after(t, 60)));
}

#[test]
fn a_helper_without_its_session_stands_alone() {
    let t = at(15, 10, 0);
    // A log can be gone, and a damaged one can name itself.
    let logs = [helper("x", "gone"), helper("y", "z"), helper("z", "y")];
    let logs = logs.map(|mut s| {
        start(&mut s, t, "t1", "gpt-x", "low");
        s
    });
    let live = summarize(&logs, after(t, 5));
    assert_eq!(live.tasks.len(), 3);
    assert!(live.tasks.iter().all(|t| t.id.is_none()));
    assert_eq!(live.tasks[0].state, State::Running);
}

#[test]
fn an_open_question_waits_for_the_user() {
    let t = at(15, 10, 0);
    let asked = || {
        let mut s = open("a");
        start(&mut s, t, "t1", "gpt-x", "high");
        let text = r#"{"questions":[{"title":"secret-5967"}]}"#;
        tool(&mut s, after(t, 10), "c1", "request_user_input_async", text);
        output(&mut s, after(t, 11), "c1", r#"{"accepted":true}"#);
        s
    };
    let waits = Some((State::Asking, after(t, 10)));
    let mut s = asked();
    assert_eq!(doing(&s, after(t, 12)), waits);
    // Codex goes on working meanwhile, and can ask something else.
    call(&mut s, after(t, 20), 100, 100);
    let said = json!({"type": "item_completed", "item": {"type": "AgentMessage"}});
    s.apply(&event(after(t, 21), said));
    tool(&mut s, after(t, 30), "c2", "request_user_input_async", "{}");
    assert_eq!(doing(&s, after(t, 40)), waits, "the longest wait counts");
    // It outlives the silence that would otherwise look like a crash.
    assert_eq!(doing(&s, after(t, 100 * 60)), waits);
    assert_eq!(doing(&s, after(t, 121 * 60)), None);

    // It stays open when the turn ends without an answer.
    let mut s = asked();
    assert!(end(&mut s, after(t, 60), "task_complete", "t1"));
    assert_eq!(doing(&s, after(t, 70)), waits);
    assert_eq!(doing(&s, after(t, 32 * 60)), None);

    let answers: [fn(&mut Session); 4] = [
        |s| output(s, at(15, 10, 1), "c1", r#"{"accepted":false}"#),
        |s| {
            let text = json!({"type": "user_message", "message": "secret-5967"});
            s.apply(&event(at(15, 10, 1), text));
        },
        |s| {
            let item = json!({"type": "item_completed", "item": {"type": "UserMessage"}});
            s.apply(&event(at(15, 10, 1), item));
        },
        |s| start(s, at(15, 10, 1), "t2", "gpt-x", "high"),
    ];
    for answer in answers {
        let mut s = asked();
        answer(&mut s);
        assert_eq!(doing(&s, after(t, 70)).unwrap().0, State::Running);
    }
    // Whoever stops a turn is there and needs no word about its question.
    let mut s = asked();
    end(&mut s, after(t, 60), "turn_aborted", "t1");
    assert_eq!(doing(&s, after(t, 70)).unwrap().0, State::Interrupted);
}

/// Name who approves what, as every turn does.
fn approvals(s: &mut Session, time: DateTime<Local>, policy: Value, reviewer: Value) {
    s.apply(&row(
        time,
        "turn_context",
        json!({"model": "gpt-x", "cwd": DESK, "approval_policy": policy,
            "approvals_reviewer": reviewer}),
    ));
}

#[test]
fn a_call_without_result_may_wait_for_approval() {
    let t = at(15, 10, 0);
    let asked = after(t, 10);
    let started = || {
        let mut s = open("a");
        start(&mut s, t, "t1", "gpt-x", "high");
        approvals(&mut s, t, json!("on-request"), json!("user"));
        s
    };
    for (name, text) in [
        (
            "shell",
            r#"{"command":["x"],"sandbox_permissions":"require_escalated"}"#,
        ),
        (
            "exec",
            r#"await tools.exec_command({sandbox_permissions: "require_escalated"})"#,
        ),
        ("exec", "await tools.apply_patch(patch)"),
        ("apply_patch", "*** Begin Patch\n*** End Patch"),
        ("request_permissions", "{}"),
    ] {
        let mut s = started();
        tool(&mut s, asked, "c1", name, text);
        let running = Some((State::Running, t));
        assert_eq!(doing(&s, after(asked, 19)), running, "{name} {text}");
        let waits = Some((State::Approval, asked));
        assert_eq!(doing(&s, after(asked, 20)), waits, "{name} {text}");
        assert_eq!(doing(&s, after(asked, 100 * 60)), waits);
        // One that ran in parallel answers nothing.
        output(&mut s, after(asked, 30), "c0", "done");
        assert_eq!(doing(&s, after(asked, 31)), waits);
        output(&mut s, after(asked, 32), "c1", "done");
        assert_eq!(doing(&s, after(asked, 33)), running);
    }
    let mut s = started();
    tool(&mut s, asked, "c1", "exec", "await tools.exec_command({})");
    assert_eq!(doing(&s, after(asked, 60)), Some((State::Running, t)));
    // The end of a turn takes its open calls along.
    let mut s = started();
    tool(&mut s, asked, "c1", "apply_patch", "*** Begin Patch");
    end(&mut s, after(asked, 5), "turn_aborted", "t1");
    start(&mut s, after(asked, 6), "t2", "gpt-x", "high");
    assert_eq!(doing(&s, after(asked, 60)).unwrap().0, State::Running);
}

#[test]
fn nobody_waits_for_approval_when_a_reviewer_or_no_one_decides() {
    let t = at(15, 10, 0);
    for (policy, reviewer, waits) in [
        (json!("on-request"), json!(null), true),
        (json!({"granular": {"rules": true}}), json!("user"), true),
        (json!("on-request"), json!("auto_review"), false),
        (json!("never"), json!("user"), false),
        (json!(null), json!(null), false),
    ] {
        let mut s = open("a");
        start(&mut s, t, "t1", "gpt-x", "high");
        approvals(&mut s, t, policy.clone(), reviewer.clone());
        tool(&mut s, t, "c1", "apply_patch", "*** Begin Patch");
        let state = doing(&s, after(t, 60)).unwrap().0;
        assert_eq!(state == State::Approval, waits, "{policy} {reviewer}");
    }
}

#[test]
fn a_failed_turn_says_why() {
    let t = at(15, 10, 0);
    let failed = |error: Value| {
        let mut s = open("a");
        start(&mut s, t, "t1", "gpt-x", "high");
        s.apply(&event(
            after(t, 60),
            json!({"type": "task_complete", "turn_id": "t1", "error": error}),
        ));
        let task = &summarize([&s], after(t, 70)).tasks[0];
        assert_eq!((task.since, task.started), (after(t, 60), Some(t)));
        (task.state, task.failure)
    };
    let code = |info: Value| failed(json!({"codex_error_info": info, "message": "secret-5967"}));
    for (info, failure) in [
        (json!("usage_limit_exceeded"), Failure::Quota),
        (json!("project_spend_limit_exceeded"), Failure::Quota),
        (json!("context_window_exceeded"), Failure::Context),
        (
            json!({"http_connection_failed": {"http_status_code": 502}}),
            Failure::Network,
        ),
        (
            json!({"response_stream_disconnected": {"http_status_code": null}}),
            Failure::Network,
        ),
        (json!("unauthorized"), Failure::Login),
        (json!("rate_limit_exceeded"), Failure::Busy),
        (json!("server_overloaded"), Failure::Busy),
        (json!("something_new"), Failure::Other),
        (json!(null), Failure::Other),
    ] {
        assert_eq!(code(info.clone()), (State::Failed, Some(failure)), "{info}");
    }
    assert_eq!(failed(Value::Null), (State::Finished, None));

    // Codex itself can stop a turn too.
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    let stopped = json!({"type": "turn_aborted", "turn_id": "t1", "reason": "budget_limited"});
    s.apply(&event(after(t, 5), stopped));
    let task = &summarize([&s], after(t, 6)).tasks[0];
    assert_eq!(
        (task.state, task.failure),
        (State::Failed, Some(Failure::Quota))
    );
}

#[test]
fn clients_are_told_apart_by_originator() {
    let t = at(15, 10, 0);
    for (originator, source, client) in [
        (json!("Codex Desktop"), json!("vscode"), Client::Desktop),
        (json!("codex_cli_rs"), json!("cli"), Client::Cli),
        (json!("codex-tui"), json!("cli"), Client::Cli),
        (json!("codex_exec"), json!("exec"), Client::Cli),
        (json!("my_wrapper"), json!("cli"), Client::Cli),
        (json!("codex_vscode"), json!("vscode"), Client::Editor),
        (json!("my_app"), json!("vscode"), Client::Unknown),
        (json!(null), json!({"subagent": "other"}), Client::Unknown),
    ] {
        let mut s = header(json!({"id": "a", "originator": originator, "source": source}));
        start(&mut s, t, "t1", "gpt-x", "high");
        let task = &summarize([&s], after(t, 5)).tasks[0];
        assert_eq!(task.client, client, "{originator}");
    }
}

#[test]
fn silence_marks_a_turn_as_stalled_then_drops_it() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    call(&mut s, after(t, 60), 400, 400);
    let state = |minutes: i64| doing(&s, after(t, 60 + minutes * 60));
    assert_eq!(state(14), Some((State::Running, t)));
    assert_eq!(state(16), Some((State::Stalled, after(t, 60))));
    assert_eq!(state(121), None);
}

#[test]
fn finished_sessions_fade_and_running_ones_come_first() {
    let t = at(15, 10, 0);
    let (mut done, mut busy) = (open("a"), open("b"));
    start(&mut done, t, "t1", "gpt-x", "high");
    end(&mut done, after(t, 10), "task_complete", "t1");
    start(&mut busy, after(t, 5), "t2", "gpt-x", "high");
    busy.apply(&row(
        after(t, 5),
        "turn_context",
        json!({"turn_id": "t2", "model": "gpt-x", "cwd": r"D:\work\other"}),
    ));
    let states = |now| -> Vec<_> {
        let live = summarize([&done, &busy], now);
        live.tasks.iter().map(|t| t.state).collect()
    };
    assert_eq!(states(after(t, 20)), [State::Running, State::Finished]);
    assert_eq!(states(after(t, 29 * 60)), [State::Stalled, State::Finished]);
    assert_eq!(states(after(t, 31 * 60)), [State::Stalled]);
}

#[test]
fn copies_of_a_log_count_once() {
    let t = at(15, 10, 0);
    let (mut a, mut b) = (open("a"), open("a"));
    for s in [&mut a, &mut b] {
        start(s, t, "t1", "gpt-x", "high");
        call(s, after(t, 5), 400, 400);
    }
    // One of them goes on, as a session does when it continues in another log.
    call(&mut b, after(t, 8), 460, 60);
    let live = summarize([&a, &b], after(t, 10));
    assert_eq!((live.today.total, live.calls.len()), (460, 2));
    assert_eq!(live.tasks.len(), 1);
    let model = &live.tasks[0].models[0];
    assert_eq!(model.sessions, 1);
    assert_eq!(model.turn.as_ref().unwrap().total, 460);
}

#[test]
fn today_and_the_chart_follow_the_clock_across_midnight() {
    let late = at(14, 23, 50);
    let mut s = open("a");
    start(&mut s, late, "t1", "gpt-x", "high");
    call(&mut s, late, 400, 400);
    call(&mut s, at(15, 0, 5), 480, 80);
    let live = summarize([&s], at(15, 0, 10));
    assert_eq!((live.today.total, live.recent.total), (80, 80));
    assert_eq!(live.chart.len(), 1);
    let minutes = &live.chart[0].minutes;
    assert_eq!(minutes.len(), 30);
    assert_eq!((minutes[9], minutes[24]), (400, 80));
    let later = summarize([&s], at(15, 0, 25));
    assert_eq!(chart_total(&later), 80);
    // A clock that runs slightly behind must not lose the newest call.
    let early = summarize([&s], at(15, 0, 4));
    assert_eq!(early.chart[0].minutes[29], 80);
    assert!(current(late, at(15, 0, 10)) && !current(late, at(15, 2, 0)));
}

#[test]
fn opening_an_old_session_is_not_activity() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    s.apply(&event(
        t,
        json!({"type": "thread_settings_applied", "thread_settings": {"model": "gpt-x"}}),
    ));
    let live = summarize([&s], after(t, 5));
    assert!(live.tasks.is_empty() && live.calls.is_empty());
}

#[test]
fn logs_without_turn_records_still_show_their_calls() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    s.apply(&row(t, "turn_context", json!({"model": "m", "cwd": DESK})));
    // Without a single-call value the first total has no known starting point.
    for total in [100, 130] {
        s.apply(&event(
            t,
            json!({"type": "token_count", "info": {"total_token_usage": usage(total)}}),
        ));
    }
    let live = summarize([&s], after(t, 5));
    assert_eq!(live.today.total, 30);
    let model = &live.tasks[0].models[0];
    assert_eq!((model.state, model.context), (State::Idle, None));
    assert!(model.turn.is_none());
}

#[test]
fn damaged_rows_and_odd_values_are_ignored() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    let odd = json!({"input_tokens": 5, "cached_input_tokens": 9, "output_tokens": 0});
    for bad in [
        b"{\"timestamp\": tru".to_vec(),
        b"[1, 2]".to_vec(),
        b"\xff\xfe\n".to_vec(),
        event(t, json!({"type": "token_count", "info": null})),
        event(
            t,
            json!({"type": "token_count", "info": {"total_token_usage": "many"}}),
        ),
        event(
            t,
            json!({"type": "token_count", "info": {"total_token_usage": odd, "last_token_usage": odd}}),
        ),
        br#"{"type":"event_msg","payload":{"type":"task_complete"}}"#.to_vec(),
    ] {
        assert!(!s.apply(&bad));
    }
    let live = summarize([&s], after(t, 1));
    assert_eq!((live.today.total, live.calls.len()), (0, 0));
    assert_eq!(live.tasks[0].state, State::Running);
    assert_eq!(stamp(b"not json"), None);
    assert_eq!(stamp(&event(t, json!({}))), Some(t));
}

#[test]
fn only_calls_of_the_subscription_leave_its_quota_behind() {
    let t = at(15, 10, 0);
    let resets = t.timestamp() + 86400;
    let week = json!({"window_minutes": 10080, "used_percent": 40, "resets_at": resets});
    let known = json!({"limit_id": "codex", "primary": week, "secondary": null});
    // Codex names other limits once the windows are used up.
    let credits = json!({"limit_id": "premium", "primary": null, "secondary": null});
    let count = |s: &mut Session, minute: i64, total: u64, limits: &Value| {
        let counts = json!({"total_token_usage": usage(total), "last_token_usage": usage(10)});
        let info = if total > 0 { counts } else { Value::Null };
        let row = json!({"type": "token_count", "info": info, "rate_limits": limits});
        s.apply(&event(after(t, 60 * minute), row));
    };
    // One session says at ten what is left, and another one goes on after that.
    let age = |provider: &str, total: u64, limits: &Value| {
        let mut one = header(json!({"model_provider": "openai"}));
        count(&mut one, 0, 100, &known);
        let mut other = header(json!({"model_provider": provider}));
        count(&mut other, -1, 100, &Value::Null);
        count(&mut other, 1, total, limits);
        let mut quota = one.take_quota();
        quota.merge(other.take_quota());
        quota.view(after(t, 3600)).unwrap().age
    };
    assert_eq!(age("openai", 110, &credits), Age::Behind);
    assert_eq!(age("openai", 110, &Value::Null), Age::Behind);
    assert_eq!(age("openai", 110, &known), Age::Unused, "it says it, too");
    assert_eq!(age("custom", 110, &credits), Age::Unused);
    // The same counts again, or none at all, are no call.
    assert_eq!(age("openai", 100, &credits), Age::Unused);
    assert_eq!(age("openai", 0, &credits), Age::Unused);
}

#[test]
fn summaries_hold_no_message_text() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    s.apply(&row(
        t,
        "response_item",
        json!({"type": "message", "content": [{"text": "secret-5967"}]}),
    ));
    let question = r#"{"questions":[{"title":"secret-5967"}]}"#;
    tool(&mut s, t, "c1", "request_user_input_async", question);
    s.apply(&event(
        after(t, 1),
        json!({"type": "task_complete", "turn_id": "t1", "last_agent_message": "secret-5967",
            "error": {"message": "secret-5967", "codex_error_info": "secret-5967"}}),
    ));
    let text = serde_json::to_string(&summarize([&s], after(t, 2))).unwrap();
    assert!(text.contains("gpt-x") && !text.contains("secret-5967"));
}

#[test]
fn a_plan_a_call_and_changed_files_tell_how_far_it_is() {
    let t = at(15, 10, 0);
    let mut s = Session::codex("a.jsonl".as_ref(), true);
    s.apply(&row(t, "session_meta", json!({"id": "a", "cwd": DESK})));
    start(&mut s, t, "t1", "gpt-x", "high");
    let see = |s: &Session, seconds| summarize([s], after(t, seconds)).tasks.remove(0);
    let steps = r#"[{"step":"look","status":"completed"},{"step":"build","status":"in_progress"}]"#;
    let plan = format!(r#"{{"explanation":"x","plan":{steps}}}"#);
    tool(&mut s, after(t, 1), "c1", "update_plan", &plan);
    assert!(see(&s, 2).steps.is_empty() && see(&s, 2).act.is_none());
    output(&mut s, after(t, 2), "c1", "Plan updated");
    let found = see(&s, 3).steps;
    assert_eq!(
        found.iter().map(|s| s.stage).collect::<Vec<_>>(),
        [Stage::Done, Stage::Doing]
    );
    assert_eq!(found[1].text.as_deref(), Some("build"));

    let act = |s: &Session, seconds| {
        let act = see(s, seconds).act;
        act.map(|act| (act.action, (act.since - t).num_seconds()))
    };
    tool(
        &mut s,
        after(t, 10),
        "c2",
        "exec",
        "await tools.exec_command({cmd: 'x'})",
    );
    assert_eq!(act(&s, 15), Some((Action::Command, 10)));
    // It goes on in the background, and is waited for again and again.
    output(&mut s, after(t, 20), "c2", "Script running");
    assert_eq!(act(&s, 21), None);
    for (call, from) in [("c3", 22), ("c4", 32)] {
        tool(&mut s, after(t, from), call, "wait", r#"{"cell_id":"1"}"#);
        assert_eq!(act(&s, from + 1), Some((Action::Command, 10)));
        output(&mut s, after(t, from + 5), call, "Script running");
    }
    for (call, name, text, action) in [
        ("d1", "exec", "tools.apply_patch(p)", Some(Action::Edit)),
        ("d2", "exec", "await tools.web__run({})", Some(Action::Web)),
        ("d3", "exec", "await eval(load('x'))", Some(Action::Command)),
        ("d4", "view_image", "{}", Some(Action::Read)),
        ("d5", "spawn_agent", "{}", Some(Action::Agent)),
        ("d6", "request_user_input_async", "{}", None),
    ] {
        tool(&mut s, after(t, 50), call, name, text);
        // Nothing here needs the user, who approves nothing.
        assert_eq!(see(&s, 51).act.map(|act| act.action), action, "{name}");
        output(&mut s, after(t, 52), call, "done");
    }

    let change = |status: &str| {
        let changes = json!({r"D:\work\desk\a.rs": {"type": "update"},
            "D:/work/desk/b.rs": {"type": "update", "move_path": r"D:\work\desk\c.rs"},
            r"D:\other\d.rs": {"type": "add"}});
        let item = json!({"type": "FileChange", "status": status, "changes": changes});
        event(
            after(t, 60),
            json!({"type": "item_completed", "item": item}),
        )
    };
    s.apply(&change("failed"));
    assert_eq!(see(&s, 61).changed, 0);
    s.apply(&change("completed"));
    s.apply(&change("completed"));
    assert_eq!(see(&s, 61).changed, 2);

    tool(&mut s, after(t, 70), "c9", "exec", "x");
    assert!(end(&mut s, after(t, 80), "turn_aborted", "t1"));
    let task = see(&s, 81);
    assert_eq!((task.act, task.steps.len(), task.changed), (None, 2, 2));
    // The next turn starts over.
    start(&mut s, after(t, 90), "t2", "gpt-x", "high");
    let task = see(&s, 91);
    assert_eq!((task.steps.len(), task.changed), (0, 0));
}

#[test]
fn a_silence_that_began_before_someone_left_is_news_to_them() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    call(&mut s, after(t, 5), 100, 100);
    let mut quiet = open("b");
    start(&mut quiet, after(t, -3600), "t1", "gpt-x", "high");
    // They left a minute later. By then nobody could know that it had stopped.
    let left = after(t, 65);
    for back in [at(15, 11, 30), at(15, 13, 0), at(16, 9, 0)] {
        let seen = past([&s, &quiet], (left, back), back);
        let tasks = seen
            .tasks
            .iter()
            .map(|did| (did.task.id.as_deref(), did.task.state));
        assert_eq!(tasks.collect::<Vec<_>>(), [(Some("a"), State::Stalled)]);
        assert_eq!(seen.used.total, 0);
        assert!(s.active(back, Some(left)));
    }
    assert!(!s.active(at(16, 9, 0), None));
    assert!(summarize([&s, &quiet], at(15, 13, 0)).tasks.is_empty());
}
