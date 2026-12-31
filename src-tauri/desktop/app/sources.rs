//! Which logs are connected: at most one folder for each tool.
use agentdesk_ledger::{Ledger, Tool};
use agentdesk_scanner::{Cancel, Mode, Progress, Request, ScanInfo, clear_cache, recognize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The logs of one tool, as of the last scan.
pub struct Source {
    pub tool: Tool,
    pub root: PathBuf,
    pub ledger: Ledger,
    pub cache: ScanInfo,
}

/// In the order of the tools.
pub type Sources = Vec<Arc<Source>>;

/// The sources from now on, or nothing if they stay as they are, and what went
/// wrong with one of them.
pub type Change = Result<(Option<Sources>, Option<String>), String>;

/// Where a tool keeps its logs. A variable can move the folder that they are in.
/// The scanner checks junctions itself, and needs the path as it was given to
/// find its cache while the folder is away.
fn usual_folder(
    tool: Tool,
    home: Option<PathBuf>,
    profile: Option<PathBuf>,
) -> Result<PathBuf, String> {
    let (folder, logs) = match tool {
        Tool::Codex => (".codex", "sessions"),
        Tool::Claude => (".claude", "projects"),
    };
    let base = match home.filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) if dir.is_absolute() => dir,
        Some(_) => {
            let name = variable(tool);
            return Err(format!("{name} 应为绝对路径，请手动选择日志目录。"));
        }
        None => profile
            .filter(|p| p.is_absolute())
            .ok_or("无法确定用户目录，请手动选择日志目录。")?
            .join(folder),
    };
    Ok(base.join(logs))
}

fn variable(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => "CODEX_HOME",
        Tool::Claude => "CLAUDE_CONFIG_DIR",
    }
}

/// The folders of all tools, whether there is anything in them or not.
pub fn usual_folders() -> Vec<(Tool, Result<PathBuf, String>)> {
    [Tool::Codex, Tool::Claude]
        .map(|tool| {
            let home = env::var_os(variable(tool)).map(PathBuf::from);
            (tool, usual_folder(tool, home, env::home_dir()))
        })
        .into()
}

/// Where Claude's desktop app can write down how much of the subscription was
/// used. It has moved the file before, so older places come later. `moved` is a
/// folder that replaces all of them.
fn plan_places(
    moved: Option<PathBuf>,
    local: Option<PathBuf>,
    roaming: Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(moved) = moved {
        folders.push(moved);
    } else {
        if let Some(local) = local {
            let apps = fs::read_dir(local.join("Claude-Data"));
            folders.extend(apps.into_iter().flatten().flatten().map(|app| app.path()));
            // Windows shows this one to the app itself as the roaming folder.
            let store = r"Packages\Claude_pzs8sxrjxfjjc\LocalCache\Roaming\Claude";
            folders.push(local.join(store));
        }
        folders.extend(roaming.map(|roaming| roaming.join("Claude")));
    }
    let file = |folder: PathBuf| folder.join("plan-usage-history.json");
    folders.into_iter().map(file).collect()
}

/// `AGENTDESK_CLAUDE_APP` keeps tests away from what their developer has used.
pub fn plan_files() -> Vec<PathBuf> {
    let folder = |name| env::var_os(name).map(PathBuf::from);
    plan_places(
        folder("AGENTDESK_CLAUDE_APP"),
        folder("LOCALAPPDATA"),
        folder("APPDATA"),
    )
}

/// Read the logs in a folder. `progress` gets the tool, how many logs were read
/// and how many there are.
fn scan(
    tool: Tool,
    root: PathBuf,
    data: &Path,
    mode: Mode,
    cancel: &Cancel,
    progress: &mut impl FnMut(Tool, usize, usize),
) -> Result<Arc<Source>, String> {
    let request = Request {
        tool,
        roots: vec![root.clone()],
        data_dir: data.to_owned(),
        synthetic: false,
        mode,
    };
    let outcome = request.run(cancel, |event| match event {
        Progress::Discovering => progress(tool, 0, 0),
        Progress::Reading { completed, total }
            if completed == total || completed % (total / 100 + 1) == 0 =>
        {
            progress(tool, completed, total);
        }
        _ => {}
    });
    let outcome = outcome.map_err(|e| format!("{e:#}"))?;
    Ok(Arc::new(Source {
        tool,
        root,
        ledger: outcome.ledger,
        cache: outcome.info,
    }))
}

/// Do what a page asks for. `find` has the folders of all tools, and `pick` lets
/// the user choose one.
pub fn change(
    action: &str,
    sources: &Sources,
    data: &Path,
    cancel: &Cancel,
    find: impl FnOnce() -> Vec<(Tool, Result<PathBuf, String>)>,
    pick: impl FnOnce() -> Result<Option<PathBuf>, String>,
    mut progress: impl FnMut(Tool, usize, usize),
) -> Change {
    let automatic = matches!(action, "startup" | "auto");
    let folders = match action {
        "reset" => return Ok((Some(Sources::new()), None)),
        "clear" if sources.is_empty() => return Err("当前没有统计缓存".into()),
        "clear" => {
            clear_cache(data).map_err(|e| format!("{e:#}"))?;
            return Ok((Some(Sources::new()), None));
        }
        "choose" => {
            let Some(root) = pick()? else {
                return Ok((None, None));
            };
            let tool = recognize(&root).map_err(|e| format!("无法读取这个文件夹。{e}"))?;
            let tool = tool.ok_or("没有认出这个文件夹里有 Claude Code 或 Codex 的日志。")?;
            let source = scan(tool, root, data, Mode::Refresh, cancel, &mut progress)?;
            let others = sources.iter().filter(|s| s.tool != tool).cloned();
            let mut sources: Sources = others.chain([source]).collect();
            sources.sort_by_key(|s| s.tool);
            return Ok((Some(sources), None));
        }
        // Whatever cannot be recalled is up to the scan, which comes next.
        "recall" => {
            let folders = find().into_iter();
            let last = folders.filter_map(|(tool, root)| {
                scan(tool, root.ok()?, data, Mode::Cached, cancel, &mut progress).ok()
            });
            let last: Sources = last.collect();
            return Ok(((!last.is_empty()).then_some(last), None));
        }
        "refresh" | "rebuild" if sources.is_empty() => return Ok((None, None)),
        "refresh" | "rebuild" => sources
            .iter()
            .map(|s| (s.tool, Ok(s.root.clone())))
            .collect(),
        _ if automatic => find(),
        _ => return Err("不支持的操作".into()),
    };
    let mode = if action == "rebuild" {
        Mode::Rebuild
    } else {
        Mode::Refresh
    };
    let mut next = Sources::new();
    let mut problem = None;
    for (tool, root) in folders {
        let root = match root {
            Ok(root) => root,
            Err(e) => {
                problem.get_or_insert(e);
                continue;
            }
        };
        match scan(tool, root.clone(), data, mode, cancel, &mut progress) {
            Ok(source) => next.push(source),
            Err(e) if cancel.cancelled() => return Err(e),
            // Whoever does not use a tool has no such folder.
            Err(_) if automatic && !root.exists() => {}
            Err(e) => {
                problem.get_or_insert(format!("{}：{e}", tool.name()));
                let mut old = sources.iter();
                next.extend(old.find(|s| s.tool == tool && s.root == root).cloned());
            }
        }
    }
    if next.is_empty() {
        let nothing = "没有找到 Claude Code 或 Codex 的日志目录。";
        return Err(problem.unwrap_or_else(|| nothing.into()));
    }
    Ok((Some(next), problem))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentdesk_ledger::Query;
    use tempfile::TempDir;

    #[test]
    fn the_quota_file_is_looked_for_in_its_usual_places() {
        let tmp = tempfile::tempdir().unwrap();
        let [local, roaming] = ["Local", "Roaming"].map(|name| tmp.path().join(name));
        let app = local.join("Claude-Data").join("claude_test");
        fs::create_dir_all(&app).unwrap();
        let store = r"Packages\Claude_pzs8sxrjxfjjc\LocalCache\Roaming\Claude";
        let file = |dir: PathBuf| dir.join("plan-usage-history.json");
        let known = [app, local.join(store), roaming.join("Claude")].map(file);
        let places = |moved| plan_places(moved, Some(local.clone()), Some(roaming.clone()));
        assert_eq!(places(None), known);
        // A test must not see what its developer has used.
        let moved = tmp.path().join("app");
        assert_eq!(places(Some(moved.clone())), [file(moved)]);
        assert!(plan_places(None, None, None).is_empty());
    }

    /// A data folder, and a folder with one log for each tool.
    struct Case {
        tmp: TempDir,
        data: PathBuf,
        codex: PathBuf,
        claude: PathBuf,
    }

    impl Case {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let [data, codex, claude] =
                ["data", ".codex/sessions", ".claude/projects"].map(|name| tmp.path().join(name));
            let project = claude.join("D--work-demo");
            for dir in [&data, &codex, &project] {
                fs::create_dir_all(dir).unwrap();
            }
            let session = "11111111-1111-4111-8111-111111111111.jsonl";
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures");
            let copy = |from: &str, to: PathBuf| fs::copy(fixtures.join(from), to).unwrap();
            copy("minimal/a.jsonl", codex.join("input.jsonl"));
            let log = format!("claude/D--work-demo/{session}");
            copy(&log, project.join(session));
            Self {
                tmp,
                data,
                codex,
                claude,
            }
        }

        fn run(&self, action: &str, sources: &Sources, folders: Folders) -> Change {
            let cancel = Cancel::default();
            self.run_with(&cancel, action, sources, folders)
        }

        fn run_with(
            &self,
            cancel: &Cancel,
            action: &str,
            sources: &Sources,
            folders: Folders,
        ) -> Change {
            let pick = || Ok(folders.first().and_then(|(_, path)| path.clone().ok()));
            let find = || folders.clone();
            let mut reported = Vec::new();
            let progress = |tool, done, all| reported.push((tool, done, all));
            change(action, sources, &self.data, cancel, find, pick, progress)
        }

        /// Both are where they usually are.
        fn both(&self) -> Folders {
            vec![
                (Tool::Codex, Ok(self.codex.clone())),
                (Tool::Claude, Ok(self.claude.clone())),
            ]
        }
    }

    type Folders = Vec<(Tool, Result<PathBuf, String>)>;

    fn totals(sources: &Sources) -> Vec<(Tool, u128)> {
        let total = |s: &Arc<Source>| s.ledger.query(Query::default()).unwrap().confirmed.total;
        sources.iter().map(|s| (s.tool, total(s))).collect()
    }

    const BOTH: [(Tool, u128); 2] = [(Tool::Codex, 700), (Tool::Claude, 550)];

    #[test]
    fn each_tool_has_a_folder_that_a_variable_can_move() {
        let base = tempfile::tempdir().unwrap();
        let (profile, custom) = (base.path().join("profile"), base.path().join("custom home"));
        for (tool, variable, logs) in [
            (Tool::Codex, "CODEX_HOME", [".codex", "sessions"]),
            (Tool::Claude, "CLAUDE_CONFIG_DIR", [".claude", "projects"]),
        ] {
            let usual = |home: Option<PathBuf>, profile: Option<&PathBuf>| {
                usual_folder(tool, home, profile.cloned())
            };
            for empty in [None, Some(PathBuf::new())] {
                let default = profile.join(logs[0]).join(logs[1]);
                assert_eq!(usual(empty, Some(&profile)).unwrap(), default);
            }
            let moved = usual(Some(custom.clone()), Some(&profile)).unwrap();
            assert_eq!(moved, custom.join(logs[1]));
            assert!(usual(None, None).is_err());
            let relative = usual(Some("relative".into()), Some(&profile));
            assert!(relative.unwrap_err().contains(variable));
        }
    }

    #[test]
    fn a_tool_that_was_never_used_is_no_problem() {
        let case = Case::new();
        let none = Sources::new();
        let (sources, problem) = case.run("startup", &none, case.both()).unwrap();
        assert_eq!(totals(&sources.unwrap()), BOTH);
        assert_eq!(problem, None);

        let gone = case.tmp.path().join("gone");
        for (kept, tool) in BOTH.into_iter().zip([Tool::Claude, Tool::Codex]) {
            let mut folders = case.both();
            for (name, path) in &mut folders {
                if *name == tool {
                    *path = Ok(gone.clone());
                }
            }
            let (sources, problem) = case.run("auto", &none, folders.clone()).unwrap();
            assert_eq!(totals(&sources.unwrap()), [kept]);
            assert_eq!(problem, None);
            // A variable that makes no sense is one.
            for (name, path) in &mut folders {
                if *name == tool {
                    *path = Err("odd".into());
                }
            }
            let (sources, problem) = case.run("auto", &none, folders).unwrap();
            assert_eq!(totals(&sources.unwrap()), [kept]);
            assert_eq!(problem.as_deref(), Some("odd"));
        }
        let nothing = vec![(Tool::Codex, Ok(gone.clone())), (Tool::Claude, Ok(gone))];
        let error = case.run("startup", &none, nothing).err().unwrap();
        assert!(error.contains("没有找到"), "{error}");
    }

    #[test]
    fn choosing_a_folder_replaces_only_its_tool() {
        let case = Case::new();
        let choose = |sources: &Sources, folder: &Path| {
            let folder = vec![(Tool::Codex, Ok(folder.to_owned()))];
            case.run("choose", sources, folder)
        };
        // Whichever comes first, they keep their order.
        let (first, _) = choose(&Sources::new(), &case.claude).unwrap();
        let first = first.unwrap();
        assert_eq!(totals(&first), [(Tool::Claude, 550)]);
        let (both, _) = choose(&first, &case.codex).unwrap();
        let both = both.unwrap();
        assert_eq!(totals(&both), BOTH);
        assert!(Arc::ptr_eq(&both[1], &first[0]));

        // The folder says what it holds. If it does not, nothing changes.
        let other = case.tmp.path().join("other");
        fs::create_dir(&other).unwrap();
        assert!(choose(&both, &other).err().unwrap().contains("没有认出"));
        fs::copy(case.codex.join("input.jsonl"), other.join("a.jsonl")).unwrap();
        let (moved, _) = choose(&both, &other).unwrap();
        let moved = moved.unwrap();
        assert_eq!(totals(&moved), BOTH);
        assert_eq!(moved[0].root, other);
        assert!(Arc::ptr_eq(&moved[1], &first[0]));

        // The dialog was closed.
        let (closed, problem) = case.run("choose", &both, Vec::new()).unwrap();
        assert!(closed.is_none() && problem.is_none());
    }

    #[test]
    fn refresh_rebuild_and_clear_work_on_all_of_them() {
        let case = Case::new();
        let next = |action: &str, sources: &Sources| {
            let (sources, problem) = case.run(action, sources, case.both()).unwrap();
            assert_eq!(problem, None);
            sources.unwrap()
        };
        let first = next("startup", &Sources::new());
        fs::copy(
            case.codex.join("input.jsonl"),
            case.codex.join("copy.jsonl"),
        )
        .unwrap();
        let again = next("refresh", &first);
        assert_eq!(totals(&again), BOTH);
        let report = again[0].ledger.query(Query::default()).unwrap();
        assert_eq!(report.duplicates, 1);
        let counts = |s: &Sources| s.iter().map(|s| s.cache.counts.full).collect::<Vec<_>>();
        assert_eq!(counts(&again), [1, 0]);
        assert_eq!(counts(&next("rebuild", &again)), [2, 1]);

        assert!(next("clear", &again).is_empty());
        assert!(!case.data.join("data/usage.sqlite3").exists());
        assert!(case.codex.join("input.jsonl").exists());
        let none = Sources::new();
        assert!(case.run("clear", &none, Vec::new()).is_err());
        let (unchanged, _) = case.run("refresh", &none, Vec::new()).unwrap();
        assert!(unchanged.is_none());
        assert!(next("reset", &again).is_empty());
        assert!(case.run("other", &again, Vec::new()).is_err());
    }

    #[test]
    fn a_folder_that_cannot_be_read_leaves_the_other_alone() {
        let case = Case::new();
        let (both, _) = case.run("startup", &Sources::new(), case.both()).unwrap();
        let both = both.unwrap();
        fs::rename(&case.codex, case.tmp.path().join("away")).unwrap();
        // The last result is still there.
        let (stale, problem) = case.run("refresh", &both, Vec::new()).unwrap();
        let stale = stale.unwrap();
        assert_eq!((totals(&stale), problem), (BOTH.to_vec(), None));
        assert!(stale[0].cache.warning.is_some() && stale[1].cache.warning.is_none());

        clear_cache(&case.data).unwrap();
        let (sources, problem) = case.run("refresh", &both, Vec::new()).unwrap();
        let sources = sources.unwrap();
        assert!(problem.unwrap().contains("Codex"));
        assert!(Arc::ptr_eq(&sources[0], &both[0]) && !Arc::ptr_eq(&sources[1], &both[1]));
        assert_eq!(totals(&sources), BOTH);
    }

    #[test]
    fn the_last_result_comes_before_the_scan() {
        let case = Case::new();
        let none = Sources::new();
        let recall = || case.run("recall", &none, case.both()).unwrap();
        // Nothing was scanned yet, which is no problem.
        let (sources, problem) = recall();
        assert!(sources.is_none() && problem.is_none());
        assert!(!case.data.join("data").exists());

        // Only one of them was.
        let codex = vec![(Tool::Codex, Ok(case.codex.clone()))];
        case.run("startup", &none, codex).unwrap();
        let (sources, problem) = recall();
        assert_eq!(totals(&sources.unwrap()), [(Tool::Codex, 700)]);
        assert_eq!(problem, None);

        case.run("startup", &none, case.both()).unwrap();
        fs::remove_file(case.codex.join("input.jsonl")).unwrap();
        let (last, _) = recall();
        let last = last.unwrap();
        assert_eq!(totals(&last), BOTH);
        assert!(last.iter().all(|s| s.cache.status == "cached"));
        let (now, _) = case.run("startup", &last, case.both()).unwrap();
        let now = now.unwrap();
        assert_eq!(totals(&now), [(Tool::Codex, 0), (Tool::Claude, 550)]);
        assert!(now.iter().all(|s| s.cache.status == "fresh"));

        // A folder that is gone still has its last result.
        fs::rename(&case.claude, case.tmp.path().join("away")).unwrap();
        let (last, problem) = recall();
        assert_eq!(totals(&last.unwrap())[1], BOTH[1]);
        assert_eq!(problem, None);
        // A cache that cannot be read is left to the scan.
        fs::write(case.data.join("data/usage.sqlite3"), "damaged").unwrap();
        let (sources, problem) = recall();
        assert!(sources.is_none() && problem.is_none());
    }

    #[test]
    fn a_scan_that_was_cancelled_changes_nothing() {
        let case = Case::new();
        let cancel = Cancel::default();
        cancel.cancel();
        let result = case.run_with(&cancel, "startup", &Sources::new(), case.both());
        assert!(result.err().unwrap().contains("取消"));
    }
}
