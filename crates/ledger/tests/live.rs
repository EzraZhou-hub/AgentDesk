use agentdesk_ledger::live::{Live, Session, State, current, stamp, summarize};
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

fn open(id: &str) -> Session {
    let mut s = Session::default();
    s.apply(&row(
        at(1, 9, 0),
        "session_meta",
        json!({"id": id, "cwd": DESK}),
    ));
    s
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

fn chart_total(live: &Live) -> u128 {
    live.chart.iter().flat_map(|s| &s.minutes).sum()
}

#[test]
fn a_turn_is_running_until_its_end_record() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    let live = summarize([&s], after(t, 5));
    let space = &live.workspaces[0];
    assert_eq!(space.project.as_deref(), Some(DESK));
    assert_eq!((space.state, space.since), (State::Running, t));
    let model = &space.models[0];
    assert_eq!(model.model.as_deref(), Some("gpt-x"));
    assert_eq!(model.reasoning_effort.as_deref(), Some("high"));
    assert_eq!((model.sessions, model.last), (1, None));
    assert_eq!(model.turn.as_ref().unwrap().total, 0);

    call(&mut s, after(t, 10), 400, 400);
    let live = summarize([&s], after(t, 12));
    let model = &live.workspaces[0].models[0];
    assert_eq!(model.turn.as_ref().unwrap().total, 400);
    assert_eq!(model.last.unwrap().input_tokens, 400);
    assert_eq!(model.context, Some(0.4));
    assert_eq!(live.recent.total, 400);
    let json = serde_json::to_value(&live).unwrap();
    assert_eq!(json["workspaces"][0]["state"], "running");
    assert_eq!(json["calls"][0]["usage"]["cached_input_tokens"], 200);

    for (kind, turn) in [("task_complete", "t1"), ("turn_aborted", "t2")] {
        assert!(end(&mut s, after(t, 100), kind, turn));
        assert!(!end(&mut s, after(t, 101), kind, turn), "ends only once");
        let live = summarize([&s], after(t, 130));
        let space = &live.workspaces[0];
        assert_eq!((space.state, space.since), (State::Idle, after(t, 100)));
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
    let space = &live.workspaces[0];
    assert_eq!(space.state, State::Running);
    assert_eq!((space.since, space.models.len()), (after(t, 60), 1));
    assert_eq!(space.models[0].model.as_deref(), Some("gpt-y"));
    assert_eq!(space.models[0].turn.as_ref().unwrap().total, 30);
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
    let model = &live.workspaces[0].models[0];
    assert_eq!(model.turn.as_ref().unwrap().total, 200);
    assert_eq!(chart_total(&live), 200);
}

#[test]
fn models_in_one_workspace_stay_apart_and_sessions_of_one_model_join() {
    let t = at(15, 10, 0);
    let (mut a, mut b, mut reviewer) = (open("a"), open("b"), open("r"));
    start(&mut a, after(t, 20), "t1", "gpt-x", "high");
    call(&mut a, after(t, 25), 300, 300);
    start(&mut b, t, "t2", "gpt-x", "high");
    call(&mut b, after(t, 30), 50, 50);
    start(
        &mut reviewer,
        after(t, 31),
        "t3",
        "codex-auto-review",
        "low",
    );
    let live = summarize([&a, &b, &reviewer], after(t, 40));
    assert_eq!(live.workspaces.len(), 1);
    let space = &live.workspaces[0];
    assert_eq!(space.since, t, "the longest running turn");
    let names: Vec<_> = space.models.iter().map(|m| m.model.as_deref()).collect();
    assert_eq!(names, [Some("gpt-x"), Some("codex-auto-review")]);
    let main = &space.models[0];
    assert_eq!((main.sessions, main.since), (2, t));
    assert_eq!(main.turn.as_ref().unwrap().total, 350);
    assert_eq!(main.last.unwrap().input_tokens, 50);

    // A finished session no longer adds to the running one.
    end(&mut a, after(t, 50), "task_complete", "t1");
    let live = summarize([&a, &b, &reviewer], after(t, 60));
    let main = &live.workspaces[0].models[0];
    assert_eq!((main.state, main.sessions), (State::Running, 1));
    assert_eq!(main.turn.as_ref().unwrap().total, 50);
}

#[test]
fn silence_marks_a_turn_as_stalled_then_drops_it() {
    let t = at(15, 10, 0);
    let mut s = open("a");
    start(&mut s, t, "t1", "gpt-x", "high");
    call(&mut s, after(t, 60), 400, 400);
    let state = |minutes: i64| {
        let live = summarize([&s], after(t, 60 + minutes * 60));
        live.workspaces.first().map(|w| (w.state, w.since))
    };
    assert_eq!(state(14), Some((State::Running, t)));
    assert_eq!(state(16), Some((State::Stalled, after(t, 60))));
    assert_eq!(state(121), None);
}

#[test]
fn finished_workspaces_fade_and_running_ones_come_first() {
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
        live.workspaces.iter().map(|w| w.state).collect()
    };
    assert_eq!(states(after(t, 20)), [State::Running, State::Idle]);
    assert_eq!(states(after(t, 29 * 60)), [State::Stalled, State::Idle]);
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
    let model = &live.workspaces[0].models[0];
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
    assert!(live.workspaces.is_empty() && live.calls.is_empty());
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
    let model = &live.workspaces[0].models[0];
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
    assert_eq!(live.workspaces[0].state, State::Running);
    assert_eq!(stamp(b"not json"), None);
    assert_eq!(stamp(&event(t, json!({}))), Some(t));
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
    s.apply(&event(
        after(t, 1),
        json!({"type": "task_complete", "turn_id": "t1", "last_agent_message": "secret-5967"}),
    ));
    let text = serde_json::to_string(&summarize([&s], after(t, 2))).unwrap();
    assert!(text.contains("gpt-x") && !text.contains("secret-5967"));
}
