//! Back to the window a session lives in, if there is only one it can be.
use crate::{app::Desk, notify::Notify, startup::Apartment};
use agentdesk_ledger::{
    Tool,
    live::{Client, Task},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env,
    ffi::OsStr,
    fs::File,
    io::{self, Read, Write},
    os::windows::{io::AsHandle, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Manager};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, TRUE},
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Console::{AttachConsole, FreeConsole, GetConsoleWindow, SetConsoleCtrlHandler},
            RestartManager::{
                CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
                RmStartSession,
            },
            Threading::{
                CREATE_NO_WINDOW, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ControlTypePropertyId,
                UIA_TabItemControlTypeId,
            },
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VK_LMENU,
            },
            Shell::{
                ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GA_ROOTOWNER, GetAncestor,
                GetClassNameW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindowAsync,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR, w},
};

const GONE: &str = "没有找到运行它的程序，所在的终端可能已经关闭。";

/// The official link to a session of the Codex app. Ids come from logs, so
/// nothing but letters, digits and hyphens gets in.
pub fn link(id: &str) -> Option<String> {
    let plain = id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    (plain && (1..=64).contains(&id.len())).then(|| format!("codex://threads/{id}"))
}

/// Whether anything on this computer opens the links of an app. If nothing
/// does, Windows would ask the user for one.
pub fn linked(tool: Tool) -> bool {
    let (protocol, name) = (ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME);
    let scheme = match tool {
        Tool::Codex => w!("codex"),
        Tool::Claude => w!("claude"),
    };
    let mut length = 0;
    unsafe { AssocQueryStringW(protocol, name, scheme, None, None, &mut length) }.is_ok()
}

fn name(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => "Codex",
        Tool::Claude => "Claude",
    }
}

/// Why nothing leads to an app. Only the user opens one. Windows would start it
/// for a link.
pub fn closed(tool: Tool) -> String {
    format!("{} 还没打开，先手动打开它。", name(tool))
}

/// Follow a link into an app that is open.
pub fn open(link: &str, tool: Tool) -> Result<(), String> {
    let link = HSTRING::from(link);
    let opened = thread::spawn(move || {
        let _apartment = Apartment::enter()?;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(link.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            if AllowSetForegroundWindow(ASFW_ANY).is_err() {
                unlock();
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            ShellExecuteExW(&mut info)
        }
    });
    match opened.join() {
        Ok(Ok(())) => Ok(()),
        _ => Err(format!("没能转到 {} 桌面版。", name(tool))),
    }
}

/// Windows only lets a program change windows right after input meant for it.
/// A tap on Alt lifts that, which is how the window library does it for ours.
fn unlock() {
    let tap = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_LMENU,
                dwFlags: KEYEVENTF_EXTENDEDKEY | flags,
                ..Default::default()
            },
        },
    };
    let taps = [tap(KEYBD_EVENT_FLAGS(0)), tap(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&taps, size_of::<INPUT>() as i32);
    }
}

fn front(window: HWND) -> Result<(), String> {
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        if SetForegroundWindow(window).as_bool() {
            return Ok(());
        }
        unlock();
        if SetForegroundWindow(window).as_bool() {
            return Ok(());
        }
    }
    Err("Windows 没有允许切换到它的窗口。".into())
}

/// Where a program runs.
pub fn image(pid: u32) -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    let buffer = PWSTR(path.as_mut_ptr());
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buffer, &mut length);
        let _ = CloseHandle(process);
        found.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..length as usize]))
}

/// Whether a program is the desktop app of a tool. The commands have the same
/// name, but are kept in other places, one of them inside the app.
pub fn is_app(tool: Tool, image: &str) -> bool {
    let places: &[&str] = match tool {
        Tool::Codex => &[r"\WindowsApps\OpenAI.Codex_"],
        Tool::Claude => &[r"\WindowsApps\Claude_", r"\AnthropicClaude\"],
    };
    places.iter().any(|place| image.contains(place)) && !image.contains(r"\resources\")
}

/// Whether the desktop app of a tool is open: it has a window, which may be
/// minimized. An icon in the tray alone is not enough.
pub fn is_open(tool: Tool) -> bool {
    window_of(|image| is_app(tool, image)).is_some()
}

/// The frontmost window of a program, going by where it runs.
fn window_of(wanted: impl Fn(&str) -> bool) -> Option<isize> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe {
            // Hints, menus and the like have no title.
            if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
                (*(list.0 as *mut Vec<HWND>)).push(window);
            }
        }
        TRUE
    }
    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM((&raw mut windows) as isize));
    }
    let owner = |window: &HWND| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(*window, Some(&mut pid)) };
        image(pid)
    };
    let mut windows = windows.into_iter();
    let found = windows.find(|w| owner(w).is_some_and(|image| wanted(&image)))?;
    Some(found.0 as isize)
}

/// The programs that have a file open.
fn holders(file: &Path) -> windows::core::Result<Vec<u32>> {
    let name = HSTRING::from(file.to_string_lossy().trim_start_matches(r"\\?\"));
    let mut session = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    let mut list = [RM_PROCESS_INFO::default(); 16];
    let (mut needed, mut count, mut reasons) = (0, list.len() as u32, 0);
    unsafe {
        RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).ok()?;
        let files = [PCWSTR(name.as_ptr())];
        let found = RmRegisterResources(session, Some(&files), None, None)
            .ok()
            .and_then(|()| {
                let list = Some(list.as_mut_ptr());
                RmGetList(session, &mut needed, &mut count, list, &mut reasons).ok()
            });
        let _ = RmEndSession(session);
        found?;
    }
    let used = &list[..count as usize];
    Ok(used.iter().map(|p| p.Process.dwProcessId).collect())
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Window {
    handle: isize,
    /// Unknown if it does not say.
    tabs: Option<i32>,
}

/// Who works on a session, and in which terminal windows.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Found {
    holders: usize,
    windows: Vec<Window>,
}

/// How many tabs a window shows.
fn tabs(window: HWND) -> Option<i32> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let kind = VARIANT::from(UIA_TabItemControlTypeId.0);
        let is_tab = automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &kind);
        let root = automation.ElementFromHandle(window).ok()?;
        let found = root.FindAll(TreeScope_Descendants, &is_tab.ok()?);
        found.ok()?.Length().ok()
    }
}

/// The terminal window a program runs in, by joining its console for a moment.
fn terminal(pid: u32) -> Option<Window> {
    unsafe {
        let _ = FreeConsole();
        AttachConsole(pid).ok()?;
        // Windows Terminal owns the unseen windows that stand in for its tabs.
        let window = GetAncestor(GetConsoleWindow(), GA_ROOTOWNER);
        let _ = FreeConsole();
        if !IsWindowVisible(window).as_bool() {
            return None;
        }
        let mut class = [0; 64];
        let length = GetClassNameW(window, &mut class) as usize;
        let tabs = match String::from_utf16_lossy(&class[..length]).as_str() {
            "ConsoleWindowClass" => Some(1),
            "CASCADIA_HOSTING_WINDOW_CLASS" => tabs(window),
            _ => return None,
        };
        let handle = window.0 as isize;
        Some(Window { handle, tabs })
    }
}

/// Codex keeps the log of a session open. Claude Code only opens it to write,
/// but says which program it is.
fn locate(log_or_pid: &OsStr) -> Found {
    let pid = log_or_pid.to_str().and_then(|s| s.parse().ok());
    let pids = match pid {
        Some(pid) => vec![pid],
        None => holders(Path::new(log_or_pid)).unwrap_or_default(),
    };
    let own = image(std::process::id());
    let mut found = Found::default();
    for pid in pids {
        // AgentDesk itself reads along.
        let image = image(pid);
        if image.is_none() || image == own {
            continue;
        }
        found.holders += 1;
        if let Some(window) = terminal(pid)
            && !found.windows.contains(&window)
        {
            found.windows.push(window);
        }
    }
    found
}

/// `--locate <log or process id>`: print what was found. Whoever has joined a
/// console ends along with it, so this happens in a process of its own.
pub fn report(log_or_pid: &OsStr) -> io::Result<()> {
    // Joining a console could take the output there.
    let mut out = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    unsafe {
        let _ = SetConsoleCtrlHandler(None, true);
    }
    out.write_all(&serde_json::to_vec(&locate(log_or_pid))?)
}

/// Ask such a process, but not for long.
fn ask(log_or_pid: &OsStr) -> Result<Found, String> {
    let mut child = env::current_exe()
        .and_then(|exe| {
            Command::new(exe)
                .arg("--locate")
                .arg(log_or_pid)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
        })
        .map_err(|e| format!("没能查找它的窗口。{e}"))?;
    let (send, answer) = mpsc::channel();
    let output = child.stdout.take();
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut output) = output {
            let _ = output.read_to_string(&mut text);
        }
        let _ = send.send(text);
    });
    let text = answer.recv_timeout(Duration::from_secs(3));
    let _ = child.kill();
    let _ = child.wait();
    serde_json::from_str(&text.unwrap_or_default())
        .map_err(|_| "查找它的窗口用了太久，已经放弃。".into())
}

/// The one window it can be, or why there is none.
fn choose(found: &Found) -> Result<isize, String> {
    match found.windows.as_slice() {
        [] if found.holders == 0 => Err(GONE.into()),
        [] => Err("找不到它所在的终端窗口。".into()),
        [window] => match window.tabs {
            Some(1) => Ok(window.handle),
            Some(n) if n > 1 => Err(format!(
                "它所在的 Windows 终端开着 {n} 个标签页，分不清是哪个。"
            )),
            _ => Err("看不出它所在的 Windows 终端开着几个标签页，所以没有切换。".into()),
        },
        _ => Err("有几个窗口都可能是它，分不清是哪个。".into()),
    }
}

fn go(notify: &Notify, task: &Task) -> Result<(), String> {
    let id = task.id.as_deref();
    let id = id.ok_or("它所属的会话已经不在列表中。")?;
    if task.client == Client::Desktop && !notify.is_open(task.tool) {
        return Err(closed(task.tool));
    }
    let window = match (task.client, task.tool) {
        (Client::Desktop, Tool::Codex) => {
            let link = link(id).ok_or("会话标识不是 Codex 的格式。")?;
            if notify.note(json!({"open": link})) {
                return Ok(());
            }
            return open(&link, Tool::Codex);
        }
        // It has no link that leads to a session, so its window has to do.
        (Client::Desktop, Tool::Claude) => {
            if notify.note(json!({"front": "Claude"})) {
                return Ok(());
            }
            let window = window_of(|image| is_app(Tool::Claude, image));
            window.ok_or_else(|| closed(Tool::Claude))?
        }
        (Client::Cli, Tool::Codex) => {
            let log = task.log.as_deref().ok_or("找不到它的日志。")?;
            choose(&ask(log.as_os_str())?)?
        }
        (Client::Cli, Tool::Claude) => {
            let pid = task.pid.ok_or(GONE)?.to_string();
            choose(&ask(pid.as_ref())?)?
        }
        (Client::Editor, _) => return Err("编辑器里的会话还不能直接跳转。".into()),
        (Client::Unknown, _) => return Err("日志没有写明它是在哪个程序里打开的。".into()),
    };
    if notify.note(json!({"front": window})) {
        return Ok(());
    }
    front(HWND(window as _))
}

/// Go to a session. If that is impossible, return why, and with `details`
/// also show what is known about it in the main window.
pub fn follow(app: &AppHandle, task: &Task, details: bool) -> Option<String> {
    let reason = go(&app.state::<Arc<Notify>>(), task).err()?;
    if details {
        crate::restore(app);
        if let Some(main) = app.get_webview_window("main") {
            let detail = json!({"task": task, "reason": reason});
            let _ = main.eval(format!(
                "window.dispatchEvent(new CustomEvent('open-session', {{ detail: {detail} }}))"
            ));
        }
    }
    Some(reason)
}

#[tauri::command(async)]
pub fn jump(app: AppHandle, key: String, details: bool) -> Result<Option<String>, String> {
    let task = app.state::<Desk>().task(&key);
    let task = task.ok_or("这个会话已经不在列表中。")?;
    Ok(follow(&app, &task, details))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentdesk_ledger::live::State;
    use windows::{
        Win32::{
            Foundation::WPARAM,
            UI::{
                Controls::{ICC_TAB_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx},
                Controls::{TCIF_TEXT, TCITEMW, TCM_INSERTITEMW},
                WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, SendMessageW,
                    SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WS_EX_NOACTIVATE,
                    WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP,
                },
            },
        },
        core::{PWSTR, w},
    };

    #[test]
    fn only_plain_ids_go_into_a_link() {
        let id = "0199a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        assert_eq!(link(id), Some(format!("codex://threads/{id}")));
        for id in ["../x", "a b", "a?b=c", "a\"b", "ä", "", &"a".repeat(65)] {
            assert_eq!(link(id), None, "{id}");
        }
    }

    #[test]
    fn the_app_is_told_apart_from_the_command_it_comes_with() {
        let codex = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1.0.0_x64__2p2\app\Codex.exe";
        assert!(is_app(Tool::Codex, codex) && !is_app(Tool::Claude, codex));
        for claude in [
            r"C:\Program Files\WindowsApps\Claude_1.0.0.0_x64__pzs\app\Claude.exe",
            r"C:\Users\a\AppData\Local\AnthropicClaude\app-1.0.0\claude.exe",
        ] {
            assert!(is_app(Tool::Claude, claude) && !is_app(Tool::Codex, claude));
        }
        // It brings programs along that can run while it does not.
        let inside = codex.replace("Codex.exe", r"resources\codex.exe");
        assert!(!is_app(Tool::Codex, &inside), "{inside}");
        for command in [
            r"C:\Users\a\AppData\Local\Claude-Data\claude_pzs\claude-code\2.1.0\claude.exe",
            r"C:\Users\a\AppData\Roaming\Claude\claude-code\2.1.0\claude.exe",
            r"C:\Users\a\.local\bin\claude.exe",
        ] {
            assert!(!is_app(Tool::Claude, command), "{command}");
        }
    }

    #[test]
    fn the_window_of_an_app_is_one_the_user_can_see() {
        let own = image(std::process::id()).unwrap();
        let find = || window_of(|image| image == own);
        unsafe {
            // It is far off the screen and never takes the focus.
            let (look, style) = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP);
            let (class, away) = (w!("Static"), -32000);
            let window = CreateWindowExW(
                look,
                class,
                w!("app"),
                style,
                away,
                away,
                10,
                10,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert_eq!(find(), None);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            assert_eq!(find(), Some(window.0 as isize));
            assert_eq!(window_of(|_| false), None);
            // Hints and menus have no title.
            SetWindowTextW(window, w!("")).unwrap();
            assert_eq!(find(), None);
            SetWindowTextW(window, w!("app")).unwrap();
            assert_eq!(find(), Some(window.0 as isize));
            let _ = ShowWindow(window, SW_HIDE);
            assert_eq!(find(), None);
            DestroyWindow(window).unwrap();
        }
    }

    #[test]
    fn a_window_has_to_be_the_only_one() {
        let window = |handle, tabs| Window { handle, tabs };
        let choose = |holders, windows| choose(&Found { holders, windows });
        assert_eq!(choose(1, vec![window(7, Some(1))]), Ok(7));
        let reason = |holders, windows| choose(holders, windows).unwrap_err();
        assert_eq!(reason(0, vec![]), GONE);
        assert!(reason(1, vec![]).contains("找不到"));
        let two = vec![window(7, Some(1)), window(8, Some(1))];
        assert!(reason(2, two).contains("几个窗口"));
        assert!(reason(1, vec![window(7, Some(3))]).contains("3 个标签页"));
        // A terminal that does not say how many it has could show another one.
        assert!(reason(1, vec![window(7, None)]).contains("标签页"));
    }

    #[test]
    fn tabs_are_counted_from_outside() {
        unsafe {
            let classes = INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TAB_CLASSES,
            };
            assert!(InitCommonControlsEx(&classes).as_bool());
            // Nothing shows this window.
            let (class, style) = (w!("SysTabControl32"), WS_OVERLAPPEDWINDOW);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("tabs"),
                style,
                0,
                0,
                400,
                300,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            for index in 0..2 {
                assert_eq!(tabs(window), Some(index));
                let mut title: Vec<u16> = "tab\0".encode_utf16().collect();
                let item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: PWSTR(title.as_mut_ptr()),
                    ..Default::default()
                };
                let item = LPARAM((&raw const item) as isize);
                SendMessageW(
                    window,
                    TCM_INSERTITEMW,
                    Some(WPARAM(index as usize)),
                    Some(item),
                );
            }
            assert_eq!(tabs(window), Some(2));
            DestroyWindow(window).unwrap();
            assert_eq!(tabs(window), None);
        }
    }

    #[test]
    fn whoever_writes_a_log_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a.jsonl");
        let file = std::fs::File::create(&log).unwrap();
        assert_eq!(holders(&log).unwrap(), [std::process::id()]);
        // Reading along does not count, and this program is the one that does.
        assert_eq!(locate(log.as_os_str()), Found::default());
        drop(file);
        assert!(holders(&log).unwrap().is_empty());
    }

    #[test]
    fn a_program_can_be_asked_for_by_its_number() {
        // One without a console, so there is nothing to see.
        let mut child = Command::new("cmd")
            .args(["/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        let ask = || locate(child_id(&child).as_ref());
        fn child_id(child: &std::process::Child) -> std::ffi::OsString {
            child.id().to_string().into()
        }
        let (holders, windows) = (1, Vec::new());
        assert_eq!(ask(), Found { holders, windows });
        let id = child_id(&child);
        child.kill().unwrap();
        child.wait().unwrap();
        drop(child);
        assert_eq!(locate(&id), Found::default());
    }

    #[test]
    fn each_session_leads_somewhere_or_says_why_not() {
        let data = tempfile::tempdir().unwrap();
        let notify = Notify::load(data.path(), true);
        let now = chrono::Local::now();
        let task = |tool, client| Task {
            tool,
            id: Some("0199-ab".into()),
            client,
            project: None,
            opened: None,
            name: None,
            log: None,
            pid: None,
            state: State::Finished,
            since: now,
            started: None,
            seen: now,
            failure: None,
            resets: None,
            steps: Vec::new(),
            act: None,
            changed: 0,
            models: Vec::new(),
        };
        let done = |task: &Task| {
            go(&notify, task)?;
            let log = std::fs::read_to_string(data.path().join("notices.jsonl")).unwrap();
            Ok::<_, String>(log.lines().last().unwrap().to_owned())
        };
        let codex = r#"{"open":"codex://threads/0199-ab"}"#;
        assert_eq!(done(&task(Tool::Codex, Client::Desktop)).unwrap(), codex);
        let claude = r#"{"front":"Claude"}"#;
        assert_eq!(done(&task(Tool::Claude, Client::Desktop)).unwrap(), claude);
        let why = |task: Task| done(&task).unwrap_err();
        assert_eq!(why(task(Tool::Claude, Client::Cli)), GONE);
        assert!(why(task(Tool::Codex, Client::Cli)).contains("日志"));
        for tool in [Tool::Codex, Tool::Claude] {
            assert!(why(task(tool, Client::Editor)).contains("编辑器"));
            assert!(why(task(tool, Client::Unknown)).contains("没有写明"));
            let lost = Task {
                id: None,
                ..task(tool, Client::Desktop)
            };
            assert!(why(lost).contains("不在列表"));
        }
        // Nobody but the user opens an app.
        let noted = || std::fs::read_to_string(data.path().join("notices.jsonl")).unwrap();
        let before = noted();
        std::fs::write(data.path().join("closed"), "").unwrap();
        for tool in [Tool::Codex, Tool::Claude] {
            let shut = why(task(tool, Client::Desktop));
            assert_eq!(shut, format!("{} 还没打开，先手动打开它。", name(tool)));
        }
        assert_eq!(noted(), before);
    }
}
