use crate::{away::Watch, notify::Notify};
use agentdesk_ledger::{
    Query, Status, Tool,
    alerts::{Alert, Alerts, News},
    live::{Past, State as Doing, Task},
    query,
};
use agentdesk_scanner::{
    Cancel,
    live::{self, Monitor, Plan},
};
use chrono::{DateTime, Local, NaiveDate, TimeDelta};
use serde::Serialize;
use serde_json::{Value, json};
use sources::Sources;
use std::{
    cmp::Reverse,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::Thread,
    time::Duration,
};
use tauri::{AppHandle, Manager, State, ipc::Channel};

mod sources;

/// How far back sessions can be looked up. Codex compresses a log that nothing
/// was added to for this long, and no subscription window is longer.
const WEEK: TimeDelta = TimeDelta::days(7);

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
    /// Tools whose app is on this computer, but not open.
    closed: Vec<Tool>,
    /// Those of the last moments.
    alerts: Vec<Alert>,
    /// What happened while nobody was there, if somebody has just come back.
    away: Option<Past>,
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
    /// Those that know the sessions of the last week. Empty until somebody asks.
    week: Mutex<Vec<Watched>>,
    /// What they said when they were asked last.
    known: Mutex<Vec<Task>>,
    /// Looks at the logs once a second, or as soon as it is woken.
    monitor: Option<Thread>,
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
        let back = shot.away.as_ref().map(|away| Local::now() - away.to);
        !shot.alerts.is_empty()
            || back.is_some_and(|since| since < TimeDelta::seconds(20))
            || tasks.any(|t| t.state == Doing::Running)
    }

    /// By its id, or by its log if it has none, as in sessions.ts.
    pub fn task(&self, key: &str) -> Option<Task> {
        let same = |t: &&Task| match (&t.id, &t.log) {
            (Some(id), _) => id == key,
            (None, Some(log)) => log.to_string_lossy() == key,
            _ => false,
        };
        let latest = self.latest.lock().unwrap();
        let shot = match &latest.result {
            Some(Ok(Some(shot))) => Some(shot),
            _ => None,
        };
        let now = shot.iter().flat_map(|shot| &shot.view.live.tasks);
        let away = shot.iter().flat_map(|shot| &shot.away);
        let away = away.flat_map(|away| &away.tasks).map(|did| &did.task);
        let known = self.known.lock().unwrap();
        now.chain(away).chain(known.iter()).find(same).cloned()
    }

    /// Every session of the last week, the latest first. The first time it
    /// reads all their logs, later on only what was added.
    pub fn week(&self, names: bool, now: DateTime<Local>) -> Result<Vec<Task>, String> {
        let roots = roots(&self.sources.lock().unwrap());
        let mut watched = self.week.lock().unwrap();
        let tasks = last_week(&mut watched, &roots, names, now).map_err(|e| e.to_string())?;
        self.known.lock().unwrap().clone_from(&tasks);
        Ok(tasks)
    }

    pub fn new(data: PathBuf, skip_scan: bool, notify: Arc<Notify>) -> io::Result<Self> {
        let mut desk = Self {
            data,
            skip_scan,
            sources: Arc::default(),
            task: Mutex::default(),
            latest: Arc::default(),
            week: Mutex::default(),
            known: Mutex::default(),
            monitor: None,
        };
        // WebView timers can be suspended while the main window is hidden.
        let connected = Arc::downgrade(&desk.sources);
        let latest = desk.latest.clone();
        let monitor = std::thread::Builder::new()
            .name("live".into())
            .spawn(move || {
                let mut watched = Vec::new();
                let mut away = Watch::default();
                let mut seen = Sources::new();
                while let Some(connected) = connected.upgrade() {
                    let sources = connected.lock().unwrap().clone();
                    let roots = roots(&sources);
                    let open = |root: &Root| open(&sources, root, sources::plan_files);
                    let now = Local::now();
                    away.look(notify.input(now), notify.away());
                    learn(&mut watched, &seen, &sources);
                    seen.clone_from(&sources);
                    let look = watch(&mut watched, &roots, open, notify.names(), &away, now);
                    drop(sources);
                    let result = match look {
                        Ok(Some((mut shot, news))) => {
                            notify.tell(news);
                            shot.closed = notify.closed();
                            Ok(Some(shot))
                        }
                        Ok(None) => Ok(None),
                        Err(e) => Err(e.to_string()),
                    };
                    *latest.lock().unwrap() = Latest {
                        roots,
                        result: Some(result),
                    };
                    std::thread::park_timeout(Duration::from_secs(1));
                }
            })?;
        desk.monitor = Some(monitor.thread().clone());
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

/// Start to follow a folder. The quota of Claude is in a file in one of `places`.
fn open(
    sources: &Sources,
    (tool, root): &Root,
    places: impl Fn() -> Vec<PathBuf> + Send + 'static,
) -> io::Result<Monitor> {
    let monitor = Monitor::open(root, *tool)?;
    if *tool != Tool::Claude {
        return Ok(monitor);
    }
    // When it resets can depend on answers that are too old for the monitor.
    let known = sources.iter().find(|s| s.tool == *tool);
    let answers = known.map(|s| s.ledger.answers()).unwrap_or_default();
    Ok(monitor.with_plan(Plan::new(places, answers)))
}

/// Tell those that are watched already what a newer scan has found.
fn learn(watched: &mut [Watched], old: &Sources, new: &Sources) {
    let newer = new
        .iter()
        .filter(|s| !old.iter().any(|o| Arc::ptr_eq(o, s)));
    // Only the quota of Claude goes by the ledger.
    for source in newer.filter(|s| s.tool == Tool::Claude) {
        let root = (source.tool, source.root.clone());
        for w in watched.iter_mut().filter(|w| w.follows(&root)) {
            w.monitor.learn(source.ledger.answers());
        }
    }
}

/// Keep up with the connected folders. Returns the tools whose logs cannot be
/// read. Only if that goes for all of them is it an error.
fn follow(
    watched: &mut Vec<Watched>,
    roots: &[Root],
    open: impl Fn(&Root) -> io::Result<Monitor>,
    look: impl Fn(&mut Monitor) -> io::Result<()>,
) -> io::Result<Vec<Tool>> {
    watched.retain(|w| roots.iter().any(|root| w.follows(root)));
    let mut offline = Vec::new();
    let mut problem = None;
    for root in roots {
        let known = watched.iter().position(|w| w.follows(root));
        let looked = match known.map(|i| &mut watched[i]) {
            Some(same) => Ok(same),
            None => open(root).map(|monitor| {
                watched.push_mut(Watched {
                    root: root.1.clone(),
                    monitor,
                    alerts: Alerts::default(),
                })
            }),
        };
        if let Err(e) = looked.and_then(|w| look(&mut w.monitor)) {
            offline.push(root.0);
            problem = Some(e);
        }
    }
    match problem {
        Some(e) if offline.len() == roots.len() => Err(e),
        _ => Ok(offline),
    }
}

/// Every session of the last week, the latest first.
fn last_week(
    watched: &mut Vec<Watched>,
    roots: &[Root],
    names: bool,
    now: DateTime<Local>,
) -> io::Result<Vec<Task>> {
    let from = now - WEEK;
    let open = |(tool, root): &Root| Monitor::open(root, *tool);
    follow(watched, roots, open, |monitor| {
        monitor.show_names(names);
        monitor.remember(Some(from));
        monitor.catch_up(now)
    })?;
    let monitors: Vec<_> = watched.iter().map(|w| &w.monitor).collect();
    let past = live::away(&monitors, (from, now), now).tasks.into_iter();
    // A helper that is left alone leads nowhere.
    let tasks = past.map(|did| did.task).filter(|t| t.id.is_some());
    let mut tasks: Vec<_> = tasks.collect();
    tasks.sort_by_key(|t| Reverse(t.since));
    Ok(tasks)
}

/// What the pages see of the connected folders, and what is new. Nothing while
/// there is none.
fn watch(
    watched: &mut Vec<Watched>,
    roots: &[Root],
    open: impl Fn(&Root) -> io::Result<Monitor>,
    names: bool,
    away: &Watch,
    now: DateTime<Local>,
) -> io::Result<Option<(Shot, News)>> {
    let offline = follow(watched, roots, open, |monitor| {
        monitor.show_names(names);
        monitor.remember(away.left(now));
        monitor.poll(now)
    })?;
    if roots.is_empty() {
        return Ok(None);
    }
    let monitors: Vec<_> = watched.iter().map(|w| &w.monitor).collect();
    let view = live::view(&monitors, now);
    let past = away.over(now).map(|span| live::away(&monitors, span, now));
    let mut news = News::default();
    for w in watched.iter_mut() {
        let tool = w.monitor.tool();
        if offline.contains(&tool) {
            continue;
        }
        // Each on its own, because the first look at a folder is no news.
        let tasks = view.live.tasks.iter().filter(|t| t.tool == tool);
        let quota = view.quotas.iter().find(|q| q.tool == tool);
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
        closed: Vec::new(),
        alerts,
        away: past.filter(|past| !past.tasks.is_empty()),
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

/// The sessions of the last week, for whoever looks for one of them.
#[derive(Serialize)]
pub struct Week {
    /// Whether the user wants to see what they are called.
    names: bool,
    tasks: Vec<Task>,
}

#[tauri::command]
pub async fn week(app: AppHandle) -> Result<Week, String> {
    let read = move || {
        let names = app.state::<Arc<Notify>>().names();
        let tasks = app.state::<Desk>().week(names, Local::now())?;
        Ok(Week { names, tasks })
    };
    let read = tauri::async_runtime::spawn_blocking(read);
    read.await.map_err(|e| e.to_string())?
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
        // The two steps of a start: what the last scan found, then a new scan.
        if action == "recall" {
            // A WebView reload can keep the previous Rust state alive.
            connected.clear();
        }
        if state.skip_scan && matches!(action.as_str(), "recall" | "startup") {
            return Ok((false, None));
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
        // Whoever has just connected them waits for the first look.
        state.monitor.iter().for_each(Thread::unpark);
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

    /// Without a quota that is kept elsewhere.
    fn plain(root: &Root) -> io::Result<Monitor> {
        Monitor::open(&root.1, root.0)
    }

    /// What the desktop app of Claude writes down for five hours.
    fn used(file: &Path, time: DateTime<Local>, percent: u64) {
        let row = json!({"t": time.timestamp_millis(), "org": "o", "u": {"fh": percent}});
        let text = json!({"version": 2, "samples": [row]}).to_string();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn both_quotas_are_watched_and_warn_apart() {
        let base = tempfile::tempdir().unwrap();
        let now = Local::now();
        let roots = [Tool::Codex, Tool::Claude].map(|tool| {
            let dir = base.path().join(tool.code());
            std::fs::create_dir(&dir).unwrap();
            (tool, dir)
        });
        let codex = |percent: f64| {
            let time = now.to_rfc3339();
            let resets = now.timestamp() + 7200;
            let window =
                json!({"window_minutes": 300, "used_percent": percent, "resets_at": resets});
            let limits = json!({"limit_id": "codex", "primary": window, "secondary": null});
            let rows = [
                json!({"timestamp": time, "type": "session_meta",
                    "payload": {"id": "a", "model_provider": "openai"}}),
                json!({"timestamp": time, "type": "event_msg",
                    "payload": {"type": "token_count", "info": null, "rate_limits": limits}}),
            ];
            let mut log = std::fs::OpenOptions::new();
            let log = log.create(true).append(true);
            let mut log = log.open(roots[0].1.join("a.jsonl")).unwrap();
            let rows = rows.map(|row| format!("{row}\n")).concat();
            std::io::Write::write_all(&mut log, rows.as_bytes()).unwrap();
        };
        let file = base.path().join("usage.json");
        let sources = Sources::new();
        let mut watched = Vec::new();
        let mut look = || {
            let open = |root: &Root| {
                let places = vec![file.clone()];
                open(&sources, root, move || places.clone())
            };
            let look = watch(&mut watched, &roots, open, false, &Watch::default(), now);
            let (shot, news) = look.unwrap().unwrap();
            let quotas = shot.view.quotas.iter();
            let left: Vec<_> = quotas.map(|q| (q.tool, q.windows[0].left)).collect();
            let told = news.alerts.iter().map(|alert| match &alert.about {
                About::Quota(low) => (low.tool, low.window.left),
                About::Task(_) => panic!("nothing runs"),
            });
            (left, told.collect::<Vec<_>>())
        };
        let (codex_has, claude_has) = (
            |left| (Tool::Codex, Some(left)),
            |left| (Tool::Claude, Some(left)),
        );
        codex(90.0);
        used(&file, now, 40);
        // It was like that before.
        let first = vec![codex_has(10.0), claude_has(60.0)];
        assert_eq!(look(), (first, vec![]));
        used(&file, now, 82);
        let second = vec![codex_has(10.0), claude_has(18.0)];
        assert_eq!(look(), (second.clone(), vec![claude_has(18.0)]));
        assert_eq!(look(), (second, vec![]));
        codex(96.0);
        let third = vec![codex_has(4.0), claude_has(18.0)];
        assert_eq!(look(), (third, vec![codex_has(4.0)]));
    }

    #[test]
    fn a_window_from_before_midnight_is_known_from_the_ledger() {
        use chrono::TimeZone;
        let base = tempfile::tempdir().unwrap();
        let at = |day, hour, minute| {
            let time = Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
            time.unwrap()
        };
        let dir = base.path().join("projects");
        std::fs::create_dir(&dir).unwrap();
        let answer = |id: &str, time: DateTime<Local>| {
            let usage = json!({"input_tokens": 40, "output_tokens": 0});
            let message = json!({"id": id, "model": "m", "content": [], "usage": usage});
            let time = time.to_rfc3339();
            json!({"type": "assistant", "sessionId": "a", "timestamp": time, "message": message})
        };
        let rows = [
            answer("msg_1", at(14, 10, 0)),
            answer("msg_2", at(14, 20, 43)),
        ];
        let text = rows.map(|row| format!("{row}\n")).concat();
        std::fs::write(dir.join("a.jsonl"), text).unwrap();
        let file = base.path().join("usage.json");
        used(&file, at(15, 0, 20), 40);
        let known = vec![source(Tool::Claude, &dir, false)];
        let resets = |sources: &Sources| {
            let (root, file) = ((Tool::Claude, dir.clone()), file.clone());
            let mut monitor = open(sources, &root, move || vec![file.clone()]).unwrap();
            monitor.poll(at(15, 0, 30)).unwrap();
            let view = monitor.view(at(15, 0, 30));
            assert_eq!(view.live.today.total, 0);
            view.quotas[0].windows[0].resets
        };
        assert_eq!(resets(&known), Some(at(15, 1, 40)));
        assert_eq!(resets(&Sources::new()), None);
    }

    #[test]
    fn answers_from_a_later_scan_reach_the_monitor() {
        use chrono::TimeZone;
        let base = tempfile::tempdir().unwrap();
        let at = |day, hour, minute| {
            let time = Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
            time.unwrap()
        };
        let dir = base.path().join("projects");
        std::fs::create_dir(&dir).unwrap();
        let answer = |name: &str, time: DateTime<Local>| {
            let usage = json!({"input_tokens": 40, "output_tokens": 0});
            let message = json!({"id": name, "model": "m", "content": [], "usage": usage});
            let row = json!({"type": "assistant", "sessionId": name,
                "timestamp": time.to_rfc3339(), "message": message});
            std::fs::write(dir.join(format!("{name}.jsonl")), format!("{row}\n")).unwrap();
        };
        let file = base.path().join("usage.json");
        used(&file, at(15, 0, 20), 82);
        answer("a", at(14, 10, 0));
        let old = vec![source(Tool::Claude, &dir, false)];
        // Written after the last scan, and too old for the monitor by now.
        answer("b", at(14, 20, 43));
        let new = vec![source(Tool::Claude, &dir, false)];

        let roots = [(Tool::Claude, dir.clone())];
        let now = at(15, 0, 30);
        let mut watched = Vec::new();
        let look = |watched: &mut Vec<Watched>, sources: &Sources| {
            let open = |root: &Root| {
                let file = file.clone();
                open(sources, root, move || vec![file.clone()])
            };
            let look = watch(watched, &roots, open, false, &Watch::default(), now);
            let (shot, news) = look.unwrap().unwrap();
            assert!(news.alerts.is_empty());
            shot.view.quotas[0].windows[0].resets
        };
        assert_eq!(look(&mut watched, &old), None);
        learn(&mut watched, &old, &old);
        assert_eq!(look(&mut watched, &old), None);
        learn(&mut watched, &old, &new);
        assert_eq!(look(&mut watched, &new), Some(at(15, 1, 40)));
        assert_eq!(look(&mut Vec::new(), &new), Some(at(15, 1, 40)));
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
            let look = watch(&mut watched, &roots, plain, false, &Watch::default(), now).ok()?;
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
            let look = watch(&mut watched, &roots, plain, false, &Watch::default(), now);
            let (shot, news) = look.unwrap().unwrap();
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
    fn what_happened_while_nobody_was_there_is_summed_up() {
        let base = tempfile::tempdir().unwrap();
        let (dir, idle) = (base.path().join("sessions"), base.path().join("idle"));
        std::fs::create_dir(&dir).unwrap();
        let now = Local::now();
        let row = |minutes, kind: &str, payload: Value| {
            let time = (now - TimeDelta::minutes(minutes)).to_rfc3339();
            json!({"timestamp": time, "type": kind, "payload": payload}).to_string() + "\n"
        };
        let event = |minutes, payload| row(minutes, "event_msg", payload);
        let usage = json!({"input_tokens": 100, "output_tokens": 0});
        let info = json!({"total_token_usage": usage, "last_token_usage": usage});
        let rows = [
            row(50, "session_meta", json!({"id": "a"})),
            event(45, json!({"type": "task_started", "turn_id": "t"})),
            event(38, json!({"type": "token_count", "info": info})),
            event(35, json!({"type": "task_complete", "turn_id": "t"})),
        ];
        std::fs::write(dir.join("a.jsonl"), rows.concat()).unwrap();
        let roots = [(Tool::Codex, dir)];
        let mut watched = Vec::new();
        let mut look = |away: &Watch| {
            let look = watch(&mut watched, &roots, plain, false, away, now);
            look.unwrap().unwrap().0
        };
        let mut away = Watch::default();
        let mut input = |seconds| {
            let input = crate::away::pretended(&idle, now + TimeDelta::seconds(seconds));
            away.look(input, Some(TimeDelta::minutes(10)));
            look(&away)
        };
        assert!(input(0).away.is_none());
        std::fs::write(&idle, "2520").unwrap();
        assert!(input(1).away.is_none(), "nobody is back yet");
        std::fs::remove_file(&idle).unwrap();
        let shot = input(2);
        let past = shot.away.as_ref().unwrap();
        assert_eq!((past.to - past.from).num_minutes(), 42);
        let did = &past.tasks[0];
        assert_eq!((did.task.state, did.used.total), (Doing::Finished, 100));
        assert!(shot.view.live.tasks.is_empty(), "it ended 35 minutes ago");
        // The page gets both, and a row of the summary leads somewhere.
        let seen = serde_json::to_value(&shot).unwrap();
        assert_eq!(seen["away"]["tasks"][0]["id"], "a");
        assert_eq!(seen["away"]["tasks"][0]["used"]["total"], 100);
        assert_eq!(seen["away"]["used"]["total"], 100);
    }

    /// The name of a log, what its first row adds, and its events by their age
    /// in hours.
    type Log<'a> = (&'a str, Value, &'a [(i64, Value)]);

    /// A folder with logs of Codex.
    fn logs(dir: &Path, now: DateTime<Local>, logs: &[Log]) {
        std::fs::create_dir_all(dir).unwrap();
        for (name, more, events) in logs {
            let row = |hours: i64, kind: &str, payload: &Value| {
                let time = (now - TimeDelta::hours(hours)).to_rfc3339();
                json!({"timestamp": time, "type": kind, "payload": payload}).to_string() + "\n"
            };
            let mut meta = json!({"id": name});
            let fields = more.as_object().unwrap().clone();
            meta.as_object_mut().unwrap().extend(fields);
            let first = row(events[0].0, "session_meta", &meta);
            let events = events
                .iter()
                .map(|(at, event)| row(*at, "event_msg", event));
            let rows: Vec<_> = [first].into_iter().chain(events).collect();
            std::fs::write(dir.join(format!("{name}.jsonl")), rows.concat()).unwrap();
        }
    }

    fn begun() -> Value {
        json!({"type": "task_started", "turn_id": "t"})
    }

    fn ended(error: Value) -> Value {
        json!({"type": "task_complete", "turn_id": "t", "error": error})
    }

    fn no_quota() -> Value {
        ended(json!({"codex_error_info": "usage_limit_exceeded", "message": "secret-5967"}))
    }

    #[test]
    fn the_sessions_of_the_last_week_are_read_when_asked_for() {
        let base = tempfile::tempdir().unwrap();
        let now = Local::now();
        let codex = base.path().join("codex");
        let aborted = json!({"type": "turn_aborted", "turn_id": "t"});
        logs(
            &codex,
            now,
            &[
                (
                    "done",
                    json!({}),
                    &[(80, begun()), (72, ended(Value::Null))],
                ),
                (
                    "old",
                    json!({}),
                    &[(171, begun()), (170, ended(Value::Null))],
                ),
                ("quota", json!({}), &[(26, begun()), (25, no_quota())]),
                ("silent", json!({}), &[(49, begun()), (48, begun())]),
                ("fresh", json!({}), &[(1, begun()), (0, ended(Value::Null))]),
                (
                    "helper",
                    json!({"parent_thread_id": "gone"}),
                    &[(5, begun()), (4, ended(Value::Null))],
                ),
            ],
        );
        // All folders are in one list, by the time.
        let other = base.path().join("more");
        logs(
            &other,
            now,
            &[("stopped", json!({}), &[(31, begun()), (30, aborted)])],
        );
        let roots = [(Tool::Codex, codex.clone()), (Tool::Codex, other)];
        let mut watched = Vec::new();
        let mut look = |roots: &[Root], now| {
            let tasks = last_week(&mut watched, roots, false, now).ok()?;
            let known = tasks.into_iter().map(|t| (t.id.unwrap(), t.state));
            Some(known.collect::<Vec<_>>())
        };
        let known = |known: &[(&str, Doing)]| {
            let known = known.iter().map(|(id, state)| (id.to_string(), *state));
            Some(known.collect::<Vec<_>>())
        };
        let first = known(&[
            ("fresh", Doing::Finished),
            ("quota", Doing::Failed),
            ("stopped", Doing::Interrupted),
            ("silent", Doing::Stalled),
            ("done", Doing::Finished),
        ]);
        assert_eq!(look(&roots, now), first);
        // What came since then is taken in, and what is a week old goes.
        let later = now + TimeDelta::hours(100);
        logs(&codex, later, &[("quota", json!({}), &[(3, begun())])]);
        let second = known(&[
            ("quota", Doing::Stalled),
            ("fresh", Doing::Finished),
            ("stopped", Doing::Interrupted),
            ("silent", Doing::Stalled),
        ]);
        assert_eq!(look(&roots, later), second);
        // One folder that cannot be read does not hide the other.
        let gone = (Tool::Claude, base.path().join("gone"));
        let more = [roots[1].clone(), gone.clone()];
        let third = known(&[("stopped", Doing::Interrupted)]);
        assert_eq!(look(&more, later), third);
        assert_eq!(look(&[gone], later), None);
        assert_eq!(look(&[], later), known(&[]));
    }

    #[test]
    fn a_session_of_yesterday_can_be_asked_for_once_it_was_shown() {
        let base = tempfile::tempdir().unwrap();
        let notify = Notify::load(base.path(), true);
        let desk = Desk::new(base.path().join("data"), true, notify.clone()).unwrap();
        let root = base.path().join("sessions");
        let now = Local::now();
        let quota = [(26, begun()), (25, no_quota())];
        logs(&root, now, &[("quota", json!({}), &quota)]);
        *desk.sources.lock().unwrap() = vec![source(Tool::Codex, &root, false)];
        assert!(desk.task("quota").is_none());
        let shown = desk.week(false, now).unwrap();
        let task = desk.task("quota").unwrap();
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (task.id.as_deref(), task.state),
            (Some("quota"), Doing::Failed)
        );
        assert_eq!(task.since, shown[0].since);
        assert!(task.log.unwrap().ends_with("quota.jsonl"));
        // It is no news.
        std::thread::sleep(Duration::from_millis(1200));
        assert!(!desk.busy());
        let told: Vec<_> = notify.take_inbox().unwrap().try_iter().collect();
        assert!(told.iter().all(|news| news.alerts.is_empty()));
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
