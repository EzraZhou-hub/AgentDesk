use agentdesk_ledger::{Ledger, Query, Status};
use agentdesk_scanner::{
    Cancel, Mode, Progress, Request, ScanInfo,
    live::{self, Monitor},
};
use chrono::{DateTime, Local, NaiveDate};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{State, ipc::Channel};

pub struct Snapshot {
    ledger: Ledger,
    cache: Option<ScanInfo>,
    root: Option<PathBuf>,
}

fn empty() -> Snapshot {
    Snapshot {
        ledger: Ledger::from_logs(Vec::new(), Vec::new(), false, Local::now().to_rfc3339()),
        cache: None,
        root: None,
    }
}

/// The folder being followed and what is known about its logs.
type Watched = Option<(PathBuf, Monitor)>;

#[derive(Default)]
struct Latest {
    root: Option<PathBuf>,
    result: Option<Result<Value, String>>,
}

pub struct Desk {
    data: PathBuf,
    skip_scan: bool,
    snapshot: Arc<Mutex<Arc<Snapshot>>>,
    task: Mutex<Option<Cancel>>,
    latest: Arc<Mutex<Latest>>,
}
impl Desk {
    /// A hidden island may have its WebView timers throttled. Wake it directly
    /// from the native monitor when a new turn begins.
    pub fn running(&self) -> bool {
        let latest = self.latest.lock().unwrap();
        latest
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|view| view["workspaces"].as_array())
            .is_some_and(|spaces| spaces.iter().any(|space| space["state"] == "running"))
    }

    pub fn new(data: PathBuf, skip_scan: bool) -> std::io::Result<Self> {
        let desk = Self {
            data,
            skip_scan,
            snapshot: Arc::new(Mutex::new(Arc::new(empty()))),
            task: Mutex::default(),
            latest: Arc::default(),
        };
        // WebView timers can be suspended while the main window is hidden.
        let source = Arc::downgrade(&desk.snapshot);
        let latest = desk.latest.clone();
        std::thread::Builder::new()
            .name("live".into())
            .spawn(move || {
                let mut watched = None;
                while let Some(snapshot) = source.upgrade() {
                    let root = snapshot.lock().unwrap().root.clone();
                    let result = watch(&mut watched, root.clone(), Local::now())
                        .map(|view| json!(view))
                        .map_err(|e| e.to_string());
                    *latest.lock().unwrap() = Latest {
                        root,
                        result: Some(result),
                    };
                    std::thread::sleep(Duration::from_secs(1));
                }
            })?;
        Ok(desk)
    }
}

// Resolve one Codex installation only. Keep the original entry path for the
// scanner's offline cache and let it validate junctions and overlapping roots.
fn sessions_path(home: Option<PathBuf>, profile: Option<PathBuf>) -> Result<PathBuf, String> {
    let base = match home.filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) if dir.is_absolute() => dir,
        Some(_) => return Err("CODEX_HOME 应为绝对路径，请手动选择日志目录。".into()),
        None => profile
            .filter(|p| p.is_absolute())
            .ok_or("无法确定用户目录，请手动选择日志目录。")?
            .join(".codex"),
    };
    Ok(base.join("sessions"))
}

fn codex_sessions() -> Result<Option<PathBuf>, String> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    sessions_path(home, std::env::home_dir()).map(Some)
}

#[derive(serde::Deserialize)]
pub struct View {
    range: Query,
    day: Option<NaiveDate>,
    status: String,
    page: usize,
    section: String,
}

fn summarize(snapshot: &Snapshot, mut view: View, data: &Path) -> Result<Value, String> {
    let mut report = snapshot
        .ledger
        .query(view.range.clone())
        .map_err(|e| e.to_string())?;
    let trend = std::mem::take(&mut report.daily);
    if let Some(day) = view.day {
        view.range.start = Some(day);
        view.range.end = Some(day);
        report = snapshot
            .ledger
            .query(view.range)
            .map_err(|e| e.to_string())?;
    }
    let files = report.sources.len();
    let mut events = std::mem::take(&mut report.events);
    let mut sources = std::mem::take(&mut report.sources);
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
            sources.retain(|s| s.duplicate_of.is_some());
        }
        let n = sources.len();
        report.sources = sources.into_iter().skip(offset).take(10).collect();
        n
    } else {
        let n = events.len();
        if view.section == "events" {
            events.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
            report.events = events.into_iter().skip(offset).take(10).collect();
        }
        n
    };
    Ok(
        json!({"report":report,"cache":snapshot.cache,"files":files,"count":count,"trend":trend,
        "data":data,"today":Local::now().date_naive(),"zone":Local::now().offset().to_string()}),
    )
}

#[tauri::command]
pub async fn dashboard(state: State<'_, Desk>, view: View) -> Result<Value, String> {
    let snapshot = state.snapshot.lock().unwrap().clone();
    let data = state.data.clone();
    tauri::async_runtime::spawn_blocking(move || summarize(&snapshot, view, &data))
        .await
        .map_err(|e| e.to_string())?
}

/// Follow the connected source. Nothing is watched while there is none.
fn watch(
    watched: &mut Watched,
    root: Option<PathBuf>,
    now: DateTime<Local>,
) -> std::io::Result<Option<live::View>> {
    let Some(root) = root else {
        *watched = None;
        return Ok(None);
    };
    let (_, monitor) = match watched.take().filter(|(path, _)| *path == root) {
        Some(same) => watched.insert(same),
        None => {
            let monitor = Monitor::open(&root)?;
            watched.insert((root, monitor))
        }
    };
    monitor.poll(now)?;
    Ok(Some(monitor.view(now)))
}

#[tauri::command]
pub async fn live(state: State<'_, Desk>) -> Result<Value, String> {
    let snapshot = state.snapshot.lock().unwrap();
    let latest = state.latest.lock().unwrap();
    if snapshot.root != latest.root {
        return Ok(Value::Null);
    }
    latest.result.clone().unwrap_or(Ok(Value::Null))
}

#[tauri::command]
pub fn cancel(state: State<'_, Desk>) {
    if let Some(c) = state.task.lock().unwrap().as_ref() {
        c.cancel();
    }
}

#[tauri::command]
pub async fn update_source(
    state: State<'_, Desk>,
    action: String,
    progress: Channel<[usize; 2]>,
) -> Result<bool, String> {
    let cancel = Cancel::default();
    {
        let mut task = state.task.lock().unwrap();
        if task.is_some() {
            return Err("正在处理上一次操作".into());
        }
        if action == "startup" {
            // A WebView reload can keep the previous Rust state alive.
            let mut current = state.snapshot.lock().unwrap();
            if current.root.is_some() {
                *current = Arc::new(empty());
            }
            if state.skip_scan {
                return Ok(false);
            }
        }
        *task = Some(cancel.clone());
    }
    let root = state.snapshot.lock().unwrap().root.clone();
    let data = state.data.clone();
    let result =
        tauri::async_runtime::spawn_blocking(move || -> Result<Option<Snapshot>, String> {
            let automatic = matches!(action.as_str(), "startup" | "auto");
            let pick = if automatic {
                codex_sessions
            } else {
                crate::picker::pick
            };
            let action = if automatic { "choose" } else { &action };
            change_source(action, root, data, &cancel, pick, |p| {
                let _ = progress.send(p);
            })
        })
        .await;
    let mut active = state.task.lock().unwrap();
    *active = None;
    if let Some(snapshot) = result.map_err(|e| e.to_string())?? {
        *state.snapshot.lock().unwrap() = Arc::new(snapshot);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn change_source(
    action: &str,
    root: Option<PathBuf>,
    data: PathBuf,
    cancel: &Cancel,
    pick: impl FnOnce() -> Result<Option<PathBuf>, String>,
    mut progress: impl FnMut([usize; 2]),
) -> Result<Option<Snapshot>, String> {
    if action == "reset" {
        return Ok(Some(empty()));
    }
    if action == "clear" {
        if root.is_none() {
            return Err("当前没有统计缓存".into());
        }
        agentdesk_scanner::clear_cache(&data).map_err(|e| format!("{e:#}"))?;
        return Ok(Some(empty()));
    }
    let selected = match action {
        "choose" => match pick()? {
            Some(path) => path,
            None => return Ok(None),
        },
        "refresh" | "rebuild" => match root {
            Some(path) => path,
            None => return Ok(None),
        },
        _ => return Err("不支持的操作".into()),
    };
    let mode = if action == "rebuild" {
        Mode::Rebuild
    } else {
        Mode::Refresh
    };
    let req = Request {
        roots: vec![selected.clone()],
        data_dir: data,
        synthetic: false,
        mode,
    };
    let outcome = req
        .run(cancel, |event| match event {
            Progress::Discovering => {
                progress([0, 0]);
            }
            Progress::Reading { completed, total }
                if completed == total || completed % (total / 100 + 1) == 0 =>
            {
                progress([completed, total]);
            }
            _ => {}
        })
        .map_err(|e| format!("{e:#}"))?;
    Ok(Some(Snapshot {
        ledger: outcome.ledger,
        cache: Some(outcome.info),
        root: Some(selected),
    }))
}

#[cfg(test)]
mod trial;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_source_uses_only_one_sessions_directory() {
        let base = tempfile::tempdir().unwrap();
        let profile = base.path().join("profile");
        let default = profile.join(".codex").join("sessions");
        let custom = base.path().join("custom home");
        for empty in [None, Some(PathBuf::new())] {
            assert_eq!(
                sessions_path(empty, Some(profile.clone())).unwrap(),
                default
            );
        }
        assert_eq!(
            sessions_path(Some(custom.clone()), Some(profile)).unwrap(),
            custom.join("sessions")
        );
        assert!(sessions_path(None, None).is_err());
        assert!(sessions_path(Some("relative".into()), Some(custom)).is_err());
    }

    #[test]
    fn folder_selection_refresh_and_clear() {
        let base = tempfile::tempdir().unwrap();
        let data = base.path().join("data");
        let source = base.path().join("source");
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&source).unwrap();
        let input = source.join("input.jsonl");
        std::fs::write(&input, include_bytes!("../../fixtures/minimal/a.jsonl")).unwrap();
        let run = |action: &str, root| {
            change_source(
                action,
                root,
                data.clone(),
                &Cancel::default(),
                || Ok(Some(source.clone())),
                |_| {},
            )
            .unwrap()
            .unwrap()
        };
        let report = |s: &Snapshot| s.ledger.query(Query::default()).unwrap();
        let real = run("choose", None);
        assert_eq!(report(&real).confirmed.total, 700);
        std::fs::copy(&input, source.join("copy.jsonl")).unwrap();
        let again = run("refresh", real.root);
        assert_eq!(report(&again).confirmed.total, 700);
        assert_eq!(report(&again).duplicates, 1);
        let rebuilt = run("rebuild", again.root);
        assert_eq!(report(&rebuilt).confirmed.total, 700);
        let after = run("clear", rebuilt.root);
        assert!(after.cache.is_none() && input.exists());
        assert!(report(&after).events.is_empty());
        assert_eq!(report(&after).confirmed.total, 0);
        assert!(!data.join("data/usage.sqlite3").exists());
    }

    #[test]
    fn background_monitor_reads_new_logs_without_webview_requests() {
        let base = tempfile::tempdir().unwrap();
        let desk = Desk::new(base.path().join("data"), true).unwrap();
        let root = base.path().join("sessions");
        std::fs::create_dir(&root).unwrap();
        *desk.snapshot.lock().unwrap() = Arc::new(Snapshot {
            root: Some(root.clone()),
            ..empty()
        });
        let wait_for_total = |total: u64| {
            let start = std::time::Instant::now();
            loop {
                if let Some(Ok(view)) = &desk.latest.lock().unwrap().result
                    && view["today"]["total"] == total
                {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5), "expected {total}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait_for_total(0);
        assert!(!desk.running());
        let usage = json!({"input_tokens": 42, "output_tokens": 0});
        let row = json!({"timestamp": Local::now().to_rfc3339(), "type": "event_msg",
            "payload": {"type": "token_count", "info": {
                "total_token_usage": usage, "last_token_usage": usage}}});
        let start = json!({"timestamp": Local::now().to_rfc3339(), "type": "event_msg",
            "payload": {"type": "task_started", "turn_id": "test"}});
        std::fs::write(root.join("new.jsonl"), format!("{start}\n{row}\n")).unwrap();
        wait_for_total(42);
        assert!(desk.running());
    }

    #[test]
    fn live_view_follows_the_selected_source() {
        let base = tempfile::tempdir().unwrap();
        let now = Local::now();
        let source = |name: &str, tokens: u64| {
            let dir = base.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let usage = json!({"input_tokens": tokens, "output_tokens": 0});
            let row = json!({"timestamp": now.to_rfc3339(), "type": "event_msg",
                "payload": {"type": "token_count", "info": {
                    "total_token_usage": usage, "last_token_usage": usage}}});
            std::fs::write(dir.join("a.jsonl"), format!("{row}\n")).unwrap();
            dir
        };
        let (a, b) = (source("a", 100), source("b", 7));
        let mut slot = None;
        let mut today = |root: Option<&PathBuf>| {
            watch(&mut slot, root.cloned(), now).map(|v| v.map(|v| v.live.today.total))
        };
        assert_eq!(today(None).unwrap(), None);
        assert_eq!(today(Some(&a)).unwrap(), Some(100));
        assert_eq!(today(Some(&b)).unwrap(), Some(7));
        assert!(today(Some(&base.path().join("gone"))).is_err());
        assert_eq!(today(Some(&a)).unwrap(), Some(100));
        assert_eq!(today(None).unwrap(), None);
    }

    #[test]
    fn drilldown_and_pagination() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/dashboard");
        let sample = Snapshot {
            ledger: Ledger::read(&[fixtures], true).unwrap(),
            ..empty()
        };
        let view = || View {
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
}
