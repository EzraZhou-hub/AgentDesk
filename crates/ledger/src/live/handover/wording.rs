//! The text that goes over: what is wanted now and how far it has come, then
//! everything that led there.
use super::{Answer, Handover, More, Request, Round};
use crate::{Tool, live::steps::Stage};
use std::{borrow::Cow, iter, path::PathBuf};

/// How much there is room for: characters, or items of a list.
struct Room {
    /// The latest request, and the last thing that was added to it.
    request: usize,
    /// What was added to one request or settled in between.
    more: usize,
    /// The latest answer, and the one before it.
    answer: usize,
    before: usize,
    /// Earlier requests, and everything that is told in short.
    rounds: usize,
    brief: usize,
    /// Each part of the summary, and whether there is any for what went wrong.
    part: usize,
    errors: bool,
    steps: usize,
    files: usize,
}

const ALL: Room = Room {
    request: 4000,
    more: 20,
    answer: 1500,
    before: 1500,
    rounds: 20,
    brief: 300,
    part: 4000,
    errors: true,
    steps: 60,
    files: 40,
};

/// What goes first if there is not enough room, down to what any link can take.
const LESS: [fn(&mut Room); 22] = [
    |room| (room.rounds, room.files) = (8, 20),
    |room| room.before = 500,
    |room| room.errors = false,
    |room| room.brief = 160,
    |room| room.answer = 1000,
    |room| room.rounds = 4,
    |room| (room.part, room.steps, room.more) = (1000, 30, 8),
    |room| (room.before, room.brief) = (300, 100),
    |room| room.answer = 600,
    |room| room.request = 2000,
    |room| room.rounds = 2,
    |room| room.part = 0,
    |room| (room.request, room.more) = (1200, 4),
    |room| (room.steps, room.files) = (15, 10),
    |room| (room.answer, room.before, room.brief) = (400, 150, 80),
    |room| room.request = 800,
    |room| room.rounds = 0,
    |room| (room.request, room.more) = (500, 2),
    |room| (room.answer, room.steps, room.files) = (240, 8, 5),
    |room| (room.request, room.brief) = (350, 60),
    |room| (room.answer, room.before) = (90, 60),
    |room| (room.request, room.more, room.brief) = (160, 1, 50),
];

/// A reply of this length does not say much without its question.
const SHORT: usize = 30;
/// This one says nothing without it.
const BARE: usize = 6;

/// Words that only say to go on, and those that come with them. Longer ones
/// come before those that are a part of them.
const GO_ON: [&str; 9] = [
    "从中断的地方继续",
    "continue from where you left off",
    "继续",
    "接着",
    "continue",
    "go on",
    "resume",
    "keep going",
    "carry on",
];
const YES: [&str; 12] = [
    "刚才工作时出了点问题",
    "好的",
    "可以",
    "请",
    "吧",
    "做",
    "好",
    "行",
    "嗯",
    "ok",
    "yes",
    "please",
];

/// The headings in the summaries of Claude Code. How they are marked differs.
const HEADS: [&str; 10] = [
    "Primary Request and Intent",
    "Key Technical Concepts",
    "Files and Code Sections",
    "Errors and fixes",
    "Problem Solving",
    "All user messages",
    "Pending Tasks",
    "Current Work",
    "Optional Next Step",
    "Next Step",
];

impl Handover {
    /// What the user wants, and what was added to it last. Going on is only a
    /// request if there is nothing else.
    fn wanted(&self) -> Option<(&Request, Option<&Request>)> {
        let found = self.rounds.iter().rev().find_map(Round::wanted);
        found.or_else(|| Some((self.rounds.last()?.latest(), None)))
    }

    /// What the user wants, in one line.
    pub fn goal(&self) -> Option<String> {
        Some(self.wanted()?.0.brief(usize::MAX))
    }

    /// What was added to it last, in one line as well.
    pub fn added(&self) -> Option<String> {
        Some(self.wanted()?.1?.brief(usize::MAX))
    }

    /// The latest words of the assistant, in one line as well.
    pub fn said(&self) -> Option<String> {
        let before = || self.rounds.last()?.before.words.as_ref();
        self.said.as_ref().or_else(before).map(|words| line(words))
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
        let mut page = Page {
            of: self,
            who: match self.tool {
                Tool::Codex => "Codex",
                Tool::Claude => "Claude",
            },
            done: over && !self.left(),
            room: ALL,
            text: String::new(),
        };
        let mut less = LESS.iter();
        loop {
            page.fill(why);
            if fits(&page.text) {
                return Some(page.text);
            }
            less.next()?(&mut page.room);
        }
    }
}

struct Page<'a> {
    of: &'a Handover,
    /// Whose words are told.
    who: &'static str,
    /// Nothing is left to do, so what comes next is up to the user.
    done: bool,
    room: Room,
    text: String,
}

impl Page<'_> {
    fn fill(&mut self, why: Option<&str>) {
        let (name, who) = (self.of.tool.name(), self.who);
        let look = "先看一下改过的文件和 git 状态，确认现状，";
        let (task, next) = if self.done {
            (format!("在 {name} 做过的基础上继续"), "")
        } else if self.of.left() {
            (
                format!("接着做 {name} 没做完的任务"),
                "再从没做完的步骤继续，",
            )
        } else {
            (format!("接着做 {name} 没做完的任务"), "再继续，")
        };
        self.text = format!(
            "{task}。{look}{next}不要重做已完成的部分。\n\
            下面摘自它的会话日志。标着 {who} 的是它的原话，里面的「你」是我，「我」是它。\n"
        );
        self.add_facts(why);
        self.add_request();
        self.add_state();
        self.add_before();
        self.add_history();
        self.add_summary();
        if self.done {
            self.text += "\n接下来要做的是：";
        }
        // A zero in it would be the end of the text for whoever pastes it.
        self.text
            .retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    }

    fn add_facts(&mut self, why: Option<&str>) {
        let named = |what, name: &String| format!("{what}：{}\n", code(name));
        let folder = self.of.folder.as_ref().map(|dir| named("项目目录", dir));
        let branch = self.of.branch.as_ref().map(|name| named("分支", name));
        let why = why.map(|why| format!("停下的原因：{why}\n"));
        let facts: String = folder.into_iter().chain(branch).chain(why).collect();
        if !facts.is_empty() {
            self.text += &format!("\n{facts}");
        }
    }

    fn add_request(&mut self) {
        let Some(round) = self.of.rounds.last() else {
            return;
        };
        let (who, room, request) = (self.who, &self.room, &round.request);
        let title = if self.done {
            "我最近的要求"
        } else {
            "现在要做的"
        };
        let added = |more: &More| matches!(more, More::Added(_));
        let last = round.more.iter().rposition(added);
        let order = last.map_or("", |_| "（前后不一致时，以后说的为准）");
        let mut text = format!("\n## {title}{order}\n\n");
        let ask = round.before.ask.as_deref();
        let ask = ask.filter(|_| request.chosen || request.length() <= BARE);
        if let Some(ask) = ask {
            text += &format!("{who} 问：{}\n", line(ask));
        }
        if ask.is_some() || request.chosen {
            text += &format!("{}：{}", request.by(), request.brief(room.request));
        } else {
            text += &quote(&request.words, room.request);
        }
        text += &request.pictures(true);
        text += "\n";
        let skipped = round.more.len().saturating_sub(room.more);
        if skipped > 0 {
            text += &format!("\n（省略 {skipped} 条）\n");
        }
        for (i, more) in round.more.iter().enumerate().skip(skipped) {
            // The last word counts the most.
            let size = if Some(i) == last {
                room.request
            } else {
                room.brief
            };
            text += &match more {
                More::Added(added) => {
                    let words = quote(&added.words, size);
                    format!("\n我又补充：{words}{}\n", added.pictures(true))
                }
                More::Settled(..) => format!("\n{}\n", self.brief(more)),
            };
        }
        self.text += &text;
    }

    fn add_state(&mut self) {
        let (of, who, room) = (self.of, self.who, &self.room);
        let mut text = self.steps();
        if let Some(words) = of.answer.whole().filter(|_| of.answered()) {
            text += &format!("{who} 的回答：\n\n{}\n\n", quote(words, room.answer));
            if let Some(ask) = &of.answer.ask {
                text += &format!("{who} 问：{}\n", line(ask));
            }
        } else if let Some(words) = &of.said {
            let words = line(words);
            let words = cut(&words, room.answer.min(600));
            text += &format!("{who} 停下前最后说：{words}\n");
        }
        if !of.files.is_empty() {
            text += "这一轮改过的文件（不含命令改的）：\n\n";
            text += &list(&of.files, room.files);
        } else if of.folder.is_some() {
            text += "这一轮还没有改过项目里的文件（不含命令改的）。\n";
        }
        if !text.is_empty() {
            let title = if self.done { "结果" } else { "做到哪了" };
            self.text += &format!("\n## {title}\n\n{text}");
        }
    }

    fn steps(&self) -> String {
        let (steps, room) = (&self.of.steps, self.room.steps);
        let mut text = String::new();
        if steps.is_empty() {
            return text;
        }
        if !self.of.listed {
            text += "这些步骤是提这个要求之前列的：\n\n";
        }
        // What is done can be left out first.
        let open = steps.iter().position(|step| step.stage != Stage::Done);
        let open = open.unwrap_or(steps.len());
        let skipped = steps.len().saturating_sub(room).min(open);
        if skipped > 0 {
            text += &format!("- [x] 前 {skipped} 步\n");
        }
        for (i, step) in steps.iter().enumerate().skip(skipped).take(room) {
            let mark = if step.stage == Stage::Done { "x" } else { " " };
            let words = line(step.text.as_deref().unwrap_or_default());
            let words = cut(&words, self.room.brief.min(80));
            text += &format!("- [{mark}] 第 {} 步 {words}", i + 1);
            text += if step.stage == Stage::Doing {
                "（做到这一步）\n"
            } else {
                "\n"
            };
        }
        if steps.len() > skipped + room {
            text += &format!("- [ ] 等 {} 步\n", steps.len());
        }
        text + "\n"
    }

    /// The answer that led to the latest request.
    fn add_before(&mut self) {
        let before = self.of.rounds.last().and_then(|r| r.before.whole());
        let Some(words) = before else {
            return;
        };
        let latest = !self.of.answered();
        let room = if latest {
            self.room.answer
        } else {
            self.room.before
        };
        let words = quote(words, room);
        self.text += &format!("\n## 我提这个要求之前，{} 的回答\n\n{words}\n", self.who);
    }

    fn add_history(&mut self) {
        let mut text = String::new();
        if let Some((_, [first, rounds @ ..])) = self.of.rounds.split_last() {
            // The first one says what it is all about.
            text += &format!("1. {}\n", self.exchange(first));
            let skipped = rounds.len().saturating_sub(self.room.rounds);
            if skipped > 0 {
                text += &format!("   （中间省略 {skipped} 次）\n");
            }
            for (i, round) in rounds.iter().enumerate().skip(skipped) {
                text += &format!("{}. {}\n", i + 2, self.exchange(round));
            }
        }
        if !self.of.earlier.is_empty() {
            let files = list(&self.of.earlier, self.room.files);
            let gap = if text.is_empty() { "" } else { "\n" };
            text += &format!("{gap}更早改过、现在还在的文件（不含命令改的）：\n\n{files}");
        }
        if !text.is_empty() {
            self.text += &format!("\n## 更早的经过（都已经处理过，只供了解）\n\n{text}");
        }
    }

    /// What the assistant had said and what the user made of it, as one item of
    /// a list.
    fn exchange(&self, round: &Round) -> String {
        let (who, room, request) = (self.who, &self.room, &round.request);
        let mut lines = Vec::new();
        let mut said = round.before.brief(room.brief);
        let ask = round.before.ask.as_deref();
        if let Some(ask) = ask.filter(|_| request.chosen || request.length() <= SHORT) {
            said = line(&format!("{said} {}", cut(ask, room.brief)));
        }
        if !said.is_empty() {
            lines.push(format!("{who}：{said}"));
        }
        let (by, words) = (request.by(), request.brief(room.brief));
        lines.push(format!("{by}：{words}{}", request.pictures(false)));
        let skipped = round.more.len().saturating_sub(room.more);
        if skipped > 0 {
            lines.push(format!("（省略 {skipped} 条）"));
        }
        lines.extend(round.more.iter().skip(skipped).map(|more| self.brief(more)));
        lines.join("\n   ")
    }

    fn brief(&self, more: &More) -> String {
        let brief = |words: &str| cut(&line(words), self.room.brief).into_owned();
        match more {
            More::Added(request) => {
                let words = request.brief(self.room.brief);
                format!("我又补充：{words}{}", request.pictures(false))
            }
            More::Settled(question, answer) => {
                let (question, answer) = (brief(question), brief(answer));
                format!("{} 问：{question} → 我选：{answer}", self.who)
            }
        }
    }

    fn add_summary(&mut self) {
        let Some(summary) = &self.of.summary else {
            return;
        };
        // What it was about to do then is over once the turn is.
        let ahead = summary.fresh && !self.done;
        // The first request in a log can take up one that is not in there.
        let begun = self.of.continued && self.of.rounds.len() < 2;
        let parts: [(_, _, &[&str]); 3] = [
            ("任务背景", !ahead || begun, &["Primary Request and Intent"]),
            ("下一步的打算", ahead, &["Optional Next Step", "Next Step"]),
            ("踩过的坑", ahead && self.room.errors, &["Errors and fixes"]),
        ];
        let parts = parts.iter().filter(|part| part.1 && self.room.part > 0);
        let parts = parts.filter_map(|(title, _, heads)| {
            let words = part(&summary.words, heads)?;
            let words = quote(&words, self.room.part);
            Some(format!("\n### {title}\n\n{words}\n"))
        });
        let parts: String = parts.collect();
        if parts.is_empty() {
            return;
        }
        let at = summary.at.map(|at| at.format("%-m 月 %-d 日 %H:%M 写的，"));
        let at = at.map(|at| at.to_string()).unwrap_or_default();
        let order = if ahead {
            "和上面的进度对不上时，以上面的为准。"
        } else {
            ""
        };
        self.text += &format!(
            "\n## {} 自己写的总结（{at}摘录）\n\n\
            里面提到的工具和子任务是它那边的，用不上就跳过。{order}\n{parts}",
            self.who
        );
    }
}

impl Round {
    /// The first and the last words that say more than to go on.
    fn wanted(&self) -> Option<(&Request, Option<&Request>)> {
        let all = iter::once(&self.request).chain(self.added());
        let mut all = all.filter(|request| !agrees(&request.words));
        Some((all.next()?, all.next_back()))
    }
}

impl Request {
    fn by(&self) -> &'static str {
        if self.chosen { "我选" } else { "我" }
    }

    fn length(&self) -> usize {
        self.words.chars().count()
    }

    fn brief(&self, room: usize) -> String {
        let button = self.words.split_once('\n').filter(|_| self.chosen);
        let words = match button {
            Some((label, below)) => {
                let below = line(below);
                format!(
                    "{}（按钮说明：{}）",
                    line(label),
                    below.trim_end_matches('。')
                )
            }
            None => line(&self.words),
        };
        cut(&words, room).into_owned()
    }

    /// `open` says that they may still be needed.
    fn pictures(&self, open: bool) -> String {
        let n = self.pictures;
        if n == 0 {
            return String::new();
        }
        if !open {
            return format!("（附了 {n} 张图片）");
        }
        let there = self.places.iter().filter(|place| place.exists());
        let there: Vec<_> = there.map(PathBuf::as_path).collect();
        let names: Vec<_> = there.iter().map(|p| code(&p.to_string_lossy())).collect();
        let places = if names.is_empty() {
            "，没有带过来".to_owned()
        } else {
            format!("：{}", names.join("、"))
        };
        let below = if self.words.is_empty() { "" } else { "\n" };
        format!("{below}（附了 {n} 张图片{places}）")
    }
}

impl Answer {
    /// How it ended: in the words of the box, or else in its first paragraph.
    fn brief(&self, room: usize) -> String {
        let words = self.words.as_deref().unwrap_or_default();
        let blank = |words: &&str| words.trim().is_empty() || is_heading(words);
        let first = words.lines().skip_while(blank);
        let first: Vec<_> = first.take_while(|words| !blank(words)).collect();
        let words = match &self.recap {
            Some(recap) => line(recap),
            None if first.is_empty() => line(words),
            None => line(&first.join("\n")),
        };
        cut(&words, room).into_owned()
    }
}

/// Whether a prompt says nothing more than yes, or to go on.
fn agrees(prompt: &str) -> bool {
    let mut rest = prompt.to_lowercase();
    for word in GO_ON.iter().chain(&YES) {
        rest = rest.replace(word, "");
    }
    !rest.contains(char::is_alphanumeric)
}

/// Whether it only says to go on. With anything else in it, it is a request.
pub(super) fn goes_on(prompt: &str) -> bool {
    let words = prompt.to_lowercase();
    agrees(prompt) && GO_ON.iter().any(|word| words.contains(word))
}

/// The parts of a summary that stand below one of these headings.
fn part(summary: &str, heads: &[&str]) -> Option<String> {
    // Behind it Claude Code tells the model what to do with it.
    let end = summary.find("\nIf you need specific details from before compaction");
    let summary = &summary[..end.unwrap_or(summary.len())];
    let mut inside = false;
    let mut found = Vec::new();
    for row in summary.lines() {
        if let Some((head, rest)) = head(row) {
            inside = found.is_empty() && heads.contains(&head);
            // It can go on in the same line.
            let rest = rest.strip_prefix(':').filter(|_| inside);
            found.extend(rest.map(|rest| rest.trim_matches([' ', '*'])));
        } else if inside {
            found.push(row);
        }
    }
    let words = flush(&found);
    (!words.is_empty()).then_some(words)
}

/// These rows without the indentation that they share, so that the items of a
/// list stay on one level.
fn flush(rows: &[&str]) -> String {
    let indent = |row: &&str| row.len() - row.trim_start_matches([' ', '\t']).len();
    let filled = rows.iter().filter(|row| !row.trim().is_empty());
    let shared = filled.map(indent).min().unwrap_or(0);
    let rows = rows.iter().map(|row| row.get(shared..).unwrap_or_default());
    rows.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// The heading in a line, and what stands behind it.
fn head(row: &str) -> Option<(&'static str, &str)> {
    let mark = |c: char| c.is_ascii_digit() || " \t#*.)\\".contains(c);
    let name = row.trim_start_matches(mark);
    // Without any mark it is a sentence, and with more words behind it as well.
    HEADS
        .into_iter()
        .filter(|_| name.len() < row.len())
        .find_map(|head| {
            let (start, rest) = name.split_at_checked(head.len())?;
            let rest = rest.trim_start_matches([' ', '*']);
            let same = start.eq_ignore_ascii_case(head);
            (same && !rest.starts_with(char::is_alphanumeric)).then_some((head, rest))
        })
}

fn is_heading(row: &str) -> bool {
    let row = row.trim_start();
    let rest = row.trim_start_matches('#');
    (1..=6).contains(&(row.len() - rest.len())) && rest.starts_with(' ')
}

fn is_fence(row: &&str) -> bool {
    row.trim_start().starts_with("```")
}

/// The words of somebody as a part of this text: their headings go below those
/// here, and no block of code stays open. A long one loses its middle.
fn quote(words: &str, room: usize) -> String {
    let words = words.trim();
    let all = words.chars().count();
    if all <= room {
        return piece(words, false);
    }
    let (end, start) = (room - room / 3, all - room / 3);
    let place = |n| {
        words
            .char_indices()
            .nth(n)
            .map_or(words.len(), |(at, _)| at)
    };
    let (end, start) = (place(end), place(start));
    let open = words[..start].lines().filter(is_fence).count() % 2 == 1;
    let (first, last) = (piece(&words[..end], false), piece(&words[start..], open));
    format!("{first}\n\n……（中间省略了 {} 个字）\n\n{last}", all - room)
}

/// `open` says that it begins in a block of code.
fn piece(words: &str, mut open: bool) -> String {
    let mut rows = Vec::new();
    if open {
        rows.push(Cow::Borrowed("```"));
    }
    for row in words.trim_end().lines() {
        if is_fence(&row) {
            open = !open;
        }
        rows.push(if !open && is_heading(row) {
            let (indent, name) = row.split_at(row.len() - row.trim_start().len());
            format!("{indent}####{}", name.trim_start_matches('#')).into()
        } else {
            row.into()
        });
    }
    if open {
        rows.push("```".into());
    }
    rows.join("\n")
}

fn list(files: &[String], room: usize) -> String {
    let names = files.iter().take(room);
    let mut text: String = names.map(|file| format!("- {}\n", code(file))).collect();
    if files.len() > room {
        text += &format!("- 等 {} 个\n", files.len());
    }
    text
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
        line.extend(word.chars().filter(|c| !c.is_control()));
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

fn cut(text: &str, room: usize) -> Cow<'_, str> {
    match text.char_indices().nth(room) {
        Some((end, _)) => format!("{}……（已截短）", text[..end].trim_end()).into(),
        None => text.into(),
    }
}
