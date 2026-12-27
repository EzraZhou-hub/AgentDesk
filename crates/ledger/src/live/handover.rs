//! What another assistant has to know to go on with a session. Its log is only
//! read for this when the user asks for it, and nothing of it is written down.
use super::{
    Session,
    claude::{blocks, text},
    steps::{Stage, Step, relative},
};
use crate::{
    Tool,
    claude::{self, NO_MODEL},
    input::label,
};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::HashSet,
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

/// The latest prompts, which say what is wanted now.
const RECENT: usize = 3;

/// How much there is room for: characters, or items of a list.
#[derive(Clone, Copy)]
struct Room {
    /// Each of the recent prompts. The last one gets twice as much.
    prompt: usize,
    /// How many of those before, and how much of each.
    older: usize,
    brief: usize,
    said: usize,
    steps: usize,
    files: usize,
}

/// From all that is worth telling down to what any link has room for.
const ROOMS: [Room; 5] = [
    room(4000, 12, 300, 2000, 60, 40),
    room(1200, 6, 120, 800, 30, 20),
    room(600, 4, 80, 400, 20, 15),
    room(300, 2, 60, 200, 15, 10),
    room(120, 0, 60, 100, 8, 5),
];

const fn room(
    prompt: usize,
    older: usize,
    brief: usize,
    said: usize,
    steps: usize,
    files: usize,
) -> Room {
    Room {
        prompt,
        older,
        brief,
        said,
        steps,
        files,
    }
}

pub struct Handover {
    /// Who worked on it until now.
    pub tool: Tool,
    /// What the user wrote, in that order.
    prompts: Vec<String>,
    pub steps: Vec<Step>,
    /// The latest words of the assistant.
    said: Option<String>,
    /// Changed files in the folder, going from there. The latest come first.
    pub files: Vec<String>,
    /// Where the work goes on.
    pub folder: Option<String>,
    branch: Option<String>,
}

impl Handover {
    /// Read a whole log. The largest ones take about a second.
    pub fn read(tool: Tool, log: &Path) -> io::Result<Self> {
        let mut session = match tool {
            Tool::Codex => Session::codex(log, true),
            Tool::Claude => Session::claude(log, None, true),
        };
        let mut found = Self {
            tool,
            prompts: Vec::new(),
            steps: Vec::new(),
            said: None,
            files: Vec::new(),
            folder: None,
            branch: None,
        };
        let mut file = BufReader::with_capacity(1 << 20, File::open(log)?);
        let mut row = Vec::new();
        while file.read_until(b'\n', &mut row)? > 0 {
            // The last one may still be on its way.
            if let Ok(row) = serde_json::from_slice(&row) {
                session.take(&row);
                match tool {
                    Tool::Codex => found.codex(&row),
                    Tool::Claude => found.claude(&row, log),
                }
            }
            row.clear();
        }
        if tool == Tool::Codex {
            found.folder.clone_from(&session.project);
        }
        if let Some(folder) = found.folder.take() {
            let folder = folder.trim_start_matches(r"\\?\");
            let mut files: Vec<_> = session.work.files.iter().collect();
            files.sort_by(|(a, at), (b, bt)| (bt, a).cmp(&(at, b)));
            let mut seen = HashSet::new();
            let inside = files.iter().filter_map(|(file, _)| relative(folder, file));
            let once = inside.filter(|file| seen.insert(file.to_lowercase()));
            found.files = once.collect();
            found.folder = Some(folder.to_owned());
        }
        found.steps = session.work.steps;
        // A zero in it would be the end of the text for whoever pastes it.
        let steps = found.steps.iter_mut().filter_map(|step| step.text.as_mut());
        let texts = found.prompts.iter_mut().chain(&mut found.said).chain(steps);
        for text in texts {
            text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        }
        Ok(found)
    }

    fn claude(&mut self, row: &Value, log: &Path) {
        // Older versions wrote what helpers do into the same log.
        if row["isSidechain"] == true {
            return;
        }
        if let Some(cwd) = label(&row["cwd"]) {
            let place = claude::workplace(&cwd, log);
            self.folder = place.or_else(|| self.folder.take()).or(Some(cwd));
        }
        let branch = label(&row["gitBranch"]).filter(|name| name != "HEAD");
        self.branch = branch.or_else(|| self.branch.take());
        let message = &row["message"];
        match row["type"].as_str() {
            Some("user") => self.ask(claude_prompt(row)),
            // Written while the assistant was busy.
            Some("attachment") => {
                let queued = &row["attachment"];
                let own = queued["type"] == "queued_command"
                    && queued["commandMode"] == "prompt"
                    && queued["isMeta"] != true
                    && (queued["origin"].is_null() || queued["origin"]["kind"] == "human");
                if own {
                    self.ask(plain(text(&queued["prompt"])));
                }
            }
            Some("assistant") if message["model"] != NO_MODEL => {
                let words = blocks(&message["content"]).iter().rev();
                let last = words.filter_map(|b| label(&b["text"])).next();
                self.said = last.or_else(|| self.said.take());
            }
            _ => {}
        }
    }

    fn codex(&mut self, row: &Value) {
        let p = &row["payload"];
        if row["type"] == "session_meta" && self.branch.is_none() {
            self.branch = label(&p["git"]["branch"]);
        }
        if row["type"] != "event_msg" {
            return;
        }
        let item = &p["item"];
        match (p["type"].as_str(), item["type"].as_str()) {
            (Some("item_completed"), Some("UserMessage")) => self.ask(codex_prompt(item)),
            (Some("item_completed"), Some("AgentMessage")) => {
                let words = joined(blocks(&item["content"]));
                self.said = Some(words)
                    .filter(|s| !s.is_empty())
                    .or_else(|| self.said.take());
            }
            // So far as older versions wrote them.
            (Some("user_message"), _) => self.ask(label(&p["message"])),
            (Some("agent_message"), _) => {
                self.said = label(&p["message"]).or_else(|| self.said.take());
            }
            _ => {}
        }
    }

    /// The same words can stand in a log twice, once for the page and once for
    /// the model.
    fn ask(&mut self, prompt: Option<String>) {
        if let Some(prompt) = prompt
            && self.prompts.last() != Some(&prompt)
        {
            self.prompts.push(prompt);
        }
    }

    /// What the user wants, in the latest words that say so. "Go on" does not.
    pub fn goal(&self) -> Option<String> {
        let says = |prompt: &&String| {
            let brief = prompt.chars().count() <= 30;
            let nudges = ["继续", "接着", "可以", "好的", "ontinue", "o on", "esume"];
            !(brief && nudges.iter().any(|word| prompt.contains(word)))
        };
        let last = self.prompts.iter().rev().find(says);
        last.or(self.prompts.last()).map(|words| line(words))
    }

    /// The latest words of the assistant, in one line as well.
    pub fn said(&self) -> Option<String> {
        self.said.as_deref().map(line)
    }

    fn left(&self) -> bool {
        self.steps.iter().any(|step| step.stage != Stage::Done)
    }

    /// The longest text that fits. `why` is the reason to hand it over, `over`
    /// says that the last turn came to its end.
    pub fn write(
        &self,
        why: Option<&str>,
        over: bool,
        fits: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let mut texts = ROOMS.iter().map(|room| self.text(why, over, room));
        texts.find(|text| fits(text))
    }

    fn text(&self, why: Option<&str>, over: bool, room: &Room) -> String {
        let name = self.tool.name();
        let look = "先看一下改过的文件和 git 状态，确认现状，";
        let done = over && !self.left();
        let mut text = if done {
            format!("在 {name} 做过的基础上继续。{look}不要重做已完成的部分。\n")
        } else if self.left() {
            format!(
                "接着做 {name} 没做完的任务。{look}再从没做完的步骤继续，不要重做已完成的部分。\n"
            )
        } else {
            format!("接着做 {name} 没做完的任务。{look}再继续，不要重做已完成的部分。\n")
        };
        self.add_prompts(&mut text, room);
        self.add_steps(&mut text, room);
        if let Some(said) = &self.said {
            text += &format!("\n## {name} 最后说\n\n{}\n", cut(said.trim(), room.said));
        }
        if !self.files.is_empty() {
            text += "\n## 改过的文件（来自日志，不含命令改的）\n\n";
            for file in self.files.iter().take(room.files) {
                text += &format!("- {}\n", code(file));
            }
            if self.files.len() > room.files {
                text += &format!("- 等 {} 个\n", self.files.len());
            }
        }
        let mut facts = Vec::new();
        facts.extend(why.map(|why| format!("停下的原因：{why}\n")));
        let named = |what, name: &String| format!("{what}：{}\n", code(name));
        facts.extend(self.folder.as_ref().map(|dir| named("项目目录", dir)));
        facts.extend(self.branch.as_ref().map(|name| named("分支", name)));
        if !facts.is_empty() {
            text.push('\n');
            text += &facts.concat();
        }
        if done {
            text += "\n接下来要做的是：";
        }
        text
    }

    fn add_prompts(&self, text: &mut String, room: &Room) {
        let all = self.prompts.len();
        if all == 0 {
            return;
        }
        *text += "\n## 我的要求";
        *text += if all > 1 {
            "（从早到晚，以最后一条为准）\n\n"
        } else {
            "\n\n"
        };
        let recent = all.saturating_sub(RECENT);
        let older = recent.saturating_sub(room.older);
        for (i, prompt) in self.prompts.iter().enumerate() {
            // The first one says what it is all about.
            if i > 0 && i < older {
                continue;
            }
            if i > 1 && i == older {
                *text += &format!("   （省略 {} 条）\n", older - 1);
            }
            let words = if i < recent {
                cut(&line(prompt), room.brief).into_owned()
            } else {
                let share = if i + 1 == all { 2 } else { 1 };
                cut(prompt.trim(), share * room.prompt).replace('\n', "\n   ")
            };
            *text += &format!("{}. {words}\n", i + 1);
        }
    }

    fn add_steps(&self, text: &mut String, room: &Room) {
        if self.steps.is_empty() {
            return;
        }
        *text += "\n## 进展\n\n";
        // What is done can be left out first.
        let open = self.steps.iter().position(|s| s.stage != Stage::Done);
        let open = open.unwrap_or(self.steps.len());
        let skip = self.steps.len().saturating_sub(room.steps).min(open);
        if skip > 0 {
            *text += &format!("- [x] 前 {skip} 步\n");
        }
        for (i, step) in self.steps.iter().enumerate().skip(skip).take(room.steps) {
            let mark = if step.stage == Stage::Done { "x" } else { " " };
            let words = step.text.as_deref().unwrap_or_default();
            *text += &format!("- [{mark}] 第 {} 步 {}", i + 1, cut(words, 80));
            *text += if step.stage == Stage::Doing {
                "（做到这一步）\n"
            } else {
                "\n"
            };
        }
        if self.steps.len() > skip + room.steps {
            *text += &format!("- [ ] 等 {} 步\n", self.steps.len());
        }
    }
}

/// All of it in one line. Next to a full-width mark there is no need for a space.
fn line(text: &str) -> String {
    const MARKS: &[char] = &[
        '，', '。', '、', '；', '：', '！', '？', '（', '）', '“', '”',
    ];
    let mut line = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !line.is_empty() && !line.ends_with(MARKS) && !word.starts_with(MARKS) {
            line.push(' ');
        }
        line += word;
    }
    line
}

/// A name that stays as it is where the text is shown with its formatting:
/// `__init__.py` would turn bold, and `\.` lose its first half.
fn code(name: &str) -> String {
    if name.contains('`') {
        format!("`` {name} ``")
    } else {
        format!("`{name}`")
    }
}

fn cut(text: &str, length: usize) -> Cow<'_, str> {
    match text.char_indices().nth(length) {
        Some((end, _)) => format!("{}……（已截短）", text[..end].trim_end()).into(),
        None => text.into(),
    }
}

/// Take out what the program put into a prompt for the model.
fn plain(prompt: &str) -> Option<String> {
    const NOTE: (&str, &str) = ("<system-reminder>", "</system-reminder>");
    let (mut rest, mut words) = (prompt, String::new());
    while let Some((before, note)) = rest.split_once(NOTE.0) {
        words += before;
        rest = note.split_once(NOTE.1).map_or("", |(_, after)| after);
    }
    words += rest;
    let words = words.trim();
    (!words.is_empty()).then(|| words.to_owned())
}

/// What stands between two tags.
fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
}

fn claude_prompt(row: &Value) -> Option<String> {
    let content = &row["message"]["content"];
    let parts = blocks(content);
    let own = row["isMeta"] != true
        && row["isCompactSummary"] != true
        && row["promptSource"] != "system"
        && !parts.iter().any(|b| b["type"] == "tool_result");
    if !own {
        return None;
    }
    let words = content
        .as_str()
        .map_or_else(|| joined(parts), str::to_owned);
    let words = plain(&words)?;
    // A command that the user typed can come with a wish.
    if let Some(name) = inside(&words, "command-name") {
        let wish = inside(&words, "command-args").filter(|wish| !wish.is_empty())?;
        return Some(format!("{name} {wish}"));
    }
    let notes = [
        "[Request interrupted by user",
        "<task-notification>",
        "<local-command-",
        "<bash-",
        "<side-sessions-event",
        "<ci-monitor-event",
    ];
    if notes.iter().any(|note| words.starts_with(note)) {
        return None;
    }
    match parts.iter().filter(|b| b["type"] == "image").count() {
        0 => Some(words),
        n => Some(format!("{words}\n（原来附了 {n} 张图片，没有带过来）")),
    }
}

fn joined(parts: &[Value]) -> String {
    let texts = parts.iter().filter_map(|part| part["text"].as_str());
    texts.collect::<Vec<_>>().join("\n").trim().to_owned()
}

fn codex_prompt(item: &Value) -> Option<String> {
    let parts = blocks(&item["content"]);
    let words = joined(parts);
    if let Some(reply) = inside(&words, "send_user_message_question_reply") {
        let answers: Vec<Value> = serde_json::from_str(reply).ok()?;
        let line = |a: &Value| {
            Some(format!(
                "{} → {}",
                label(&a["question"])?,
                label(&a["answer"])?
            ))
        };
        let lines: Vec<_> = answers.iter().filter_map(line).collect();
        return (!lines.is_empty()).then(|| format!("回答它的问题：{}", lines.join("；")));
    }
    // Files and marked passages come first, under headings of their own.
    let (before, words) = match words.split_once("## My request:") {
        Some((before, request)) => (before, request.trim()),
        None => ("", words.as_str()),
    };
    let named = before.lines().filter_map(|line| line.strip_prefix("## "));
    let mut files: Vec<_> = named
        .filter_map(|line| Some(line.split_once(": ")?.1.trim()))
        .collect();
    for part in parts.iter().filter(|part| part["type"] == "local_image") {
        let path = part["path"].as_str().unwrap_or_default();
        let same = |file: &&str| file.replace('/', "\\") == path.replace('/', "\\");
        if !path.is_empty() && !files.iter().any(same) {
            files.push(path);
        }
    }
    let files = (!files.is_empty()).then(|| format!("（附带的文件：{}）", files.join("、")));
    let words = Some(words.to_owned()).filter(|words| !words.is_empty());
    match (words, files) {
        (Some(words), Some(files)) => Some(format!("{words}\n{files}")),
        (words, files) => words.or(files),
    }
}
