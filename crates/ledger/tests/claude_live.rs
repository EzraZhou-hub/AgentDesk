use agentdesk_ledger::{
    Tool,
    live::{
        Action, Client, Doing, Failure, Live, Open, Program, Session, Stage, State, Task, past,
        summarize,
    },
    quota::claude::Answers,
};
use chrono::{DateTime, Local, TimeDelta, TimeZone};
use serde_json::{Value, json};
use std::path::PathBuf;

type Time = DateTime<Local>;

const DESK: &str = r"D:\work\desk";
const OPUS: &str = "claude-opus-5-6";

/// Minutes and seconds after noon.
fn at(minute: i64, second: i64) -> Time {
    let noon = Local.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
    noon + TimeDelta::minutes(minute) + TimeDelta::seconds(second)
}

/// A log fed row by row, as Claude Code writes them.
struct Log {
    session: Session,
    /// What its rows say, whatever the log is called.
    id: String,
    model: &'static str,
}

impl Log {
    /// Logs are named after their session, those of helpers after both.
    fn new(name: &str) -> Self {
        Self::born(name, at(0, 0), false)
    }

    fn born(name: &str, born: Time, names: bool) -> Self {
        let folder = PathBuf::from(r"C:\logs\projects\D--work-desk");
        let (id, path) = match name.split_once('/') {
            Some((id, agent)) => {
                let helpers = folder.join(id).join("subagents");
                (id, helpers.join(format!("agent-{agent}.jsonl")))
            }
            None => (name, folder.join(format!("{name}.jsonl"))),
        };
        Self {
            session: Session::claude(&path, Some(born), names),
            id: id.into(),
            model: OPUS,
        }
    }

    fn row(&mut self, time: Time, mut row: Value) -> bool {
        let fields = row.as_object_mut().unwrap();
        for (key, value) in [
            ("timestamp", time.to_rfc3339()),
            ("sessionId", self.id.clone()),
            ("cwd", DESK.into()),
            ("entrypoint", "claude-desktop".into()),
        ] {
            fields.entry(key).or_insert(value.into());
        }
        self.session.apply(row.to_string().as_bytes())
    }

    fn user(&mut self, time: Time, content: Value) -> bool {
        let message = json!({"role": "user", "content": content});
        self.row(time, json!({"type": "user", "message": message}))
    }

    fn prompt(&mut self, time: Time) {
        assert!(!self.user(time, json!("do it")));
    }

    fn result(&mut self, time: Time, call: &str) -> bool {
        let block = json!({"type": "tool_result", "tool_use_id": call, "content": "done"});
        self.user(time, json!([block]))
    }

    /// Every answer here has a hundred tokens of input and ten of output.
    fn says(&mut self, time: Time, id: &str, stop: &str, block: Value) -> bool {
        let usage = json!({"input_tokens": 10, "cache_creation_input_tokens": 20,
            "cache_read_input_tokens": 70, "output_tokens": 10});
        let message = json!({"id": id, "model": self.model, "role": "assistant",
            "content": [block], "stop_reason": stop, "usage": usage});
        let row = json!({"type": "assistant", "effort": "max", "message": message});
        self.row(time, row)
    }

    fn answer(&mut self, time: Time, id: &str, stop: &str) -> bool {
        self.says(time, id, stop, json!({"type": "text", "text": "fine"}))
    }

    fn uses(&mut self, time: Time, call: &str, name: &str) {
        self.calls(time, call, name, json!({}));
    }

    fn calls(&mut self, time: Time, call: &str, name: &str, input: Value) {
        let block = json!({"type": "tool_use", "id": call, "name": name, "input": input});
        assert!(!self.says(time, &format!("use_{call}"), "tool_use", block));
    }

    /// A call that comes back at once with these words, or with an error.
    fn did(&mut self, time: Time, name: &str, input: Value, says: Result<&str, &str>) {
        let call = format!("{name}-{time}-{input}");
        self.calls(time, &call, name, input);
        let block = json!({"type": "tool_result", "tool_use_id": call, "is_error": says.is_err(),
            "content": [{"type": "text", "text": says.unwrap_or_else(|e| e)}]});
        self.user(time, json!([block]));
    }

    fn plans(&mut self, time: Time, input: Value) {
        self.did(
            time,
            "mcp__ccd_turn__update_plan",
            input,
            Ok("Plan updated."),
        );
    }

    /// One letter for each step: open, at it or done.
    fn steps(&self, now: Time) -> String {
        let steps = self.task(now).steps.into_iter();
        let letter = |step: agentdesk_ledger::live::Step| match step.stage {
            Stage::Pending => 'o',
            Stage::Doing => 'a',
            Stage::Done => 'd',
        };
        steps.map(letter).collect()
    }

    /// Claude Code writes errors as if a model had said them.
    fn error(&mut self, time: Time, stop: &str, error: &str, code: &str, limits: Value) -> bool {
        let message = json!({"id": "x", "model": "<synthetic>", "role": "assistant",
            "content": [{"type": "text", "text": "API Error"}], "stop_reason": stop,
            "usage": {"input_tokens": 0, "output_tokens": 0}});
        self.row(
            time,
            json!({"type": "assistant", "isApiErrorMessage": !error.is_empty(), "error": error,
                "apiError": code, "quotaLimits": limits, "message": message}),
        )
    }

    fn open(&mut self, doing: Doing, since: Time) {
        self.open_from(at(0, 0), doing, since);
    }

    fn open_from(&mut self, opened: Time, doing: Doing, since: Time) {
        let open = Open {
            pid: 7,
            opened,
            doing,
            since,
        };
        self.session.note(Program::Open(open));
    }

    fn view(&self, now: Time) -> Live {
        summarize([&self.session], now)
    }

    fn task(&self, now: Time) -> Task {
        self.view(now).tasks.remove(0)
    }

    /// What it is doing, and since when.
    fn doing(&self, now: Time) -> Option<(State, Time)> {
        let tasks = self.view(now).tasks;
        tasks.first().map(|t| (t.state, t.since))
    }
}

#[test]
fn a_turn_runs_from_the_prompt_to_its_last_answer() {
    let mut log = Log::new("a");
    // Opening a session is not work yet.
    log.row(at(0, 0), json!({"type": "mode", "mode": "normal"}));
    assert_eq!(log.doing(at(0, 1)), None);
    log.prompt(at(1, 0));
    let task = log.task(at(1, 5));
    assert_eq!((task.state, task.since), (State::Running, at(1, 0)));
    assert_eq!((task.tool, task.client), (Tool::Claude, Client::Desktop));
    assert_eq!(task.id.as_deref(), Some("a"));
    assert_eq!(task.project.as_deref(), Some(DESK));
    assert_eq!((task.opened, task.pid), (Some(at(0, 0)), None));

    // One answer takes several rows, which repeat its usage.
    log.uses(at(1, 10), "1", "Bash");
    log.uses(at(1, 11), "1", "Bash");
    assert!(!log.result(at(1, 20), "1"));
    let view = log.view(at(1, 30));
    let model = &view.tasks[0].models[0];
    assert_eq!(model.model.as_deref(), Some(OPUS));
    assert_eq!(model.reasoning_effort.as_deref(), Some("max"));
    assert_eq!(model.turn.unwrap().total, 110);
    let last = model.last.unwrap();
    assert_eq!(
        (last.input_tokens, last.cached_input_tokens),
        (100, Some(70))
    );
    assert_eq!((view.today.total, view.calls.len()), (110, 1));
    assert_eq!(
        (view.calls[0].tool, view.calls[0].time),
        (Tool::Claude, at(1, 10))
    );

    assert!(log.answer(at(2, 0), "msg_2", "end_turn"));
    // The rest of the last answer does not end it again, or go on with it.
    assert!(!log.answer(at(2, 1), "msg_2", "end_turn"));
    let task = log.task(at(3, 0));
    assert_eq!((task.state, task.since), (State::Finished, at(2, 0)));
    assert_eq!(task.started, Some(at(1, 0)));
    assert_eq!(task.models[0].turn.unwrap().total, 220);

    log.prompt(at(5, 0));
    assert_eq!(log.doing(at(5, 1)), Some((State::Running, at(5, 0))));
    assert_eq!(log.task(at(5, 1)).models[0].turn.unwrap().total, 0);
    assert_eq!(log.view(at(5, 1)).today.total, 220);
}

#[test]
fn notes_and_commands_only_start_a_turn_with_an_answer() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.answer(at(1, 0), "msg_1", "end_turn");
    let finished = Some((State::Finished, at(1, 0)));
    for (second, text) in [
        (0, "<command-name>/model</command-name>"),
        (1, "<local-command-stdout>ok</local-command-stdout>"),
        (2, "<bash-input>dir</bash-input>"),
    ] {
        assert!(!log.user(at(2, second), json!(text)));
        assert_eq!(log.doing(at(2, 30)), finished, "{text}");
    }
    let message = json!({"role": "user", "content": "note"});
    for mark in ["isMeta", "isCompactSummary"] {
        let mut row = json!({"type": "user", "message": message});
        row[mark] = true.into();
        assert!(!log.row(at(3, 0), row));
        assert_eq!(log.doing(at(3, 1)), finished, "{mark}");
    }
    // Some commands are for the model. So is a message from another session.
    log.user(at(9, 0), json!("<command-message>review</command-message>"));
    log.uses(at(9, 5), "1", "Bash");
    let task = log.task(at(9, 6));
    assert_eq!((task.state, task.since), (State::Running, at(9, 0)));
    assert_eq!(task.models[0].turn.unwrap().total, 110);

    // Everything else that comes from outside is a prompt.
    for (minute, content) in [
        (20, json!("<task-notification>done</task-notification>")),
        (
            21,
            json!([{"type": "text", "text": "<system-reminder>x</system-reminder> go"}]),
        ),
        (22, json!([{"type": "image", "source": {}}])),
    ] {
        log.user(at(minute, 0), content);
        assert_eq!(
            log.doing(at(minute, 1)),
            Some((State::Running, at(minute, 0)))
        );
    }
}

#[test]
fn an_answer_after_the_end_goes_on_with_the_turn() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    assert!(log.answer(at(1, 0), "msg_1", "end_turn"));
    log.uses(at(1, 2), "1", "Bash");
    let task = log.task(at(1, 3));
    assert_eq!((task.state, task.since), (State::Running, at(0, 0)));
    assert_eq!(task.models[0].turn.unwrap().total, 220);
    // A message that the program answers itself is no answer.
    assert!(log.answer(at(2, 0), "msg_2", "end_turn"));
    assert!(!log.error(at(2, 5), "stop_sequence", "", "", Value::Null));
    assert_eq!(log.doing(at(3, 0)), Some((State::Finished, at(2, 0))));
}

#[test]
fn questions_and_plans_wait_for_the_user() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.uses(at(1, 0), "1", "AskUserQuestion");
    assert_eq!(log.doing(at(1, 0)), Some((State::Asking, at(1, 0))));
    log.result(at(2, 0), "1");
    assert_eq!(log.doing(at(2, 0)), Some((State::Running, at(0, 0))));
    log.uses(at(3, 0), "2", "ExitPlanMode");
    // Whoever approves at once needs no word.
    assert_eq!(log.doing(at(3, 4)), Some((State::Running, at(0, 0))));
    assert_eq!(log.doing(at(3, 5)), Some((State::Approval, at(3, 0))));
    // Other calls can take long without waiting for anybody.
    log.result(at(4, 0), "2");
    log.uses(at(5, 0), "3", "Bash");
    assert_eq!(log.doing(at(9, 0)), Some((State::Running, at(0, 0))));
    // What the log says is more exact than the registry, whatever that says.
    log.uses(at(10, 0), "4", "AskUserQuestion");
    for doing in [Doing::Approval, Doing::Busy, Doing::Idle] {
        log.open(doing, at(10, 1));
        assert_eq!(log.doing(at(12, 0)), Some((State::Asking, at(10, 0))));
    }
}

#[test]
fn an_answered_question_is_not_asked_again_by_an_older_status() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.uses(at(1, 0), "1", "AskUserQuestion");
    log.open(Doing::Asking, at(1, 1));
    assert_eq!(log.doing(at(2, 0)), Some((State::Asking, at(1, 0))));
    log.result(at(2, 0), "1");
    assert_eq!(log.doing(at(2, 0)), Some((State::Running, at(0, 0))));
    // The next one can come without a row of its own.
    log.open(Doing::Asking, at(3, 0));
    assert_eq!(log.doing(at(3, 0)), Some((State::Asking, at(3, 0))));
}

#[test]
fn an_interrupt_ends_the_turn_and_its_questions() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.uses(at(1, 0), "1", "AskUserQuestion");
    let text = "[Request interrupted by user for tool use]";
    assert!(log.user(at(2, 0), json!([{"type": "text", "text": text}])));
    assert_eq!(log.doing(at(3, 0)), Some((State::Interrupted, at(2, 0))));
    // Nothing was running this time.
    assert!(!log.user(at(3, 0), json!(text)));
    log.prompt(at(4, 0));
    assert_eq!(log.doing(at(4, 0)), Some((State::Running, at(4, 0))));
}

#[test]
fn a_failure_says_why_and_until_when() {
    let mut log = Log::new("a");
    let resets = at(90, 0);
    log.prompt(at(0, 0));
    // It tries again.
    assert!(!log.error(
        at(0, 5),
        "tool_use",
        "server_error",
        "connection_failed",
        Value::Null
    ));
    assert_eq!(log.doing(at(0, 6)), Some((State::Running, at(0, 0))));
    let limits = json!({"status": 429, "resetsAt": resets.timestamp()});
    assert!(log.error(
        at(1, 0),
        "stop_sequence",
        "rate_limit",
        "usage_limit_reached",
        limits
    ));
    let task = log.task(at(2, 0));
    assert_eq!((task.state, task.since), (State::Failed, at(1, 0)));
    assert_eq!(task.failure, Some(Failure::Quota));
    assert_eq!(task.resets, Some(resets));
    // Nothing of this was a call.
    assert_eq!(log.view(at(2, 0)).today.total, 0);

    for (error, code, failure) in [
        ("server_error", "connection_failed", Failure::Network),
        ("rate_limit", "model_requires_usage_credits", Failure::Quota),
        ("billing_error", "", Failure::Quota),
        ("rate_limit", "", Failure::Busy),
        ("server_error", "", Failure::Busy),
        ("overloaded", "", Failure::Busy),
        ("authentication_failed", "", Failure::Login),
        ("invalid_request", "prompt_too_long", Failure::Context),
        ("something_new", "", Failure::Other),
    ] {
        log.prompt(at(3, 0));
        assert_eq!(log.task(at(3, 0)).failure, None);
        assert!(log.error(at(4, 0), "stop_sequence", error, code, Value::Null));
        let task = log.task(at(4, 0));
        assert_eq!(task.failure, Some(failure), "{error} {code}");
        assert_eq!(task.resets, None);
    }
    // A model can end a turn without doing it.
    log.prompt(at(5, 0));
    assert!(log.answer(at(5, 1), "msg_9", "refusal"));
    let task = log.task(at(5, 2));
    assert_eq!(
        (task.state, task.failure),
        (State::Failed, Some(Failure::Other))
    );
}

#[test]
fn the_registry_settles_what_the_log_leaves_open() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.uses(at(0, 5), "1", "Bash");
    let running = Some((State::Running, at(0, 0)));
    // Without it, a long pause can mean anything.
    assert_eq!(log.doing(at(15, 5)), running);
    assert_eq!(log.doing(at(16, 0)), Some((State::Stalled, at(0, 5))));
    assert_eq!(log.doing(at(121, 0)), None);

    log.open(Doing::Busy, at(0, 0));
    assert_eq!(log.doing(at(200, 0)), running);
    assert!(log.session.active(at(200, 0) + TimeDelta::days(1), None));
    assert_eq!(log.task(at(1, 0)).pid, Some(7));

    log.open(Doing::Approval, at(1, 0));
    assert_eq!(log.doing(at(1, 4)), running);
    assert_eq!(log.doing(at(1, 5)), Some((State::Approval, at(1, 0))));
    assert_eq!(log.doing(at(200, 0)), Some((State::Approval, at(1, 0))));
    log.open(Doing::Asking, at(2, 0));
    assert_eq!(log.doing(at(2, 0)), Some((State::Asking, at(2, 0))));

    // The status can be a moment behind the log.
    log.open(Doing::Idle, at(0, 10));
    assert_eq!(log.doing(at(0, 30)), running);
    let stopped = Some((State::Interrupted, at(0, 10)));
    assert_eq!(log.doing(at(0, 31)), stopped);
    assert_eq!(log.doing(at(30, 0)), stopped);
    assert_eq!(log.doing(at(31, 0)), None);

    // The program was closed or it crashed.
    log.session.note(Program::Unknown);
    assert_eq!(log.doing(at(1, 0)), Some((State::Interrupted, at(0, 5))));
    log.session.note(Program::Unknown);
    let task = log.task(at(2, 0));
    assert_eq!((task.state, task.pid), (State::Interrupted, None));
    // Another program goes on with the session.
    log.prompt(at(3, 0));
    assert_eq!(log.doing(at(3, 0)), Some((State::Running, at(3, 0))));
}

#[test]
fn a_turn_does_not_go_on_in_a_program_that_was_started_later() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.uses(at(0, 5), "1", "Bash");
    // Reopened after a crash that was not noticed.
    for doing in [Doing::Idle, Doing::Busy] {
        log.open_from(at(10, 0), doing, at(10, 1));
        assert_eq!(log.doing(at(11, 0)), Some((State::Interrupted, at(0, 5))));
    }
    // It can go on without a new prompt.
    log.uses(at(12, 0), "2", "Bash");
    assert_eq!(log.doing(at(12, 0)), Some((State::Running, at(0, 0))));
}

#[test]
fn an_entry_that_was_left_behind_ends_an_open_turn_at_once() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.session.note(Program::Gone);
    assert_eq!(log.doing(at(0, 1)), Some((State::Interrupted, at(0, 0))));
    log.answer(at(1, 0), "msg_1", "end_turn");
    log.session.note(Program::Gone);
    assert_eq!(log.doing(at(1, 1)), Some((State::Finished, at(1, 0))));
}

#[test]
fn a_finished_turn_can_still_leave_something_to_approve() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.answer(at(1, 0), "msg_1", "end_turn");
    let finished = Some((State::Finished, at(1, 0)));
    // The status follows the log, not the other way round.
    for doing in [Doing::Busy, Doing::Idle] {
        log.open(doing, at(1, 1));
        assert_eq!(log.doing(at(2, 0)), finished);
    }
    // A helper in the background needs the user.
    log.open(Doing::Approval, at(40, 0));
    assert_eq!(log.doing(at(41, 0)), Some((State::Approval, at(40, 0))));
}

#[test]
fn helpers_belong_to_their_session_and_end_with_a_handback() {
    let mut main = Log::new("a");
    main.prompt(at(0, 0));
    main.uses(at(0, 5), "1", "Agent");
    let mut helper = Log::new("a/1");
    helper.model = "claude-haiku-5-5";
    helper.prompt(at(0, 6));
    helper.uses(at(0, 10), "2", "Read");
    let look = |main: &Log, helper: &Log, now| {
        let live = summarize([&helper.session, &main.session], now);
        assert_eq!(live.tasks.len(), 1);
        live
    };
    let live = look(&main, &helper, at(0, 11));
    let task = &live.tasks[0];
    assert_eq!(
        (task.id.as_deref(), task.state),
        (Some("a"), State::Running)
    );
    let models: Vec<_> = task.models.iter().map(|m| m.model.as_deref()).collect();
    assert_eq!(models, [Some(OPUS), Some("claude-haiku-5-5")]);
    assert_eq!(live.today.total, 220);

    // It can work in the background. Its result starts the next turn.
    main.answer(at(1, 0), "msg_2", "end_turn");
    let task = &look(&main, &helper, at(1, 1)).tasks[0];
    assert_eq!((task.state, task.since), (State::Running, at(0, 0)));
    helper.uses(at(2, 0), "3", "SubagentHandback");
    let task = &look(&main, &helper, at(2, 0)).tasks[0];
    assert_eq!(task.models[1].state, State::Running);
    assert!(helper.result(at(2, 1), "3"));
    let task = &look(&main, &helper, at(2, 2)).tasks[0];
    assert_eq!((task.state, task.since), (State::Finished, at(1, 0)));
    assert_eq!(task.models[1].state, State::Finished);

    // The user is asked in the session itself. Its helper only ends with it.
    let mut helper = Log::new("a/2");
    helper.prompt(at(3, 0));
    helper.open(Doing::Approval, at(3, 0));
    let task = helper.task(at(4, 0));
    assert_eq!((task.id, task.state), (None, State::Running));
    helper.session.note(Program::Unknown);
    assert_eq!(helper.doing(at(4, 0)), Some((State::Interrupted, at(3, 0))));
}

#[test]
fn a_fork_is_listed_once_it_does_something() {
    // Rows that were copied can keep the id of their session or get a new one.
    for id in ["a", "b"] {
        let mut old = Log::new("a");
        let mut fork = Log::born("b", at(9, 0), false);
        fork.id = id.into();
        for log in [&mut old, &mut fork] {
            log.prompt(at(0, 0));
            log.answer(at(1, 0), "msg_1", "end_turn");
        }
        let look = |fork: &Log, now| {
            let live = summarize([&fork.session, &old.session], now);
            let ids: Vec<_> = live.tasks.iter().map(|t| t.id.clone().unwrap()).collect();
            (ids, live.today.total)
        };
        assert_eq!(look(&fork, at(10, 0)), (vec!["a".to_owned()], 110));
        fork.id = "b".into();
        fork.prompt(at(11, 0));
        let both = vec!["b".to_owned(), "a".to_owned()];
        assert_eq!(look(&fork, at(11, 0)), (both.clone(), 110));
        fork.answer(at(12, 0), "msg_2", "end_turn");
        assert_eq!(look(&fork, at(12, 0)), (both, 220));
    }
    // A session that moved to another folder is in a newer file than its fork.
    let mut old = Log::born("a", at(20, 0), false);
    let mut fork = Log::born("b", at(9, 0), false);
    fork.id = "a".into();
    for log in [&mut old, &mut fork] {
        log.prompt(at(0, 0));
        log.answer(at(1, 0), "msg_1", "end_turn");
    }
    let live = summarize([&fork.session, &old.session], at(21, 0));
    assert_eq!(live.tasks.len(), 1);
    assert_eq!(live.tasks[0].id.as_deref(), Some("a"));
}

#[test]
fn context_goes_by_the_whole_input() {
    for (model, window) in [
        ("claude-opus-5-6", Some(1e6)),
        ("claude-haiku-5-5", Some(1e6)),
        ("claude-haiku-4-5-20251001", Some(2e5)),
        ("claude-future-9", None),
    ] {
        let mut log = Log::new("a");
        log.model = model;
        log.prompt(at(0, 0));
        log.answer(at(0, 1), "msg_1", "tool_use");
        let context = log.task(at(0, 2)).models[0].context;
        assert_eq!(context, window.map(|w| 100. / w), "{model}");
    }
}

#[test]
fn names_stay_out_unless_wanted() {
    let title = json!({"type": "custom-title", "customTitle": " secret-5967 "});
    for (names, expected) in [(false, None), (true, Some("secret-5967"))] {
        let mut log = Log::born("a", at(0, 0), names);
        log.row(
            at(0, 0),
            json!({"type": "custom-title", "customTitle": "older"}),
        );
        log.row(at(0, 0), title.clone());
        log.prompt(at(0, 0));
        assert_eq!(log.task(at(0, 1)).name.as_deref(), expected);
    }
}

#[test]
fn clients_are_told_apart_by_entrypoint() {
    for (entrypoint, client) in [
        ("claude-desktop", Client::Desktop),
        ("cli", Client::Cli),
        ("sdk-cli", Client::Cli),
        ("claude-vscode", Client::Editor),
        ("claude-jetbrains", Client::Editor),
        ("remote", Client::Unknown),
    ] {
        let mut log = Log::new("a");
        let message = json!({"role": "user", "content": "go"});
        let row = json!({"type": "user", "message": message, "entrypoint": entrypoint});
        log.row(at(0, 0), row);
        assert_eq!(log.task(at(0, 0)).client, client, "{entrypoint}");
    }
}

#[test]
fn a_session_keeps_its_project_wherever_it_goes() {
    let mut log = Log::new("a");
    let message = json!({"role": "user", "content": "go"});
    let row = json!({"type": "user", "message": message, "cwd": r"D:\work\desk\src"});
    log.row(at(0, 0), row);
    assert_eq!(log.task(at(0, 0)).project.as_deref(), Some(DESK));
}

#[test]
fn each_tool_adds_up_on_its_own() {
    let mut claude = Log::new("a");
    claude.prompt(at(0, 0));
    claude.answer(at(0, 1), "msg_1", "tool_use");
    let mut codex = Session::default();
    let usage = json!({"input_tokens": 30, "output_tokens": 0});
    let row = json!({"timestamp": at(0, 2).to_rfc3339(), "type": "event_msg", "payload": {
        "type": "token_count", "info": {"total_token_usage": usage, "last_token_usage": usage}}});
    codex.apply(row.to_string().as_bytes());
    let live = summarize([&claude.session, &codex], at(6, 0));
    assert_eq!((live.today.total, live.recent.total), (140, 0));
    let live = summarize([&claude.session, &codex], at(5, 1));
    assert_eq!((live.today.total, live.recent.total), (140, 140));
    let split: Vec<_> = live
        .split
        .iter()
        .map(|p| (p.tool, p.today.total, p.recent.total))
        .collect();
    assert_eq!(split, [(Tool::Codex, 30, 30), (Tool::Claude, 110, 110)]);
}

#[test]
fn the_chart_keeps_tools_apart() {
    let mut claude = Log::new("a");
    claude.model = "same";
    claude.prompt(at(0, 0));
    claude.answer(at(0, 1), "msg_1", "tool_use");
    let mut codex = Session::default();
    let usage = json!({"input_tokens": 30, "output_tokens": 0});
    for row in [
        json!({"type": "turn_context", "payload": {"model": "same"}}),
        json!({"timestamp": at(0, 2).to_rfc3339(), "type": "event_msg", "payload": {
            "type": "token_count", "info": {"total_token_usage": usage, "last_token_usage": usage}}}),
    ] {
        codex.apply(row.to_string().as_bytes());
    }
    let live = summarize([&claude.session, &codex], at(0, 5));
    let chart: Vec<_> = live
        .chart
        .iter()
        .map(|s| (s.tool, s.model.as_deref(), s.minutes[29]))
        .collect();
    let same = Some("same");
    assert_eq!(chart, [(Tool::Claude, same, 110), (Tool::Codex, same, 30)]);
}

#[test]
fn answers_and_limits_are_handed_over() {
    let mut log = Log::new("a");
    let nothing = Answers::default;
    log.prompt(at(0, 0));
    assert_eq!(log.session.take_answers(), nothing());
    log.answer(at(3, 0), "msg_1", "tool_use");
    log.answer(at(3, 5), "msg_1", "tool_use");
    log.answer(at(14, 0), "msg_2", "end_turn");
    let mut known = nothing();
    known.add(at(3, 0));
    known.add(at(14, 0));
    assert_eq!(log.session.take_answers(), known);
    assert_eq!(log.session.take_answers(), nothing());

    // Only the five hours are known to end when this says so.
    let resets = at(90, 0).timestamp();
    let mut told = nothing();
    told.limit(resets);
    for (kind, known) in [
        (json!("five_hour"), told),
        (json!("seven_day"), nothing()),
        (Value::Null, nothing()),
    ] {
        log.prompt(at(20, 0));
        let limits = json!({"rateLimitType": kind, "status": "rejected", "resetsAt": resets});
        let code = "usage_limit_reached";
        assert!(log.error(at(20, 1), "stop_sequence", "rate_limit", code, limits));
        assert_eq!(log.session.take_answers(), known);
        assert_eq!(log.task(at(20, 2)).resets, Some(at(90, 0)));
    }
}

fn plan(steps: &[(&str, &str)]) -> Value {
    let item = |(text, status): &(&str, &str)| json!({"content": text, "status": status});
    json!({"items": steps.iter().map(item).collect::<Vec<_>>(), "scope": "first_task"})
}

#[test]
fn a_list_of_steps_is_followed_from_call_to_call() {
    let mut log = Log::born("a", at(0, 0), true);
    log.prompt(at(0, 0));
    assert_eq!(log.steps(at(0, 1)), "");
    let list = plan(&[
        ("look", "completed"),
        ("build", "in_progress"),
        ("test", "pending"),
        ("write", "pending"),
        ("show", "pending"),
    ]);
    log.plans(at(0, 2), list.clone());
    assert_eq!(log.steps(at(0, 3)), "daooo");
    let texts: Vec<_> = log
        .task(at(0, 3))
        .steps
        .into_iter()
        .map(|s| s.text)
        .collect();
    let words = ["look", "build", "test", "write", "show"];
    assert_eq!(texts, words.map(|word| Some(word.to_owned())));

    log.plans(at(1, 0), json!({"advance": true}));
    assert_eq!(log.steps(at(1, 1)), "ddaoo");
    log.plans(at(1, 2), json!({"done": [3], "start": 5}));
    assert_eq!(log.steps(at(1, 3)), "dddoa");
    // The one that was left out is next.
    log.plans(at(1, 4), json!({"advance": true}));
    assert_eq!(log.steps(at(1, 5)), "dddad");
    // Whatever makes no sense changes nothing.
    log.plans(at(1, 6), json!({"done": [0, 9, "x"], "start": -1}));
    assert_eq!(log.steps(at(1, 7)), "dddad");
    // Neither does a call that failed, or one that has not come back.
    log.did(at(1, 8), "mcp__ccd_turn__update_plan", list, Err("no"));
    log.calls(at(1, 9), "late", "mcp__ccd_turn__update_plan", plan(&[]));
    assert_eq!(log.steps(at(1, 10)), "dddad");
    log.result(at(1, 11), "late");
    assert_eq!(log.steps(at(1, 12)), "");

    // The end of the work ends the last step, but none that never began.
    log.plans(at(2, 0), plan(&[("a", "in_progress"), ("b", "pending")]));
    log.did(
        at(2, 1),
        "mcp__ccd_turn__wrap_up",
        json!({"recap": "x"}),
        Ok(""),
    );
    log.answer(at(2, 2), "msg_1", "end_turn");
    assert_eq!(log.steps(at(2, 3)), "do");
}

#[test]
fn steps_only_count_unless_their_words_are_wanted() {
    let secret = plan(&[("secret-5967", "in_progress"), ("secret-5967", "pending")]);
    for (names, text) in [(false, None), (true, Some("secret-5967"))] {
        let mut log = Log::born("a", at(0, 0), names);
        log.prompt(at(0, 0));
        log.plans(at(0, 1), secret.clone());
        let task = log.task(at(0, 2));
        assert_eq!(task.steps[1].text.as_deref(), text);
        let view = serde_json::to_string(&log.view(at(0, 2))).unwrap();
        assert_eq!(view.contains("secret-5967"), names);
        assert!(view.contains(r#""stage":"doing""#));
    }
}

#[test]
fn a_list_is_about_the_turn_that_keeps_it() {
    let mut log = Log::new("a");
    log.prompt(at(0, 0));
    log.plans(at(0, 1), plan(&[("a", "completed"), ("b", "in_progress")]));
    log.answer(at(0, 2), "msg_1", "end_turn");
    assert_eq!(log.steps(at(0, 3)), "da");
    // It was waiting for something of its own, so it is still at it.
    let note = "<task-notification>\n<task-id>b1</task-id>";
    log.user(at(1, 0), json!(note));
    assert_eq!(log.steps(at(1, 1)), "da");
    // So it is when another session writes, or when the program takes up what
    // was cut off.
    let message = json!({"role": "user", "content": "note"});
    let note = json!({"type": "user", "isMeta": true, "message": message});
    log.answer(at(1, 2), "msg_2", "end_turn");
    log.row(at(1, 10), note.clone());
    log.uses(at(1, 11), "1", "Bash");
    assert_eq!(log.steps(at(1, 12)), "da");
    // A command comes from the user, whatever the program adds to it.
    log.answer(at(1, 20), "msg_3", "end_turn");
    log.user(at(1, 30), json!("<command-name>/review</command-name>"));
    log.row(at(1, 31), note);
    log.uses(at(1, 32), "2", "Bash");
    assert_eq!(log.steps(at(1, 33)), "");
    // The user may want something else now.
    log.prompt(at(2, 0));
    assert_eq!(log.steps(at(2, 1)), "");
    log.plans(at(2, 2), json!({"advance": true}));
    assert_eq!(log.steps(at(2, 3)), "dd");
    log.prompt(at(3, 0));
    // Nothing is left of a list that is done.
    log.plans(at(3, 1), json!({"advance": true}));
    assert_eq!(log.steps(at(3, 2)), "");
}

#[test]
fn the_lists_of_the_command_line_are_read_as_well() {
    let mut log = Log::born("a", at(0, 0), true);
    log.prompt(at(0, 0));
    let todo = |content: &str, status: &str| json!({"content": content, "status": status});
    let todos = json!({"todos": [todo("a", "completed"), todo("b", "in_progress")]});
    log.did(at(0, 1), "TodoWrite", todos, Ok("Todos have been modified"));
    assert_eq!(log.steps(at(0, 2)), "da");

    let mut log = Log::born("b", at(0, 0), true);
    log.prompt(at(0, 0));
    for (n, subject) in [(1, "a"), (2, "b"), (3, "c")] {
        let input = json!({"subject": subject, "description": "x", "activeForm": "y"});
        let says = format!("Task #{n} created successfully: {subject}");
        log.did(at(0, n), "TaskCreate", input, Ok(&says));
    }
    let mut set = |second, id: &str, status: &str| {
        let input = json!({"taskId": id, "status": status});
        log.did(at(0, second), "TaskUpdate", input, Ok("Updated"));
        log.steps(at(0, second))
    };
    assert_eq!(set(4, "1", "completed"), "doo");
    assert_eq!(set(5, "3", "in_progress"), "doa");
    assert_eq!(set(6, "2", "deleted"), "da");
    assert_eq!(set(7, "9", "completed"), "da");
    let texts = log
        .task(at(0, 8))
        .steps
        .into_iter()
        .map(|s| s.text.unwrap());
    assert_eq!(texts.collect::<String>(), "ac");
}

#[test]
fn an_open_call_says_what_the_session_is_at() {
    let mut log = Log::new("a");
    let act = |log: &Log, now| {
        let act = log.task(now).act;
        act.map(|act| (act.action, act.since))
    };
    log.prompt(at(0, 0));
    assert_eq!(act(&log, at(0, 1)), None);
    log.uses(at(0, 2), "c1", "Bash");
    log.uses(at(0, 3), "c2", "Read");
    // The longest says it.
    assert_eq!(act(&log, at(0, 9)), Some((Action::Command, at(0, 2))));
    log.result(at(0, 10), "c1");
    assert_eq!(act(&log, at(0, 11)), Some((Action::Read, at(0, 3))));
    log.result(at(0, 12), "c2");
    assert_eq!(act(&log, at(0, 13)), None);
    for (name, action) in [
        ("PowerShell", Some(Action::Command)),
        ("Write", Some(Action::Edit)),
        ("WebFetch", Some(Action::Web)),
        ("Agent", Some(Action::Agent)),
        ("mcp__Claude_Browser__computer", Some(Action::Browser)),
        ("mcp__playwright__click", Some(Action::Browser)),
        ("mcp__docs__read", Some(Action::Other)),
        ("Skill", Some(Action::Other)),
        ("mcp__ccd_turn__wrap_up", None),
        ("TodoWrite", None),
    ] {
        log.uses(at(1, 0), name, name);
        assert_eq!(
            act(&log, at(1, 1)).map(|(action, _)| action),
            action,
            "{name}"
        );
        log.result(at(1, 2), name);
    }
    // A question is the user's turn, and nothing goes on after an interrupt.
    log.uses(at(2, 0), "c3", "AskUserQuestion");
    assert_eq!(act(&log, at(2, 1)), None);
    log.uses(at(2, 2), "c4", "Bash");
    log.user(at(2, 3), json!("[Request interrupted by user]"));
    assert_eq!(act(&log, at(2, 4)), None);
}

#[test]
fn changed_files_count_once_and_only_those_of_the_project() {
    let mut main = Log::new("a");
    let edit = |log: &mut Log, time, file: &str, says| {
        log.did(time, "Edit", json!({"file_path": file}), says);
    };
    main.prompt(at(0, 0));
    edit(&mut main, at(0, 1), r"D:\work\desk\src\a.ts", Ok(""));
    edit(&mut main, at(0, 2), "d:/Work/desk/src/A.ts", Ok(""));
    edit(
        &mut main,
        at(0, 3),
        r"D:\work\desk\src\b.ts",
        Err("not found"),
    );
    edit(&mut main, at(0, 4), r"D:\work\desktop\c.ts", Ok(""));
    edit(&mut main, at(0, 5), r"C:\Temp\d.ts", Ok(""));
    assert_eq!(main.task(at(0, 6)).changed, 1);
    let mut helper = Log::new("a/1");
    helper.prompt(at(1, 0));
    edit(&mut helper, at(1, 1), r"D:\work\desk\src\a.ts", Ok(""));
    edit(&mut helper, at(1, 2), r"D:\work\desk\src\e.ts", Ok(""));
    helper.answer(at(1, 3), "msg_h", "end_turn");
    let mut other = Log::new("b");
    other.prompt(at(1, 0));
    edit(&mut other, at(1, 1), r"D:\work\desk\src\f.ts", Ok(""));
    let changed = |main: &Log, now| {
        let live = summarize([&main.session, &helper.session, &other.session], now);
        let task = live
            .tasks
            .into_iter()
            .find(|t| t.id.as_deref() == Some("a"));
        task.unwrap().changed
    };
    assert_eq!(changed(&main, at(2, 0)), 2);
    // What a helper did still counts when it has long been done.
    main.uses(at(50, 0), "c", "Bash");
    assert_eq!(changed(&main, at(50, 1)), 2);
    main.prompt(at(60, 0));
    assert_eq!(changed(&main, at(60, 1)), 0);
}

#[test]
fn looking_back_finds_what_happened_and_what_it_took() {
    let mut old = Log::new("old");
    old.prompt(at(0, 0));
    old.answer(at(5, 0), "msg_1", "end_turn");
    let mut busy = Log::new("busy");
    busy.prompt(at(8, 0));
    busy.answer(at(9, 0), "msg_2", "tool_use");
    // From here on nobody is there.
    let (left, back) = (at(10, 0), at(100, 0));
    busy.plans(at(12, 0), plan(&[("a", "completed"), ("b", "in_progress")]));
    busy.answer(at(13, 0), "msg_3", "end_turn");
    let mut helper = Log::new("busy/1");
    helper.prompt(at(11, 0));
    helper.answer(at(12, 30), "msg_h", "end_turn");
    let mut asks = Log::new("asks");
    asks.prompt(at(20, 0));
    asks.uses(at(21, 0), "c", "AskUserQuestion");
    // It had been waiting before.
    let mut waits = Log::new("waits");
    waits.prompt(at(1, 0));
    waits.uses(at(2, 0), "c", "AskUserQuestion");
    waits.open(Doing::Asking, at(2, 0));
    let mut runs = Log::new("runs");
    runs.prompt(at(99, 0));
    let logs = [&old, &busy, &helper, &asks, &waits, &runs].map(|log| &log.session);

    let now = at(100, 5);
    let seen = past(logs, (left, back), now);
    assert_eq!((seen.from, seen.to), (left, back));
    let did: Vec<_> = seen
        .tasks
        .iter()
        .map(|did| {
            (
                did.task.id.as_deref().unwrap(),
                did.task.state,
                did.used.total,
            )
        })
        .collect();
    assert_eq!(
        did,
        [
            ("asks", State::Asking, 110),
            ("runs", State::Running, 0),
            // Two answers of its own and one of its helper.
            ("busy", State::Finished, 330),
        ]
    );
    assert_eq!(seen.used.total, 440);
    assert_eq!(seen.tasks[2].task.steps.len(), 2);
    // Without looking back it would have left the list by now.
    let live = summarize(logs, now);
    assert!(live.tasks.iter().all(|t| t.id.as_deref() != Some("busy")));
    // Nothing that comes later is a part of it.
    let mut more = Log::new("more");
    more.prompt(at(100, 1));
    more.answer(at(100, 2), "msg_9", "end_turn");
    let later = past([&more.session, &old.session], (left, back), now);
    assert_eq!((later.used.total, later.tasks.len()), (0, 0));
}
