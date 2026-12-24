use crate::notify::Notify;
use agentdesk_ledger::{
    Query, Status, Tool,
    alerts::{Alert, Alerts, News},
    live::{State as Doing, Task},
    query,
};
use agentdesk_scanner::{
    Cancel,
    live::{self, Monitor},
};
use chrono::{DateTime, Local, NaiveDate};
use serde::Serialize;
use serde_json::{Value, json};
use sources::Sources;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{State, ipc::Channel};

mod sources;

/// The folder that holds the logs of a tool.
type Root = (Tool, PathBuf);

/// A folder that is followed, and what was said about its sessions.
struct Watched {
    root: PathBuf,
    monitor: Monitor,
    alerts: Alerts,
}

impl Watched {
    fn follows(&self, (tool, root): &Root) -> bool {
        self.monitor.tool() == *tool && self.root == *root
    }
}

/// What the pages get to see.
#[derive(Serialize)]
struct Shot {
    #[serde(flatten)]
    view: live::View,
    /// Tools whose logs cannot be read right now. What was known stays in view.
    offline: Vec<Tool>,
    /// Those of the last moments.
    alerts: Vec<Alert>,
}

#[derive(Default)]
struct Latest {
    roots: Vec<Root>,
    result: Option<Result<Option<Shot>, String>>,
}

pub struct Desk {
    data: PathBuf,
    skip_scan: bool,
    sources: Arc<Mutex<Sources>>,
    task: Mutex<Option<Cancel>>,
    latest: Arc<Mutex<Latest>>,
}
impl Desk {
    /// A hidden island may have its WebView timers throttled. Wake it directly
    /// from the native monitor when there is something to show.
    pub fn busy(&self) -> bool {
        let latest = self.latest.lock().unwrap();
        let Some(Ok(Some(shot))) = &latest.result else {
            return false;
        };
        // Those that wait come with an alert. From then on it is up to the
        // page, which knows whether the user has been there already.
        let mut tasks = shot.view.live.tasks.iter();
        !shot.alerts.is_empty() || tasks.any(|t| t.state == Doing::Running)
    }

    /// By its id, or by its log if it has none, as in sessions.ts.
    pub fn task(&self, key: &str) -> Option<Task> {
        let latest = self.latest.lock().unwrap();
        let Some(Ok(Some(shot))) = &latest.result else {
            return None;
        };
        let mut tasks = shot.view.live.tasks.iter();
        let same = |t: &&Task| match (&t.id, &t.log) {
            (Some(id), _) => id == key,
            (None, Some(log)) => log.to_string_lossy() == key,
            _ => false,
        };
        tasks.find(same).cloned()
    }

    pub fn new(data: PathBuf, skip_scan: bool, notify: Arc<Notify>) -> io::Result<Self> {
        let desk = Self {
            data,
            skip_scan,
            sources: Arc::default(),
            task: Mutex::default(),
            latest: Arc::default(),
        };
        // WebView timers can be suspended while the main window is hidden.
        let connected = Arc::downgrade(&desk.sources);
        let latest = desk.latest.clone();
        std::thread::Builder::new()
            .name("live".into())
            .spawn(move || {
                let mut watched = Vec::new();
                while let Some(sources) = connected.upgrade() {
                    let roots = roots(&sources.lock().unwrap());
                    let look = watch(&mut watched, &roots, notify.names(), Local::now());
                    let result = match look {
                        Ok(Some((shot, news))) => {
                            notify.tell(news);
                            Ok(Some(shot))
                        }
                        Ok(None) => Ok(None),
                        Err(e) => Err(e.to_string()),
                    };
                    *latest.lock().unwrap() = Latest {
                        roots,
                        result: Some(result),
                    };
                    std::thread::sleep(Duration::from_secs(1));
                }
            })?;
        Ok(desk)
    }
}

fn roots(sources: &Sources) -> Vec<Root> {
    sources.iter().map(|s| (s.tool, s.root.clone())).collect()
}

#[derive(serde::Deserialize)]
pub struct View {
    /// Of one tool only, or of all.
    tool: Option<Tool>,
    range: Query,
    day: Option<NaiveDate>,
    status: String,
    page: usize,
    section: String,
}

fn summarize(sources: &Sources, mut view: View, data: &Path) -> Result<Value, String> {
    let read = |range: Query| {
        let chosen = sources
            .iter()
            .filter(|s| view.tool.is_none_or(|tool| s.tool == tool));
        query(chosen.map(|s| &s.ledger), range).map_err(|e| e.to_string())
    };
    let mut report = read(view.range.clone())?;
    let trend = std::mem::take(&mut report.daily);
    if let Some(day) = view.day {
        view.range.start = Some(day);
        view.range.end = Some(day);
        report = read(view.range)?;
    }
    let files = report.sources.len();
    let mut events = std::mem::take(&mut report.events);
    let mut logs = std::mem::take(&mut report.sources);
    events.retain(|e| match view.status.as_str() {
        "review" => e.status == Status::Review,
        "included" => e.status == Status::Included,
        "excluded" => e.status == Status::Excluded,
        "undated" => e.day.is_none(),
        _ => true,
    });
    let offset = view.page.saturating_mul(10);
    let count = if view.section == "files" {
        if view.status == "duplicate" {
            logs.retain(|s| s.duplicate_of.is_some());
        }
        let n = logs.len();
        report.sources = logs.into_iter().skip(offset).take(10).collect();
        n
    } else {
        let n = events.len();
        if view.section == "events" {
            events.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
            report.events = events.into_iter().skip(offset).take(10).collect();
        }
        n
    };
    let connected: Vec<_> = sources
        .iter()
        .map(|s| {
            json!({"tool": s.tool, "files": s.ledger.files(),
                "scanned_at": s.ledger.scanned_at(), "cache": s.cache})
        })
        .collect();
    Ok(
        json!({"report":report,"connected":connected,"files":files,"count":count,"trend":trend,
        "data":data,"today":Local::now().date_naive(),"zone":Local::now().offset().to_string()}),
    )
}

#[tauri::command]
pub async fn dashboard(state: State<'_, Desk>, view: View) -> Result<Value, String> {
    let sources = state.sources.lock().unwrap().clone();
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || summarize(&sources, view, &data))
        .await
        .map_err(|e| e.to_string())?
}

/// Follow the connected folders. Nothing is watched while there is none. Only
/// if no folder can be read at all is that an error.
fn watch(
    watched: &mut Vec<Watched>,
    roots: &[Root],
    names: bool,
    now: DateTime<Local>,
) -> io::Result<Option<(Shot, News)>> {
    watched.retain(|w| roots.iter().any(|root| w.follows(root)));
    let mut offline = Vec::new();
    let mut problem = None;
    for root in roots {
        let known = watched.iter().position(|w| w.follows(root));
        let looked = match known.map(|i| &mut watched[i]) {
            Some(same) => Ok(same),
            None => Monitor::open(&root.1, root.0).map(|monitor| {
                watched.push_mut(Watched {
                    root: root.1.clone(),
                    monitor,
                    alerts: Alerts::default(),
                })
            }),
        };
        let polled = looked.and_then(|w| {
            w.monitor.show_names(names);
            w.monitor.poll(now)
        });
        if let Err(e) = polled {
            offline.push(root.0);
            problem = Some(e);
        }
    }
    if offline.len() == roots.len() {
        return problem.map_or(Ok(None), Err);
    }
    let monitors: Vec<_> = watched.iter().map(|w| &w.monitor).collect();
    let view = live::view(&monitors, now);
    let mut news = News::default();
    for w in watched.iter_mut() {
        let tool = w.monitor.tool();
        if offline.contains(&tool) {
            continue;
        }
        // Each on its own, because the first look at a folder is no news.
        let tasks = view.live.tasks.iter().filter(|t| t.tool == tool);
        let quota = view.quota.as_ref().filter(|_| tool == Tool::Codex);
        let more = w.alerts.look(tasks, quota, now);
        news.alerts.extend(more.alerts);
        news.settled.extend(more.settled);
    }
    let recent = watched.iter().flat_map(|w| w.alerts.recent());
    let mut alerts: Vec<_> = recent.cloned().collect();
    alerts.sort_by_key(|a| a.at);
    let shot = Shot {
        view,
        offline,
        alerts,
    };
    Ok(Some((shot, news)))
}

#[tauri::command]
pub async fn live(state: State<'_, Desk>) -> Result<Value, String> {
    let roots = roots(&state.sources.lock().unwrap());
    let latest = state.latest.lock().unwrap();
    // It can be about folders that are not connected any more.
    if !roots.iter().any(|root| latest.roots.contains(root)) {
        return Ok(Value::Null);
    }
    match &latest.result {
        Some(Ok(Some(shot))) => serde_json::to_value(shot).map_err(|e| e.to_string()),
        Some(Err(e)) => Err(e.clone()),
        _ => Ok(Value::Null),
    }
}

#[tauri::command]
pub fn cancel(state: State<'_, Desk>) {
    if let Some(c) = state.task.lock().unwrap().as_ref() {
        c.cancel();
    }
}

/// Returns whether the sources changed, and what went wrong with one of them.
#[tauri::command]
pub async fn update_source(
    state: State<'_, Desk>,
    action: String,
    progress: Channel<(Tool, usize, usize)>,
) -> Result<(bool, Option<String>), String> {
    let cancel = Cancel::default();
    let connected = {
        let mut task = state.task.lock().unwrap();
        if task.is_some() {
            return Err("正在处理上一次操作".into());
        }
        let mut connected = state.sources.lock().unwrap();
        if action == "startup" {
            // A WebView reload can keep the previous Rust state alive.
            connected.clear();
            if state.skip_scan {
                return Ok((false, None));
            }
        }
        *task = Some(cancel.clone());
        connected.clone()
    };
    let data = state.data.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let (find, pick) = (sources::usual_folders, crate::picker::pick);
        let progress = |tool, done, all| drop(progress.send((tool, done, all)));
        sources::change(&action, &connected, &data, &cancel, find, pick, progress)
    })
    .await;
    let mut active = state.task.lock().unwrap();
    *active = None;
    let (next, problem) = result.map_err(|e| e.to_string())??;
    let changed = next.is_some();
    if let Some(next) = next {
        *state.sources.lock().unwrap() = next;
    }
    Ok((changed, problem))
}

#[cfg(test)]
mod trial;

#[cfg(test)]
mod tests {
    use super::{sources::Source, *};
    use agentdesk_ledger::alerts::About;
    use agentdesk_scanner::{Mode, Request};

    /// What a scan of a folder finds.
    fn source(tool: Tool, root: &Path, synthetic: bool) -> Arc<Source> {
        let data = tempfile::tempdir().unwrap();
        let request = Request {
            tool,
            roots: vec![root.to_owned()],
            data_dir: data.path().to_owned(),
            synthetic,
            mode: Mode::Refresh,
        };
        let outcome = request.run(&Cancel::default(), |_| {}).unwrap();
        Arc::new(Source {
            tool,
            root: root.to_owned(),
            ledger: outcome.ledger,
            cache: outcome.info,
        })
    }

    #[test]
    fn background_monitor_reads_new_logs_without_webview_requests() {
        let base = tempfile::tempdir().unwrap();
        let notify = Notify::load(base.path(), true);
        let desk = Desk::new(base.path().join("data"), true, notify.clone()).unwrap();
        let root = base.path().join("sessions");
        std::fs::create_dir(&root).unwrap();
        let row = |kind: &str, payload: Value| {
            let now = Local::now().to_rfc3339();
            json!({"timestamp": now, "type": kind, "payload": payload}).to_string() + "\n"
        };
        let question = json!({"type": "function_call", "name": "request_user_input",
            "call_id": "c", "arguments": "{}"});
        let old = [
            row("session_meta", json!({"id": "old"})),
            row(
                "event_msg",
                json!({"type": "task_started", "turn_id": "old"}),
            ),
            row("response_item", question.clone()),
        ];
        std::fs::write(root.join("old.jsonl"), old.concat()).unwrap();
        *desk.sources.lock().unwrap() = vec![source(Tool::Codex, &root, false)];
        let wait_for = |what: &str, seen: &dyn Fn(&Shot) -> bool| {
            let start = std::time::Instant::now();
            loop {
                if let Some(Ok(Some(shot))) = &desk.latest.lock().unwrap().result
                    && seen(shot)
                {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5), "expected {what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait_for("an old question", &|shot| {
            shot.view
                .live
                .tasks
                .iter()
                .any(|t| t.state == Doing::Asking)
        });
        // Only the page knows whether the user has been there already.
        assert!(!desk.busy());
        let usage = json!({"input_tokens": 42, "output_tokens": 0});
        let log = root.join("new.jsonl");
        let started = [
            row("session_meta", json!({"id": "a"})),
            row(
                "event_msg",
                json!({"type": "task_started", "turn_id": "test"}),
            ),
            row(
                "event_msg",
                json!({"type": "token_count", "info": {
                "total_token_usage": usage, "last_token_usage": usage}}),
            ),
        ];
        std::fs::write(&log, started.concat()).unwrap();
        wait_for("42 tokens", &|shot| shot.view.live.today.total == 42);
        assert!(desk.busy());

        // A question reaches the pages and the notifier, once.
        let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        std::io::Write::write_all(&mut file, row("response_item", question).as_bytes()).unwrap();
        wait_for("an alert", &|shot| shot.alerts.len() == 1);
        std::thread::sleep(Duration::from_millis(1200));
        let told: Vec<_> = notify.take_inbox().unwrap().try_iter().collect();
        let alerts: Vec<_> = told.iter().flat_map(|n| &n.alerts).collect();
        assert_eq!(alerts.len(), 1);
        assert!(matches!(&alerts[0].about, About::Task(t) if t.id.as_deref() == Some("a")));
        assert!(desk.busy(), "a hidden island has to wake up for it");
    }

    #[test]
    fn live_view_follows_the_connected_folders() {
        let base = tempfile::tempdir().unwrap();
        let now = Local::now();
        let folder = |name: &str, row: Value| {
            let dir = base.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let mut row = row;
            row["timestamp"] = now.to_rfc3339().into();
            std::fs::write(dir.join("a.jsonl"), format!("{row}\n")).unwrap();
            dir
        };
        let codex = |name, tokens| {
            let usage = json!({"input_tokens": tokens, "output_tokens": 0});
            let info = json!({"total_token_usage": usage, "last_token_usage": usage});
            let payload = json!({"type": "token_count", "info": info});
            let row = json!({"type": "event_msg", "payload": payload});
            (Tool::Codex, folder(name, row))
        };
        let (a, b) = (codex("a", 100), codex("b", 7));
        let usage = json!({"input_tokens": 40, "output_tokens": 0});
        let message = json!({"id": "msg_1", "model": "m", "content": [], "usage": usage});
        let row = json!({"type": "assistant", "sessionId": "a", "message": message});
        let claude = (Tool::Claude, folder("claude", row));
        let gone = (Tool::Codex, base.path().join("gone"));

        let mut watched = Vec::new();
        let mut look = |roots: &[&Root]| {
            let roots: Vec<Root> = roots.iter().copied().cloned().collect();
            let look = watch(&mut watched, &roots, false, now).ok()?;
            Some(look.map(|(shot, _)| (shot.view.live.today.total, shot.offline)))
        };
        let sees = |tokens, offline: &[Tool]| Some(Some((tokens, offline.to_vec())));
        assert_eq!(look(&[]), Some(None));
        assert_eq!(look(&[&a]), sees(100, &[]));
        assert_eq!(look(&[&b]), sees(7, &[]));
        assert_eq!(look(&[&b, &claude]), sees(47, &[]));
        assert_eq!(look(&[&gone, &claude]), sees(40, &[Tool::Codex]));
        assert_eq!(look(&[&gone]), None);
        assert_eq!(look(&[&a, &claude]), sees(140, &[]));
        // What was known stays in view while a folder is away.
        let away = base.path().join("away");
        std::fs::rename(&claude.1, &away).unwrap();
        assert_eq!(look(&[&a, &claude]), sees(140, &[Tool::Claude]));
        assert_eq!(look(&[&claude]), None);
        std::fs::rename(&away, &claude.1).unwrap();
        assert_eq!(look(&[&a, &claude]), sees(140, &[]));
        assert_eq!(look(&[]), Some(None));
    }

    #[test]
    fn the_first_look_at_a_folder_is_no_news() {
        let base = tempfile::tempdir().unwrap();
        let now = Local::now();
        let log = |tool: Tool, id: &str, rows: &[(i64, Value)]| {
            let dir = base.path().join(tool.code());
            std::fs::create_dir_all(&dir).unwrap();
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("{id}.jsonl")))
                .unwrap();
            for (minutes, row) in rows {
                let mut row = row.clone();
                let time = now - chrono::TimeDelta::minutes(*minutes);
                row["timestamp"] = time.to_rfc3339().into();
                std::io::Write::write_all(&mut file, format!("{row}\n").as_bytes()).unwrap();
            }
            (tool, dir)
        };
        let codex = |kind: &str| {
            let payload = json!({"type": kind, "turn_id": "t"});
            json!({"type": "event_msg", "payload": payload})
        };
        let name = json!({"type": "session_meta", "payload": {"id": "codex"}});
        let ended = [(9, codex("task_started")), (1, codex("task_complete"))];
        let codex = log(Tool::Codex, "a", &[(9, name)]);
        log(Tool::Codex, "a", &ended);
        let prompt = json!({"type": "user", "message": {"content": "go"}});
        let answer = |id: &str| {
            let message = json!({"id": id, "model": "m", "content": [], "stop_reason": "end_turn"});
            json!({"type": "assistant", "message": message})
        };
        let turn = |id| [(9, prompt.clone()), (1, answer(id))];
        let claude = log(Tool::Claude, "claude", &turn("msg_1"));

        let mut watched = Vec::new();
        let mut look = |roots: &[&Root]| {
            let roots: Vec<Root> = roots.iter().copied().cloned().collect();
            let (shot, news) = watch(&mut watched, &roots, false, now).unwrap().unwrap();
            assert_eq!(shot.alerts.len(), news.alerts.len());
            let mut told: Vec<_> = news
                .alerts
                .into_iter()
                .map(|a| match a.about {
                    About::Task(task) => task.id.unwrap(),
                    About::Quota(_) => "quota".into(),
                })
                .collect();
            told.sort();
            told
        };
        let none: [&str; 0] = [];
        assert_eq!(look(&[&codex]), none);
        assert_eq!(look(&[&codex, &claude]), none);
        log(
            Tool::Codex,
            "a",
            &[(8, ended[0].1.clone()), (0, ended[1].1.clone())],
        );
        log(
            Tool::Claude,
            "claude",
            &[(8, prompt.clone()), (0, answer("msg_2"))],
        );
        assert_eq!(look(&[&codex, &claude]), ["claude", "codex"]);
    }

    #[test]
    fn drilldown_and_pagination() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/dashboard");
        let sample = vec![source(Tool::Codex, &fixtures, true)];
        let view = || View {
            tool: None,
            range: Query::default(),
            day: None,
            status: "all".into(),
            page: 0,
            section: "events".into(),
        };
        let get = |v| summarize(&sample, v, Path::new("data")).unwrap();
        let r = get(view());
        assert_eq!(r["report"]["confirmed"]["total"], 1088049);
        assert_eq!(r["report"]["events"].as_array().unwrap().len(), 10);
        assert_eq!(r["count"], 50);
        let peak = get(View {
            day: Some("2026-12-14".parse().unwrap()),
            ..view()
        });
        assert_eq!(peak["report"]["confirmed"]["total"], 292065);
        assert_eq!(peak["trend"].as_array().unwrap().len(), 7);
        assert_eq!(
            get(View {
                status: "duplicate".into(),
                section: "files".into(),
                ..view()
            })["count"],
            1
        );
        assert_eq!(
            get(View {
                status: "review".into(),
                ..view()
            })["count"],
            1
        );
    }

    #[test]
    fn each_tool_can_be_looked_at_alone() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures");
        let both = vec![
            source(Tool::Codex, &fixtures.join("minimal"), false),
            source(Tool::Claude, &fixtures.join("claude"), false),
        ];
        let get = |sources: &Sources, tool| {
            let view = View {
                tool,
                range: Query::default(),
                day: None,
                status: "all".into(),
                page: 0,
                section: "files".into(),
            };
            summarize(sources, view, Path::new("data")).unwrap()
        };
        let total = |r: &Value| r["report"]["confirmed"]["total"].as_u64().unwrap();
        let (all, codex, claude) = (
            get(&both, None),
            get(&both, Some(Tool::Codex)),
            get(&both, Some(Tool::Claude)),
        );
        assert_eq!(total(&claude), 985);
        assert_eq!(total(&all), total(&codex) + total(&claude));
        assert_eq!(claude["files"], 3);
        assert_eq!(
            all["files"].as_u64(),
            codex["files"].as_u64().map(|n| n + 3)
        );
        let names = |r: &Value| {
            let tools = r["report"]["tools"].as_array().unwrap();
            tools.iter().map(|t| t["name"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&all), ["codex", "claude"]);
        assert_eq!(names(&claude), ["claude"]);
        // What is connected does not depend on what is looked at.
        assert_eq!(codex["connected"], all["connected"]);
        assert_eq!(all["connected"][1]["tool"], "claude");
        assert_eq!(all["connected"][1]["files"], 3);
        assert!(all["connected"][1]["scanned_at"].is_string());
        let none = get(&Vec::new(), None);
        assert_eq!(
            (total(&none), none["connected"].as_array().unwrap().len()),
            (0, 0)
        );
    }
}
