//! A session goes on in the other app: what was done is put together from its
//! log when the user asks for it, and only the user sends it.
use crate::{
    app::Desk,
    jump,
    notify::{self, Notify},
};
use agentdesk_ledger::{
    Tool,
    live::{Handover, State, Step, Task},
};
use chrono::Local;
use serde::Serialize;
use serde_json::json;
use std::{path::Path, sync::Arc, thread, time::Duration};
use tauri::{AppHandle, Manager};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    },
    core::Owned,
};

/// Bytes of a link. Claude drops the folder of longer ones when it has to start
/// first, and a character that is not plain takes up to nine of them.
const LINK: usize = 24_000;
/// The same app cuts longer texts off.
const TEXT: usize = 14_000;

/// What goes over, for the user to look at before.
#[derive(Serialize)]
pub struct Parcel {
    from: Tool,
    to: Tool,
    goal: Option<String>,
    /// What was added to it last.
    added: Option<String>,
    steps: Vec<Step>,
    said: Option<String>,
    files: Vec<String>,
    folder: Option<String>,
    text: String,
    /// A shorter text for the link, if it has no room for all of it.
    brief: Option<String>,
    /// Whether this computer has an app that takes it.
    app: bool,
}

fn other(tool: Tool) -> Tool {
    match tool {
        Tool::Codex => Tool::Claude,
        Tool::Claude => Tool::Codex,
    }
}

/// Everything that could mean something in a link is written as its bytes.
fn encode(text: &str) -> String {
    let mut link = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            link.push(byte.into());
        } else {
            link += &format!("%{byte:02X}");
        }
    }
    link
}

/// A folder that the other app can open. It would ignore the whole link for one
/// that it does not understand.
fn place(folder: &str) -> Option<&str> {
    let folder = folder.strip_prefix(r"\\?\").unwrap_or(folder);
    let drive = matches!(folder.as_bytes(), [letter, b':', b'\\' | b'/', ..]
        if letter.is_ascii_alphabetic());
    (drive && Path::new(folder).is_dir()).then_some(folder)
}

/// The official link to a new session with a text that is not sent yet. The
/// folder comes first, so that it stays whole whatever happens to the text.
fn link(to: Tool, folder: Option<&str>, text: &str) -> String {
    let (base, place, words) = match to {
        Tool::Claude => ("claude://code/new", "folder", "q"),
        Tool::Codex => ("codex://threads/new", "path", "prompt"),
    };
    let folder = folder.map(|folder| format!("{place}={}&", encode(folder)));
    let folder = folder.unwrap_or_default();
    format!("{base}?{folder}{words}={}", encode(text))
}

fn fits(to: Tool, folder: Option<&str>, text: &str) -> bool {
    text.encode_utf16().count() <= TEXT && link(to, folder, text).len() <= LINK
}

fn pack(task: &Task) -> Result<Parcel, String> {
    let log = task.log.as_deref().ok_or("找不到它的日志。")?;
    let read = Handover::read(task.tool, log);
    let found = read.map_err(|e| format!("没能读取它的日志。{e}"))?;
    let to = other(task.tool);
    let why = notify::trouble(task, Local::now());
    let over = task.state == State::Finished;
    let write = |fits: &dyn Fn(&str) -> bool| found.write(why.as_deref(), over, fits);
    let text = write(&|_| true).unwrap_or_default();
    let folder = found.folder.as_deref().and_then(place);
    let brief = if fits(to, folder, &text) {
        None
    } else {
        write(&|text| fits(to, folder, text))
    };
    Ok(Parcel {
        from: task.tool,
        to,
        goal: found.goal(),
        added: found.added(),
        said: found.said(),
        folder: folder.map(str::to_owned),
        steps: found.steps,
        files: found.files,
        text,
        brief,
        app: jump::linked(to),
    })
}

/// Read what a session did. Nothing of it stays here.
#[tauri::command]
pub async fn handover(app: AppHandle, key: String) -> Result<Parcel, String> {
    let task = app.state::<Desk>().task(&key);
    let task = task.ok_or("这个会话已经不在列表中。")?;
    let mut parcel = tauri::async_runtime::spawn_blocking(move || pack(&task))
        .await
        .map_err(|e| e.to_string())??;
    // Tests go as if there were one.
    parcel.app |= app.state::<Arc<Notify>>().testing();
    Ok(parcel)
}

/// Start a new session in the other app and fill it in, if the user has it open.
#[tauri::command(async)]
pub fn handover_open(
    app: AppHandle,
    to: Tool,
    folder: Option<String>,
    text: String,
) -> Result<(), String> {
    let folder = folder.as_deref().and_then(place);
    if !fits(to, folder, &text) {
        return Err("内容太长，放不进链接。请复制后粘贴。".into());
    }
    let notify = app.state::<Arc<Notify>>();
    if !notify.is_open(to) {
        return Err(jump::closed(to));
    }
    let link = link(to, folder, &text);
    if notify.note(json!({"open": link})) {
        return Ok(());
    }
    jump::open(&link, to)
}

/// The island never has the focus, without which a page cannot copy.
#[tauri::command(async)]
pub fn handover_copy(app: AppHandle, text: String) -> Result<(), String> {
    if app.state::<Arc<Notify>>().note(json!({"copy": text})) {
        return Ok(());
    }
    let main = app.get_webview_window("main").and_then(|w| w.hwnd().ok());
    copy(main.unwrap_or_default(), &text).map_err(|e| format!("没能复制。{}", e.message()))
}

fn copy(owner: HWND, text: &str) -> windows::core::Result<()> {
    /// Others can only use the clipboard once this is gone.
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()))?);
        let start = GlobalLock(*memory).cast::<u16>();
        if start.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        start.copy_from_nonoverlapping(text.as_ptr(), text.len());
        let _ = GlobalUnlock(*memory);
        // Another program can be using it for a moment.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner)) {
            tries += 1;
            if tries == 20 {
                return Err(e);
            }
            thread::sleep(Duration::from_millis(25));
        }
        let _open = Clipboard;
        EmptyClipboard()?;
        SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0)))?;
        // From here on it belongs to Windows.
        std::mem::forget(memory);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentdesk_ledger::live::Failure;
    use std::{env, fs, process::Command};
    use windows::{
        Win32::{
            Foundation::HGLOBAL,
            System::{
                DataExchange::GetClipboardData,
                StationsAndDesktops::{
                    CreateWindowStationW, GetUserObjectInformationW, SetProcessWindowStation,
                    UOI_NAME,
                },
            },
        },
        core::PCWSTR,
    };

    #[test]
    fn a_link_takes_any_text_and_folder() {
        let folder = r"D:\我的 项目\a&b=c#d%20";
        let place = "D%3A%5C%E6%88%91%E7%9A%84%20%E9%A1%B9%E7%9B%AE%5Ca%26b%3Dc%23d%2520";
        let text = "第 1 步\n\"x\" & <y>?";
        let words = "%E7%AC%AC%201%20%E6%AD%A5%0A%22x%22%20%26%20%3Cy%3E%3F";
        let claude = format!("claude://code/new?folder={place}&q={words}");
        assert_eq!(link(Tool::Claude, Some(folder), text), claude);
        let codex = format!("codex://threads/new?path={place}&prompt={words}");
        assert_eq!(link(Tool::Codex, Some(folder), text), codex);
        assert_eq!(link(Tool::Codex, None, "a"), "codex://threads/new?prompt=a");
    }

    #[test]
    fn only_a_folder_on_this_computer_goes_along() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        assert_eq!(place(path), Some(path));
        assert_eq!(place(&format!(r"\\?\{path}")), Some(path));
        let gone = format!(r"{path}\gone");
        let file = format!(r"{path}\file");
        fs::write(&file, "").unwrap();
        for other in [
            &gone,
            &file,
            "",
            "src",
            ".",
            r"\\server\share",
            "/home/a",
            r"\Windows",
        ] {
            assert_eq!(place(other), None, "{other}");
        }
    }

    #[test]
    fn a_text_that_no_app_takes_whole_is_not_sent() {
        assert!(fits(Tool::Claude, None, &"a".repeat(TEXT)));
        assert!(!fits(Tool::Claude, None, &"a".repeat(TEXT + 1)));
        // Three bytes each, written with three letters.
        assert!(fits(Tool::Codex, None, &"字".repeat(LINK / 9 - 10)));
        assert!(!fits(Tool::Codex, None, &"字".repeat(LINK / 9)));
    }

    #[test]
    fn a_long_session_goes_over_in_a_shorter_text() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a.jsonl");
        let now = Local::now();
        let task = |state, failure| Task {
            tool: Tool::Claude,
            log: Some(log.clone()),
            failure,
            ..notify::tests::task(state)
        };
        let row = |kind: &str, text: String| {
            let message = json!({"role": kind, "content": [{"type": "text", "text": text}],
                "model": "claude-opus-5-6", "stop_reason": "end_turn"});
            let row = json!({"type": kind, "timestamp": now.to_rfc3339(),
                "cwd": dir.path(), "message": message});
            format!("{row}\n")
        };
        let long = "很长的话".repeat(200);
        let first = row("user", format!("第 1 句 {long}"));
        fs::write(&log, first + &row("user", "再补一句".into())).unwrap();
        let parcel = pack(&task(State::Failed, Some(Failure::Network))).unwrap();
        assert_eq!((parcel.from, parcel.to), (Tool::Claude, Tool::Codex));
        assert_eq!(parcel.folder.as_deref(), dir.path().to_str());
        assert!(parcel.text.contains("停下的原因：连接失败"));
        assert!(parcel.goal.unwrap().starts_with("第 1 句"));
        assert_eq!(parcel.added.as_deref(), Some("再补一句"));
        assert_eq!(parcel.brief, None);
        let rows = (1..=20).flat_map(|i| {
            let words = |what: &str| format!("第 {i} {what} {long}");
            [row("user", words("句")), row("assistant", words("答"))]
        });
        fs::write(&log, rows.collect::<String>()).unwrap();
        let parcel = pack(&task(State::Finished, None)).unwrap();
        let brief = parcel.brief.unwrap();
        assert!(brief.len() < parcel.text.len());
        assert!(fits(Tool::Codex, parcel.folder.as_deref(), &brief));
        assert!(brief.contains("\n\n第 20 句 ") && brief.contains("\n\n第 20 答 "));
        assert!(brief.ends_with("接下来要做的是："));
        fs::remove_file(&log).unwrap();
        assert!(pack(&task(State::Failed, None)).is_err());
    }

    /// The clipboard belongs to a window station. One that nobody sees has its
    /// own, so that nothing here gets into the way of the user. It is for a
    /// whole process, hence the second one.
    #[test]
    fn a_text_can_be_pasted() {
        let (name, apart) = ("handover::tests::a_text_can_be_pasted", "AGENTDESK_APART");
        if env::var_os(apart).is_none() {
            let mut child = Command::new(env::current_exe().unwrap());
            let done = child.args(["--exact", name]).env(apart, "1").output();
            let done = done.unwrap();
            let said = String::from_utf8_lossy(&done.stdout);
            assert!(done.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        unsafe {
            // The right to use its clipboard and nothing else that is needed.
            let all = 0x37f;
            let station = CreateWindowStationW(PCWSTR::null(), 0, all, None).unwrap();
            SetProcessWindowStation(station).unwrap();
            let mut name = [0u16; 64];
            let (place, size) = (name.as_mut_ptr().cast(), size_of_val(&name) as u32);
            GetUserObjectInformationW(HANDLE(station.0), UOI_NAME, Some(place), size, None)
                .unwrap();
            let name = PCWSTR(name.as_ptr()).to_string().unwrap();
            assert!(!name.is_empty() && name != "WinSta0", "that is the user's");
            let paste = || {
                OpenClipboard(None).unwrap();
                let held = GetClipboardData(CF_UNICODETEXT.0.into()).map(|data| {
                    let memory = HGLOBAL(data.0);
                    let text = PCWSTR(GlobalLock(memory).cast()).to_string().unwrap();
                    let _ = GlobalUnlock(memory);
                    text
                });
                CloseClipboard().unwrap();
                held.ok()
            };
            copy(HWND::default(), "第一行\n第二行 \u{1f600} & <b>\r\n").unwrap();
            assert_eq!(paste().unwrap(), "第一行\r\n第二行 \u{1f600} & <b>\r\n");
            copy(HWND::default(), "").unwrap();
            assert_eq!(paste().unwrap(), "");
            // Others can have it open, and it outlives this process then.
            OpenClipboard(None).unwrap();
            EmptyClipboard().unwrap();
            CloseClipboard().unwrap();
            assert_eq!(paste(), None);
        }
    }
}
