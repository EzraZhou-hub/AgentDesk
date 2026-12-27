//! How far a session has come, going by its calls: the steps that it lists,
//! the call that it is at and the files that it changes.
use super::Time;
use crate::input::label;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Pending,
    Doing,
    Done,
}

impl Stage {
    fn read(status: &Value) -> Self {
        match status.as_str() {
            Some("in_progress") => Self::Doing,
            Some("completed") => Self::Done,
            _ => Self::Pending,
        }
    }
}

/// One step of the list that a session keeps of its work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub stage: Stage,
    /// Comes from the conversation, so it is only there if the user wants to see it.
    pub text: Option<String>,
    /// How later calls name it, if they do.
    #[serde(skip)]
    id: Option<String>,
}

/// What a call does, as far as its name tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Command,
    Edit,
    Read,
    Web,
    Browser,
    Agent,
    Other,
}

/// A call that has no result yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Act {
    pub action: Action,
    pub since: Time,
}

/// What a call changes once it has worked.
enum Change {
    /// The whole list, or some of its steps, which are counted from one.
    Plan {
        list: Option<Vec<Step>>,
        advance: bool,
        done: Vec<usize>,
        start: Option<usize>,
    },
    /// The end of the work. The step in progress is over.
    WrapUp,
    /// One more step. The result says what it is called.
    Add(Step),
    /// One step, which goes away if it has no stage any more.
    Set(String, Option<Stage>),
    File(String),
}

struct Open {
    call: String,
    /// None for calls that only wait for the user or keep the list.
    act: Option<Act>,
    change: Option<Change>,
}

/// What the calls of a session say of its work.
#[derive(Default)]
pub(super) struct Work {
    /// Whether to keep what the steps say.
    texts: bool,
    pub steps: Vec<Step>,
    /// Whether the list is about the latest turn.
    pub listed: bool,
    open: Vec<Open>,
    /// The latest call that came back. Codex can go on to wait for it.
    last: Option<Act>,
    /// The files that it changed, and when it last did.
    pub files: HashMap<String, Time>,
}

impl Work {
    pub fn new(texts: bool) -> Self {
        Self {
            texts,
            ..Self::default()
        }
    }

    /// A turn begins. One that a note of the program sets off goes on with the
    /// work of the last one, and with its list.
    pub fn begin(&mut self, goes_on: bool) {
        self.stop();
        self.last = None;
        self.listed &= goes_on;
        if !self.listed && self.steps.iter().all(|s| s.stage == Stage::Done) {
            self.steps.clear();
        }
    }

    /// Nothing that it has started will still come back.
    pub fn stop(&mut self) {
        self.open.clear();
    }

    /// The call that has been going on for the longest.
    pub fn act(&self) -> Option<Act> {
        self.open
            .iter()
            .filter_map(|c| c.act)
            .min_by_key(|act| act.since)
    }

    /// Files of a folder that were changed since then, in one spelling.
    pub fn changed(&self, folder: Option<&str>, since: Time) -> impl Iterator<Item = String> {
        self.files
            .iter()
            .filter(move |(file, at)| **at >= since && folder.is_none_or(|dir| within(dir, file)))
            .map(|(file, _)| file.to_lowercase())
    }

    fn step(&self, text: &Value, stage: Stage) -> Step {
        Step {
            stage,
            text: label(text).filter(|_| self.texts),
            id: None,
        }
    }

    /// A list that names the text of its steps like this.
    fn list(&self, steps: &Value, text: &str) -> Option<Vec<Step>> {
        let steps = steps.as_array()?.iter();
        Some(
            steps
                .map(|s| self.step(&s[text], Stage::read(&s["status"])))
                .collect(),
        )
    }

    /// A call of Claude Code.
    pub fn claude(&mut self, block: &Value, at: Time) {
        let Some(call) = label(&block["id"]) else {
            return;
        };
        let (name, input) = (block["name"].as_str().unwrap_or_default(), &block["input"]);
        let position = |n: &Value| n.as_u64().and_then(|n| usize::try_from(n).ok());
        let change = match name {
            // The list that the desktop app shows below the latest message.
            "mcp__ccd_turn__update_plan" => Some(Change::Plan {
                list: self.list(&input["items"], "content"),
                advance: input["advance"] == true,
                done: match &input["done"] {
                    Value::Array(done) => done.iter().filter_map(position).collect(),
                    one => position(one).into_iter().collect(),
                },
                start: position(&input["start"]),
            }),
            "mcp__ccd_turn__wrap_up" => Some(Change::WrapUp),
            "TodoWrite" => self.list(&input["todos"], "content").map(whole),
            "TaskCreate" => Some(Change::Add(self.step(&input["subject"], Stage::Pending))),
            "TaskUpdate" => match (label(&input["taskId"]), input["status"].as_str()) {
                (Some(id), Some("deleted")) => Some(Change::Set(id, None)),
                (Some(id), Some(_)) => Some(Change::Set(id, Some(Stage::read(&input["status"])))),
                _ => None,
            },
            "Edit" | "Write" | "MultiEdit" => label(&input["file_path"]).map(Change::File),
            "NotebookEdit" => label(&input["notebook_path"]).map(Change::File),
            _ => None,
        };
        let act = claude_action(name).map(|action| Act { action, since: at });
        self.open.push(Open { call, act, change });
    }

    /// A call of Codex.
    pub fn codex(&mut self, p: &Value, at: Time) {
        let Some(call) = label(&p["call_id"]) else {
            return;
        };
        let name = p["name"].as_str().unwrap_or_default();
        let text = p["arguments"].as_str().or(p["input"].as_str());
        let text = text.unwrap_or_default();
        let act = codex_action(name, text).map(|action| Act { action, since: at });
        // It looks again at something that takes its time.
        let act = if name == "wait" {
            self.last.or(act)
        } else {
            act
        };
        let change = (name == "update_plan")
            .then(|| serde_json::from_str::<Value>(text).ok())
            .flatten()
            .and_then(|plan| self.list(&plan["plan"], "step"))
            .map(whole);
        self.open.push(Open { call, act, change });
    }

    /// Codex says which files it has changed.
    pub fn patched(&mut self, item: &Value, at: Time) {
        if item["status"] != "completed" {
            return;
        }
        for (file, change) in item["changes"].as_object().into_iter().flatten() {
            let to = change["move_path"].as_str().unwrap_or(file);
            self.files.insert(plain(to), at);
        }
    }

    /// A call came back.
    pub fn result(&mut self, call: &str, worked: bool, says: &str, at: Time) {
        let Some(place) = self.open.iter().position(|c| c.call == call) else {
            return;
        };
        let Open { act, change, .. } = self.open.remove(place);
        self.last = act.or(self.last);
        if let Some(change) = change.filter(|_| worked) {
            self.apply(change, says, at);
        }
    }

    fn apply(&mut self, change: Change, says: &str, at: Time) {
        match change {
            Change::File(file) => {
                self.files.insert(plain(&file), at);
                return;
            }
            Change::Plan {
                list,
                advance,
                done,
                start,
            } => {
                if let Some(list) = list {
                    self.steps = list;
                }
                if advance {
                    self.finish();
                    let mut steps = self.steps.iter_mut();
                    if let Some(next) = steps.find(|s| s.stage == Stage::Pending) {
                        next.stage = Stage::Doing;
                    }
                }
                let marks = done.into_iter().map(|n| (n, Stage::Done));
                for (n, stage) in marks.chain(start.map(|n| (n, Stage::Doing))) {
                    let place = n.checked_sub(1);
                    if let Some(step) = place.and_then(|n| self.steps.get_mut(n)) {
                        step.stage = stage;
                    }
                }
            }
            Change::WrapUp => self.finish(),
            Change::Add(step) => {
                // "Task #3 created successfully: …"
                let number = says.split_once('#').map(|(_, rest)| {
                    let end = rest.find(|c: char| !c.is_ascii_digit());
                    rest[..end.unwrap_or(rest.len())].to_owned()
                });
                let id = number.filter(|id| !id.is_empty());
                self.steps.push(Step { id, ..step });
            }
            Change::Set(id, stage) => {
                let place = self.steps.iter().position(|s| s.id.as_ref() == Some(&id));
                let Some(place) = place else {
                    return;
                };
                match stage {
                    Some(stage) => self.steps[place].stage = stage,
                    None => drop(self.steps.remove(place)),
                }
            }
        }
        self.listed = true;
    }

    fn finish(&mut self) {
        for step in &mut self.steps {
            if step.stage == Stage::Doing {
                step.stage = Stage::Done;
            }
        }
    }
}

fn whole(list: Vec<Step>) -> Change {
    Change::Plan {
        list: Some(list),
        advance: false,
        done: Vec::new(),
        start: None,
    }
}

fn claude_action(name: &str) -> Option<Action> {
    Some(match name {
        "Bash" | "PowerShell" | "BashOutput" | "TaskOutput" => Action::Command,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => Action::Edit,
        "Read" | "Glob" | "Grep" | "LS" | "LSP" | "NotebookRead" => Action::Read,
        "WebSearch" | "WebFetch" => Action::Web,
        "Agent" | "Task" => Action::Agent,
        "AskUserQuestion" | "ExitPlanMode" | "SubagentHandback" => return None,
        "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskGet" | "TaskList" => return None,
        _ if name.starts_with("mcp__ccd_turn__") => return None,
        _ if name.starts_with("mcp__") => {
            let name = name.to_lowercase();
            let browser = ["browser", "chrome", "playwright"];
            if browser.iter().any(|word| name.contains(word)) {
                Action::Browser
            } else {
                Action::Other
            }
        }
        _ => Action::Other,
    })
}

fn codex_action(name: &str, text: &str) -> Option<Action> {
    let has = |mark| text.contains(mark);
    Some(match name {
        // A script of its own. Most of them run commands, whatever they say.
        "exec" if has("apply_patch") || has("*** Begin Patch") => Action::Edit,
        "exec" if has("tools.web__") => Action::Web,
        "exec" | "exec_command" | "write_stdin" | "wait" => Action::Command,
        "shell" | "shell_command" | "local_shell" | "container.exec" => Action::Command,
        "apply_patch" => Action::Edit,
        "view_image" | "read_file" | "list_dir" | "grep_files" => Action::Read,
        "web_search" | "web__run" => Action::Web,
        "update_plan" => return None,
        _ if name.starts_with("request_") => return None,
        _ if name.ends_with("_agent") => Action::Agent,
        _ => Action::Other,
    })
}

/// Both kinds of slashes lead to the same file.
fn plain(file: &str) -> String {
    file.trim_start_matches(r"\\?\").replace('/', r"\")
}

/// The way from a folder to a file, if it is in there. Windows does not tell
/// apart upper and lower case.
pub(super) fn relative(folder: &str, file: &str) -> Option<String> {
    let (folder, file) = (plain(folder), plain(file));
    let folder = folder.trim_end_matches('\\');
    let (start, rest) = file.split_at_checked(folder.len())?;
    let same = start.to_lowercase() == folder.to_lowercase();
    let rest = rest.strip_prefix('\\').filter(|_| same)?;
    Some(rest.to_owned())
}

pub(super) fn within(folder: &str, file: &str) -> bool {
    relative(folder, file).is_some()
}
