//! Sessions that Claude Code has open. It keeps a small file for each process
//! that says which one it is, what it is doing, and since when.
use agentdesk_ledger::live::{Doing, Open, Program};
use chrono::{DateTime, Local};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    pid: u32,
    session_id: String,
    /// When the process was created. Its id can be used again afterwards.
    proc_start: String,
    /// In milliseconds, like all times here.
    started_at: i64,
    /// Comes a moment after the rest.
    status: Option<String>,
    status_updated_at: Option<i64>,
    waiting_for: Option<String>,
}

/// Windows counts from the year 1601 in steps of 100 ns. Any smaller number is
/// from a system with another clock, and with other processes.
const EARLIEST: u64 = 100_000_000_000_000_000;

impl Entry {
    fn program(&self) -> Option<Program> {
        let born = self.proc_start.parse().ok().filter(|t| *t > EARLIEST)?;
        if !alive(self.pid, born)? {
            return Some(Program::Gone);
        }
        let doing = match (self.status.as_deref()?, self.waiting_for.as_deref()) {
            ("idle", _) => Doing::Idle,
            ("waiting", Some("permission prompt" | "sandbox request" | "worker request")) => {
                Doing::Approval
            }
            // The user opened it. Work can go on behind it.
            ("waiting", Some("dialog open")) => Doing::Busy,
            ("waiting", _) => Doing::Asking,
            _ => Doing::Busy,
        };
        let time = |t| Some(DateTime::from_timestamp_millis(t)?.with_timezone(&Local));
        Some(Program::Open(Open {
            pid: self.pid,
            opened: time(self.started_at)?,
            doing,
            since: time(self.status_updated_at?)?,
        }))
    }
}

/// Whether the process still runs that was created then. Unknown if Windows
/// does not let us look.
#[cfg(windows)]
fn alive(pid: u32, born: u64) -> Option<bool> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ACCESS_DENIED, FILETIME, GetLastError, STILL_ACTIVE},
        System::Threading::{
            GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };
    // SAFETY: The handle is only used while it is open, and every pointer is to
    // a local that outlives the call.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return (GetLastError() != ERROR_ACCESS_DENIED).then_some(false);
        }
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        let mut code = 0;
        let known = GetProcessTimes(process, created, exited, kernel, user) != 0
            && GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        let time = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
        known.then_some(time == born && code == STILL_ACTIVE as u32)
    }
}
#[cfg(not(windows))]
fn alive(_: u32, _: u64) -> Option<bool> {
    None
}

/// Whether the file describes a process. Others in the folder hold keys.
fn is_entry(path: &Path) -> bool {
    let digits = |name: &std::ffi::OsStr| {
        let name = name.as_encoded_bytes();
        !name.is_empty() && name.iter().all(u8::is_ascii_digit)
    };
    path.extension().is_some_and(|x| x == "json") && path.file_stem().is_some_and(digits)
}

#[derive(Default)]
pub(crate) struct Registry {
    entries: BTreeMap<PathBuf, Entry>,
}

impl Registry {
    /// What each session is known to be doing, by its id. The folder is next to
    /// the logs of all projects, or close to those of a single one.
    pub fn look(&mut self, logs: &Path) -> HashMap<String, Program> {
        let mut folders = logs.ancestors().take(3).map(|dir| dir.join("sessions"));
        let files = folders.find_map(|dir| fs::read_dir(dir).ok());
        let mut entries = BTreeMap::new();
        for file in files.into_iter().flatten().flatten() {
            let path = file.path();
            if !is_entry(&path) {
                continue;
            }
            // One that is just being written still says what it said before.
            let entry = fs::read(&path)
                .ok()
                .and_then(|text| serde_json::from_slice(&text).ok())
                .or_else(|| self.entries.remove(&path));
            if let Some(entry) = entry {
                entries.insert(path, entry);
            }
        }
        self.entries = entries;

        let mut sessions = HashMap::new();
        for entry in self.entries.values() {
            let Some(program) = entry.program() else {
                continue;
            };
            // What a crash left behind says nothing about the next process.
            let known = sessions.entry(entry.session_id.clone()).or_insert(program);
            if *known == Program::Gone {
                *known = program;
            }
        }
        sessions
    }
}
