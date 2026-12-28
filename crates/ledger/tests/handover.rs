use agentdesk_ledger::{Tool, live::Handover};
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tempfile::TempDir;

/// A log with one row a second.
struct Log {
    tmp: TempDir,
    path: PathBuf,
    cwd: String,
    rows: Vec<Value>,
}

impl Log {
    fn new(folder: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(folder).join("a.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        Self {
            tmp,
            path,
            cwd: r"D:\work\desk\src".into(),
            rows: Vec::new(),
        }
    }

    fn row(&mut self, mut row: Value) {
        let (minute, second) = (self.rows.len() / 60, self.rows.len() % 60);
        row["timestamp"] = format!("2026-12-15T10:{minute:02}:{second:02}+08:00").into();
        self.rows.push(row);
    }

    fn read(&self, tool: Tool) -> Handover {
        let rows = self.rows.iter().map(|row| format!("{row}\n"));
        fs::write(&self.path, rows.collect::<String>()).unwrap();
        let found = Handover::read(tool, &self.path).unwrap();
        assert!(self.tmp.path().exists());
        found
    }

    // As Claude Code writes them.
    fn claude(&mut self, kind: &str, content: Value, stop: Option<&str>) {
        self.row(
            json!({"type": kind, "cwd": self.cwd, "gitBranch": "login", "message": {"role": kind,
            "content": content, "model": "claude-opus-5-6", "stop_reason": stop}}),
        );
    }
    fn prompt(&mut self, text: &str) {
        self.claude("user", json!(text), None);
    }
    /// While it is busy.
    fn queued(&mut self, kind: &str, text: &str) {
        self.row(
            json!({"type": "attachment", "attachment": {"type": "queued_command",
            "commandMode": "prompt", "origin": {"kind": kind}, "prompt": text}}),
        );
    }
    fn says(&mut self, text: &str) {
        let words = json!([{"type": "text", "text": text}]);
        self.claude("assistant", words, None);
    }
    /// The last words of a turn.
    fn ends(&mut self, text: &str) {
        let words = json!([{"type": "text", "text": text}]);
        self.claude("assistant", words, Some("end_turn"));
    }
    fn did(&mut self, name: &str, input: Value) {
        let id = format!("call-{}", self.rows.len());
        let call = json!({"type": "tool_use", "id": id, "name": name, "input": input});
        self.claude("assistant", json!([call]), Some("tool_use"));
        let result = json!({"type": "tool_result", "tool_use_id": id, "content": "secret-5967"});
        self.claude("user", json!([result]), None);
    }
    fn edits(&mut self, file: &str) {
        self.did("Edit", json!({"file_path": file}));
    }
    fn plans(&mut self, steps: &[(&str, &str)]) {
        let items = steps.iter();
        let items = items.map(|(status, text)| json!({"content": text, "status": status}));
        let items: Vec<_> = items.collect();
        self.did("mcp__ccd_turn__update_plan", json!({"items": items}));
    }
    /// What the desktop app shows below a finished turn.
    fn sums_up(&mut self, recap: &str, ask: &str, actions: Value) {
        let input = json!({"recap": recap, "ask": ask, "actions": actions});
        self.did("mcp__ccd_turn__wrap_up", input);
    }
    fn compacts(&mut self, summary: &str) {
        self.row(
            json!({"type": "user", "isCompactSummary": true, "message": {"content": summary}}),
        );
    }

    // As Codex does.
    fn event(&mut self, payload: Value) {
        self.row(json!({"type": "event_msg", "payload": payload}));
    }
    fn item(&mut self, item: Value) {
        self.event(json!({"type": "item_completed", "item": item}));
    }
    fn wants(&mut self, text: &str) {
        let content = json!([{"type": "text", "text": text}]);
        self.item(json!({"type": "UserMessage", "content": content}));
    }
    fn answers(&mut self, phase: &str, text: &str) {
        let content = json!([{"type": "Text", "text": text}]);
        self.item(json!({"type": "AgentMessage", "phase": phase, "content": content}));
    }
    fn patches(&mut self, files: &[&str]) {
        let mut changes = json!({});
        for file in files {
            changes[file] = json!({"type": "update"});
        }
        self.item(json!({"type": "FileChange", "status": "completed", "changes": changes}));
    }
}

fn all(found: &Handover, why: Option<&str>, over: bool) -> String {
    found.write(why, over, |_| true).unwrap()
}

/// The text about a session of Claude Code that was cut off.
fn told(log: &Log) -> String {
    all(&log.read(Tool::Claude), None, false)
}

/// What stands below a heading that starts like this.
fn part<'a>(text: &'a str, heading: &str) -> &'a str {
    let found = text.split_once(&format!("\n## {heading}"));
    let (_, rest) = found.unwrap_or_else(|| panic!("no {heading:?} in {text}"));
    let (_, rest) = rest.split_once("\n\n").unwrap();
    rest.split("\n## ").next().unwrap().trim_end()
}

#[test]
fn a_session_that_was_cut_off_is_told_from_its_log() {
    let mut log = Log::new("D--work-desk");
    log.prompt("<system-reminder>\nsecret-5967\n</system-reminder>\n导出改成 CSV\n要带表头");
    log.row(json!({"type": "user", "isMeta": true, "message": {"content": "secret-5967"}}));
    log.row(json!({"type": "user", "isSidechain": true, "message": {"content": "secret-5967"}}));
    log.edits(r"D:\work\desk\gone.ts");
    log.says("还差收尾。");
    let actions = json!([{"label": "改登录页", "line": "加上错误提示，失败后能重试。"}, {"action": "commit"}]);
    log.sums_up("导出改成 CSV 了，带表头。", "下一步做什么？", actions);
    log.ends("改好了。\n\n两种编码都试过。");
    log.prompt("改登录页\n加上错误提示，失败后能重试。");
    log.row(json!({"type": "user", "promptSource": "system",
        "message": {"content": "<task-notification>secret-5967</task-notification>"}}));
    let steps = ["读代码", "改登录页", "跑测试"];
    log.plans(&[
        ("in_progress", steps[0]),
        ("pending", steps[1]),
        ("pending", steps[2]),
    ]);
    log.did("Read", json!({"file_path": r"D:\work\desk\read.ts"}));
    log.edits(r"D:\work\desk\src\auth.ts");
    log.edits(r"D:\elsewhere\secret-5967.ts");
    log.did("mcp__ccd_turn__update_plan", json!({"advance": true}));
    log.did("Write", json!({"file_path": "d:/Work/desk/src/Login.tsx"}));
    log.says("登录页改好了，\n正在跑测试。");
    log.did("Bash", json!({"command": "secret-5967"}));
    log.row(
        json!({"type": "assistant", "message": {"model": "<synthetic>",
        "content": [{"type": "text", "text": "secret-5967"}]}}),
    );

    let found = log.read(Tool::Claude);
    assert_eq!(found.folder.as_deref(), Some(r"D:\work\desk"));
    assert_eq!(found.files, [r"src\Login.tsx", r"src\auth.ts"]);
    assert_eq!(found.said().as_deref(), Some("登录页改好了，正在跑测试。"));
    let goal = "改登录页（按钮说明：加上错误提示，失败后能重试）";
    assert_eq!(found.goal().as_deref(), Some(goal));
    let expected = "\
接着做 Claude Code 没做完的任务。先看一下改过的文件和 git 状态，确认现状，再从没做完的步骤继续，不要重做已完成的部分。
下面摘自它的会话日志。标着 Claude 的是它的原话，里面的「你」是我，「我」是它。

项目目录：`D:\\work\\desk`
分支：`login`
停下的原因：额度已用完，14:30 重置

## 现在要做的

Claude 问：下一步做什么？
我选：改登录页（按钮说明：加上错误提示，失败后能重试）

## 做到哪了

- [x] 第 1 步 读代码
- [ ] 第 2 步 改登录页（做到这一步）
- [ ] 第 3 步 跑测试

Claude 停下前最后说：登录页改好了，正在跑测试。
这一轮改过的文件（不含命令改的）：

- `src\\Login.tsx`
- `src\\auth.ts`

## 我提这个要求之前，Claude 的回答

改好了。

两种编码都试过。

## 更早的经过（都已经处理过，只供了解）

1. 我：导出改成 CSV 要带表头
";
    assert_eq!(all(&found, Some("额度已用完，14:30 重置"), false), expected);
}

#[test]
fn a_session_of_codex_is_told_without_what_the_app_adds() {
    let mut log = Log::new("sessions");
    log.row(
        json!({"type": "session_meta", "payload": {"id": "a", "cwd": r"D:\work\desk",
        "git": {"branch": "main"}}}),
    );
    log.event(json!({"type": "task_started", "turn_id": "1"}));
    log.row(
        json!({"type": "response_item", "payload": {"type": "message", "role": "user",
        "content": [{"type": "input_text", "text": "secret-5967"}]}}),
    );
    log.wants("修好导出");
    log.answers("commentary", "先看代码");
    log.answers("final_answer", "## 结果\n\n导出修好了。\n\n原因是编码。");
    log.event(json!({"type": "task_complete", "turn_id": "1"}));
    log.event(json!({"type": "task_started", "turn_id": "2"}));
    let marked = "\n# Files mentioned by the user:\n\n## a.png: D:/pics/a.png\nImage size: 5\n\n\
        # Response annotations:\n<response-annotations>\nsecret-5967\n</response-annotations>\n\n\
        ## My request:\n标题也改一下\n";
    let content = json!([{"type": "text", "text": marked},
        {"type": "local_image", "path": r"D:\pics\a.png"},
        {"type": "local_image", "path": r"D:\pics\b.png"}]);
    log.item(json!({"type": "UserMessage", "content": content}));
    log.answers("commentary", "先看标题在哪里。");
    let reply = json!([{"questionItemId": "x", "question": "用哪种格式？", "answer": "CSV"}]);
    log.wants(&format!(
        "<send_user_message_question_reply>\n{reply}\n</send_user_message_question_reply>"
    ));
    log.patches(&[r"D:\work\desk\src\title.ts", r"C:\Temp\secret-5967.txt"]);
    log.answers("commentary", "正在改标题。");

    let found = log.read(Tool::Codex);
    let goal = r"标题也改一下（附带的文件：D:/pics/a.png、D:\pics\b.png）";
    assert_eq!(found.goal().as_deref(), Some(goal));
    let added = "回答它的问题：用哪种格式？→ CSV";
    assert_eq!(found.added().as_deref(), Some(added));
    let request = "\
标题也改一下
（附带的文件：D:/pics/a.png、D:\\pics\\b.png）

我又补充：回答它的问题：用哪种格式？ → CSV
";
    let earlier = "\
## 我提这个要求之前，Codex 的回答

#### 结果

导出修好了。

原因是编码。

## 更早的经过（都已经处理过，只供了解）

1. 我：修好导出
";
    let expected = format!(
        "\
接着做 Codex 没做完的任务。先看一下改过的文件和 git 状态，确认现状，再继续，不要重做已完成的部分。
下面摘自它的会话日志。标着 Codex 的是它的原话，里面的「你」是我，「我」是它。

项目目录：`D:\\work\\desk`
分支：`main`
停下的原因：本轮被中断

## 现在要做的（前后不一致时，以后说的为准）

{request}
## 做到哪了

Codex 停下前最后说：正在改标题。
这一轮改过的文件（不含命令改的）：

- `src\\title.ts`

{earlier}"
    );
    assert_eq!(all(&found, Some("本轮被中断"), false), expected);

    // Nothing is left to do, so what comes next is up to the user.
    log.answers("final_answer", "标题改好了。");
    log.event(json!({"type": "task_complete", "turn_id": "2"}));
    let expected = format!(
        "\
在 Codex 做过的基础上继续。先看一下改过的文件和 git 状态，确认现状，不要重做已完成的部分。
下面摘自它的会话日志。标着 Codex 的是它的原话，里面的「你」是我，「我」是它。

项目目录：`D:\\work\\desk`
分支：`main`

## 我最近的要求（前后不一致时，以后说的为准）

{request}
## 结果

Codex 的回答：

标题改好了。

这一轮改过的文件（不含命令改的）：

- `src\\title.ts`

{earlier}
接下来要做的是："
    );
    assert_eq!(all(&log.read(Tool::Codex), None, true), expected);
}

#[test]
fn what_is_said_before_the_end_belongs_to_the_same_request() {
    let mut log = Log::new("D--work-desk");
    log.prompt("登录页加上错误提示，\n要能重试");
    log.says("先看代码。");
    log.queued("human", "颜色用红色");
    log.queued("peer", "secret-5967");
    log.did("Read", json!({"file_path": "a"}));
    // It stands in the log twice, once for the page and once for the model.
    log.prompt("颜色用红色");
    log.prompt("[Request interrupted by user]");
    log.prompt("<command-name>/clear</command-name>\n<command-args></command-args>");
    log.prompt("<command-name>/polish</command-name>\n<command-args>按钮再大一点</command-args>");
    let answers = json!({"questions": [{"question": "用哪种红？"}, {"question": "圆角？"}],
        "answers": {"圆角？": "8px", "用哪种红？": "深红"}});
    log.row(
        json!({"type": "user", "toolUseResult": answers, "message": {"content":
        [{"type": "tool_result", "tool_use_id": "x", "content": "secret-5967"}]}}),
    );
    let text = told(&log);
    assert!(text.contains("\n## 现在要做的（前后不一致时，以后说的为准）\n"));
    let expected = "\
登录页加上错误提示，
要能重试

我又补充：颜色用红色

我又补充：/polish 按钮再大一点

Claude 问：用哪种红？ → 我选：深红

Claude 问：圆角？ → 我选：8px";
    assert_eq!(part(&text, "现在要做的"), expected);
    assert!(!text.contains("更早的经过") && !text.contains("之前，Claude"));
    let found = log.read(Tool::Claude);
    let goal = "登录页加上错误提示，要能重试";
    assert_eq!(found.goal().as_deref(), Some(goal));
    assert_eq!(found.added().as_deref(), Some("/polish 按钮再大一点"));

    // Later on it is told in short.
    log.ends("改好了。");
    log.prompt("把标题也改成红色，字号不变，下面的说明文字跟着一起改，按钮先不要动");
    let earlier = "\
1. 我：登录页加上错误提示，要能重试
   我又补充：颜色用红色
   我又补充：/polish 按钮再大一点
   Claude 问：用哪种红？ → 我选：深红
   Claude 问：圆角？ → 我选：8px";
    assert_eq!(part(&told(&log), "更早的经过"), earlier);
}

#[test]
fn go_on_is_only_a_request_if_it_answers_something() {
    let mut log = Log::new("D--work-desk");
    let goal = |log: &Log| log.read(Tool::Claude).goal();
    let added = |log: &Log| log.read(Tool::Claude).added();
    assert_eq!((goal(&log), added(&log)), (None, None));
    // If there is nothing else it has to do.
    log.prompt("继续");
    assert_eq!(goal(&log).as_deref(), Some("继续"));
    assert_eq!(part(&told(&log), "现在要做的"), "继续");
    log.prompt("登录页加上错误提示，\n要能重试\r\n  use red");
    for words in [
        "继续",
        "好的，继续吧。",
        "刚才工作时出了点问题。请从中断的地方继续。",
        "Continue",
        "please go on",
    ] {
        log.prompt(words);
        assert_eq!(
            part(&told(&log), "现在要做的"),
            "登录页加上错误提示，\n要能重试\n  use red",
            "{words}"
        );
    }
    let wanted = "登录页加上错误提示，要能重试 use red";
    assert_eq!(goal(&log).as_deref(), Some(wanted));
    assert_eq!(added(&log), None);
    // Whatever else it says would be lost.
    log.prompt("继续，颜色改成红色");
    assert!(part(&told(&log), "现在要做的").ends_with("\n\n我又补充：继续，颜色改成红色"));

    log.sums_up("方案写好了。", "按这个改吗？", json!([]));
    log.ends("方案：\n\n1. 改颜色");
    log.prompt("好的，继续");
    let text = told(&log);
    let answer = "Claude 问：按这个改吗？\n我：好的，继续";
    assert_eq!(part(&text, "现在要做的"), answer);
    assert_eq!(
        part(&text, "我提这个要求之前，Claude 的回答"),
        "方案：\n\n1. 改颜色"
    );
    // It does not say what the user wants, though.
    assert_eq!(goal(&log).as_deref(), Some(wanted));
    assert_eq!(added(&log).as_deref(), Some("继续，颜色改成红色"));
}

#[test]
fn what_the_app_says_for_the_user_does_not_count() {
    let mut log = Log::new("D--work-desk");
    let app = |text: &str, origin: &str, goes_on: bool| {
        json!({"type": "user", "turnOrigin": origin, "hostSaysNotTyped": true,
            "appContinue": goes_on, "message": {"content": text}})
    };
    let quit = "The app was quit while you were working. Please continue from where you left off.";
    log.row(app(quit, "auto_continuation", true));
    assert_eq!(part(&told(&log), "现在要做的"), quit);
    // Another session can hand over a task, though.
    log.row(app("修好导出", "host_synthetic", false));
    log.row(app(quit, "auto_continuation", true));
    assert_eq!(part(&told(&log), "现在要做的"), "修好导出");
    log.ends("修好了。");
    log.row(app(quit, "auto_continuation", true));
    let found = log.read(Tool::Claude);
    assert_eq!(found.goal().as_deref(), Some("修好导出"));
    assert!(!all(&found, None, true).contains("The app"));
}

#[test]
fn a_short_answer_comes_with_its_question() {
    let mut log = Log::new("D--work-desk");
    let buttons = json!([{"label": "加进 skill", "line": "先给方案。"}, {"label": "先不加"}]);
    // The app has seen both ways to write them.
    log.prompt("做一页对比");
    log.sums_up(
        "对比页做好了。",
        "接下来怎么做？",
        json!(buttons.to_string()),
    );
    log.ends("## 结果\n看这里。");
    log.prompt("加进 skill\n先给方案。");
    log.sums_up("方案写好了。", "按方案改吗？", buttons);
    log.ends("方案在下面。");
    log.prompt("先不加");
    log.sums_up("好，先放着。", "要归档吗？", json!([{"action": "archive"}]));
    log.ends("放着了。");
    log.prompt("提交工作树中的更改，并附上恰当的提交信息。");
    log.sums_up("提交好了。", "要推送吗？", json!([]));
    log.ends("提交好了，还没有推送。");
    log.prompt("现在还有一个问题：仓库在 GitHub 上，但是不知道怎么添加到两边，有办法吗");
    log.ends("### 可以\n\n**能加。**\n要先改格式。\n\n其他的不用动。");
    log.prompt("帮我把自动更新打开");
    let text = told(&log);
    assert_eq!(part(&text, "现在要做的"), "帮我把自动更新打开");
    let expected = "\
1. 我：做一页对比
2. Claude：对比页做好了。接下来怎么做？
   我选：加进 skill（按钮说明：先给方案）
3. Claude：方案写好了。按方案改吗？
   我选：先不加
4. Claude：好，先放着。要归档吗？
   我：提交工作树中的更改，并附上恰当的提交信息。
5. Claude：提交好了。
   我：现在还有一个问题：仓库在 GitHub 上，但是不知道怎么添加到两边，有办法吗";
    assert_eq!(part(&text, "更早的经过"), expected);
    // Without the box of the app the first paragraph says how it ended.
    log.ends("开了。");
    log.prompt("再来");
    let text = told(&log);
    assert!(
        text.contains("\n6. Claude：**能加。** 要先改格式。\n   我：帮我把自动更新打开\n"),
        "{text}"
    );
}

#[test]
fn a_finished_session_leaves_the_next_step_to_the_user() {
    let mut log = Log::new("D--work-desk");
    log.prompt("导出改成 CSV");
    log.plans(&[("completed", "看代码"), ("in_progress", "改导出")]);
    log.sums_up("导出改好了。", "要提交吗？", json!([]));
    log.ends("导出改好了，在 `export.ts` 里。");
    let expected = "\
在 Claude Code 做过的基础上继续。先看一下改过的文件和 git 状态，确认现状，不要重做已完成的部分。
下面摘自它的会话日志。标着 Claude 的是它的原话，里面的「你」是我，「我」是它。

项目目录：`D:\\work\\desk`
分支：`login`

## 我最近的要求

导出改成 CSV

## 结果

- [x] 第 1 步 看代码
- [x] 第 2 步 改导出

Claude 的回答：

导出改好了，在 `export.ts` 里。

Claude 问：要提交吗？
这一轮还没有改过项目里的文件（不含命令改的）。

接下来要做的是：";
    assert_eq!(all(&log.read(Tool::Claude), None, true), expected);
    // What has become of it is over once the work goes on.
    log.row(json!({"type": "user", "promptSource": "system",
        "message": {"content": "<task-notification>secret-5967</task-notification>"}}));
    log.did("Bash", json!({"command": "secret-5967"}));
    log.says("再看一眼结果。");
    let text = told(&log);
    let state = part(&text, "做到哪了");
    assert!(
        state.contains("\n\nClaude 停下前最后说：再看一眼结果。\n"),
        "{state}"
    );
    assert!(!state.contains("回答"), "{state}");
}

#[test]
fn a_turn_can_end_with_steps_left() {
    let mut log = Log::new("D--work-desk");
    log.prompt("改登录页");
    log.plans(&[("in_progress", "写方案"), ("pending", "改代码")]);
    log.sums_up(
        "方案写好了。",
        "按这个改吗？",
        json!([{"label": "按方案改"}]),
    );
    log.ends("方案：\n\n1. 加提示\n2. 能重试");
    let text = all(&log.read(Tool::Claude), None, true);
    assert!(text.starts_with("接着做 Claude Code 没做完的任务。"));
    assert_eq!(part(&text, "现在要做的"), "改登录页");
    let expected = "\
- [x] 第 1 步 写方案
- [ ] 第 2 步 改代码

Claude 的回答：

方案：

1. 加提示
2. 能重试

Claude 问：按这个改吗？
这一轮还没有改过项目里的文件（不含命令改的）。";
    assert_eq!(part(&text, "做到哪了"), expected);
    // The list may be out of date once the user has said something new.
    log.prompt("按方案改");
    let expected = "\
这些步骤是提这个要求之前列的：

- [x] 第 1 步 写方案
- [ ] 第 2 步 改代码

这一轮还没有改过项目里的文件（不含命令改的）。";
    assert_eq!(part(&told(&log), "做到哪了"), expected);
    log.plans(&[("in_progress", "改代码")]);
    assert!(part(&told(&log), "做到哪了").starts_with("- [ ] 第 1 步 改代码（做到这一步）\n"));
}

#[test]
fn the_summary_of_claude_tells_what_it_was_about_to_do() {
    let mut log = Log::new("D--work-desk");
    let summary = "\
This session is being continued from a previous conversation.

## 1. Primary Request and Intent:
Fix the *export*.
1. Current work comes later.

## 7. Pending Tasks
- none

## 8. Current Work
secret-5967

## 9. Optional next step (quoted)
Run the tests.

If you need specific details from before compaction (like secret-5967), read it.
Continue the conversation from where it left off.";
    let plain = "\
1. Primary Request and Intent:
   Fix the import.

4. **Errors and fixes**:
   - Wrong folder.
   # Not a part
5. Problem Solving:
   secret-5967

9. **Optional Next Step**: Run it.

If you need specific details from before compaction (like secret-5967), read it.";
    let time = |log: &Log| {
        let at = log.rows.last().unwrap()["timestamp"].as_str().unwrap();
        let at = DateTime::parse_from_rfc3339(at)
            .unwrap()
            .with_timezone(&Local);
        at.format("%-m 月 %-d 日 %H:%M").to_string()
    };
    log.prompt("修好导出");
    log.did("Bash", json!({"command": "secret-5967"}));
    log.compacts(summary);
    log.compacts(plain);
    let at = time(&log);
    let text = told(&log);
    assert!(
        text.contains(&format!("\n## Claude 自己写的总结（{at} 写的，摘录）\n")),
        "{text}"
    );
    let expected = "\
里面提到的工具和子任务是它那边的，用不上就跳过。和上面的进度对不上时，以上面的为准。

### 下一步的打算

Run it.

### 踩过的坑

- Wrong folder.
#### Not a part";
    assert_eq!(part(&text, "Claude 自己写的总结"), expected);
    assert!(text.ends_with("Not a part\n"));

    // What was to come next is over with the turn, or once there is a new request.
    log.ends("修好了。");
    let over = all(&log.read(Tool::Claude), None, true);
    let background =
        "里面提到的工具和子任务是它那边的，用不上就跳过。\n\n### 任务背景\n\nFix the import.";
    let expected = format!("{background}\n\n接下来要做的是：");
    assert_eq!(part(&over, "Claude 自己写的总结"), expected);
    log.prompt("再改标题");
    assert_eq!(part(&told(&log), "Claude 自己写的总结"), background);
    log.compacts(summary);
    let expected = "### 下一步的打算\n\nRun the tests.";
    assert!(part(&told(&log), "Claude 自己写的总结").ends_with(expected));
    log.prompt("[Request interrupted by user]");
    log.compacts("secret-5967");
    assert!(!told(&log).contains("总结"));
}

#[test]
fn a_list_in_a_summary_keeps_its_levels() {
    let mut log = Log::new("D--work-desk");
    log.prompt("修好导出");
    log.compacts(
        "4. Errors and fixes:\n   - 编码\n     - 换成 UTF-8\n\n   - 时区\n\n\
        9. Optional Next Step: 跑测试\n   - 先跑导出的",
    );
    log.says("还在改。");
    let text = told(&log);
    let summary = part(&text, "Claude 自己写的总结");
    let expected = "### 下一步的打算\n\n跑测试\n   - 先跑导出的\n\n\
        ### 踩过的坑\n\n- 编码\n  - 换成 UTF-8\n\n- 时区";
    assert!(summary.ends_with(expected), "{summary}");
}

#[test]
fn a_log_can_begin_in_the_middle_of_the_work() {
    let begin = |ended: bool| {
        let mut log = Log::new("elsewhere");
        let folder = log.tmp.path().join("desk");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.ts"), "").unwrap();
        log.cwd = folder.to_str().unwrap().into();
        log.compacts(
            "1. Primary Request and Intent:\n   修好导出\n\n4. Errors and fixes:\n   编码\n\n\
            9. Optional Next Step:\n   跑测试",
        );
        log.edits(folder.join("a.ts").to_str().unwrap());
        if ended {
            log.ends("测试跑完了。");
        } else {
            log.says("测试跑到一半。");
        }
        log.prompt("字号也要改");
        log
    };
    // What is said while it goes on does not make a new task of it.
    let text = told(&begin(false));
    assert_eq!(part(&text, "现在要做的"), "字号也要改");
    let state =
        "Claude 停下前最后说：测试跑到一半。\n这一轮改过的文件（不含命令改的）：\n\n- `a.ts`";
    assert_eq!(part(&text, "做到哪了"), state);
    let summary = part(&text, "Claude 自己写的总结");
    let (_, parts) = summary.split_once("\n\n").unwrap();
    let expected = "### 任务背景\n\n修好导出\n\n### 下一步的打算\n\n跑测试\n\n### 踩过的坑\n\n编码";
    assert_eq!(parts, expected);
    assert!(!text.contains("回答") && !text.contains("更早"), "{text}");

    let mut log = begin(true);
    let text = told(&log);
    assert_eq!(part(&text, "我提这个要求之前"), "测试跑完了。");
    let files = "更早改过、现在还在的文件（不含命令改的）：\n\n- `a.ts`";
    assert_eq!(part(&text, "更早的经过"), files);
    assert!(part(&text, "Claude 自己写的总结").ends_with("### 任务背景\n\n修好导出"));

    // Later on the requests before it say enough.
    log.ends("字号改好了。");
    log.prompt("再改标题");
    log.compacts("1. Primary Request and Intent:\n   修好导出\n9. Next Step:\n   改标题");
    let text = told(&log);
    let summary = part(&text, "Claude 自己写的总结");
    assert!(
        summary.ends_with("以上面的为准。\n\n### 下一步的打算\n\n改标题"),
        "{summary}"
    );
}

#[test]
fn quoted_words_do_not_mix_with_the_text() {
    let mut log = Log::new("D--work-desk");
    log.prompt("# 要求\n改标题");
    let answer =
        "# 结果\n\n做好了。\n\n```sh\n# 不是标题\nnpm test\n```\n\n###### 还有\n#123 先不管";
    log.ends(answer);
    log.prompt("## 先做\n改颜色，所有页面都要改，包括设置页和关于页，改完之后截图给我看一下");
    let text = told(&log);
    assert!(part(&text, "现在要做的").starts_with("#### 先做\n改颜色"));
    let quoted =
        "#### 结果\n\n做好了。\n\n```sh\n# 不是标题\nnpm test\n```\n\n#### 还有\n#123 先不管";
    assert_eq!(part(&text, "我提这个要求之前"), quoted);

    // The middle of a long one goes, and what is left of a block of code is closed.
    log.ends(&format!(
        "开头。\n\n```\n{}```\n\n结尾。",
        "行 x\n".repeat(2000)
    ));
    log.prompt("再改");
    let text = told(&log);
    let quoted = part(&text, "我提这个要求之前");
    assert!(quoted.starts_with("开头。\n\n```\n行 x\n") && quoted.ends_with("行 x\n```\n\n结尾。"));
    assert_eq!(quoted.matches("```").count(), 4, "{quoted}");
    let (head, tail) = quoted.split_once("\n```\n\n……（中间省略了 ").unwrap();
    let (left_out, tail) = tail.split_once(" 个字）\n\n```\n").unwrap();
    assert!(head.ends_with(['行', 'x']) && tail.contains("行 x\n"));
    let left_out: usize = left_out.parse().unwrap();
    assert_eq!(
        left_out,
        "开头。\n\n```\n```\n\n结尾。".chars().count() + 8000 - 1500
    );
}

#[test]
fn files_are_told_with_the_request_that_changed_them() {
    let mut log = Log::new("elsewhere");
    let folder = log.tmp.path().join("desk");
    fs::create_dir(&folder).unwrap();
    log.cwd = folder.to_str().unwrap().into();
    let file = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    log.prompt("改导出");
    for name in ["old.ts", "gone.ts", "both.ts"] {
        log.edits(&file(name));
    }
    fs::write(file("old.ts"), "").unwrap();
    fs::write(file("both.ts"), "").unwrap();
    log.ends("改好了。");
    log.prompt("再改标题，所有页面都要改，包括设置页和关于页，改完之后截图给我看一下");
    log.prompt("[Request interrupted by user]");
    log.edits(&file("both.ts"));
    log.prompt("字号也要改");
    log.edits(&file("moved.ts"));
    let found = log.read(Tool::Claude);
    assert_eq!(found.files, ["moved.ts", "both.ts"]);
    let text = all(&found, None, false);
    let state = "这一轮改过的文件（不含命令改的）：\n\n- `moved.ts`\n- `both.ts`";
    assert_eq!(part(&text, "做到哪了"), state);
    let earlier = "1. 我：改导出\n\n更早改过、现在还在的文件（不含命令改的）：\n\n- `old.ts`";
    assert_eq!(part(&text, "更早的经过"), earlier);
}

#[test]
fn a_picture_can_still_be_opened() {
    let mut log = Log::new("D--work-desk");
    let shot = log.tmp.path().join("1.png");
    let picture =
        |text: &str| json!([{"type": "image", "source": {}}, {"type": "text", "text": text}]);
    let source = |path: &str| {
        json!({"type": "user", "isMeta": true,
            "message": {"content": [{"type": "text", "text": format!("[Image: source: {path}]")}]}})
    };
    log.claude("user", picture("像这张图"), None);
    log.row(source(shot.to_str().unwrap()));
    let wanted = |log: &Log| part(&told(log), "现在要做的").to_owned();
    assert_eq!(wanted(&log), "像这张图\n（附了 1 张图片，没有带过来）");
    fs::write(&shot, "").unwrap();
    let there = format!("（附了 1 张图片：`{}`）", shot.display());
    assert_eq!(wanted(&log), format!("像这张图\n{there}"));
    log.ends("好了。");
    log.claude("user", picture(""), None);
    log.row(source(shot.to_str().unwrap()));
    assert_eq!(wanted(&log), there);
    assert_eq!(
        part(&told(&log), "更早的经过"),
        "1. 我：像这张图（附了 1 张图片）"
    );
}

#[test]
fn a_worktree_is_where_the_work_goes_on() {
    let mut log = Log::new("D--work-desk");
    let row = |cwd: &str| {
        json!({"type": "user", "cwd": cwd, "gitBranch": "HEAD",
            "message": {"content": "go"}})
    };
    log.row(row(r"D:\work\desk"));
    log.row(row(r"C:\Temp"));
    let folder = |log: &Log| log.read(Tool::Claude).folder.unwrap();
    assert_eq!(folder(&log), r"D:\work\desk");
    log.row(row(r"D:\work\desk\.claude\worktrees\fix\src"));
    assert_eq!(folder(&log), r"D:\work\desk\.claude\worktrees\fix");
    // Without a folder that fits, the first one has to do.
    let mut other = Log::new("elsewhere");
    other.row(row(r"D:\work\desk"));
    assert_eq!(folder(&other), r"D:\work\desk");
    assert!(!told(&other).contains("分支"));
}

#[test]
fn nothing_in_the_text_ends_it_too_early() {
    let mut log = Log::new("D--work-desk");
    log.prompt("a\0b\u{1b}[31m\r\nc\td");
    log.says("e\u{7}f\u{9d}");
    log.plans(&[("pending", "g\0h")]);
    let found = log.read(Tool::Claude);
    let text = all(&found, None, false);
    assert!(!text.contains(|c: char| c.is_control() && c != '\n' && c != '\t'));
    for part in ["\n\nab[31m\nc\td\n", "第 1 步 gh\n", "最后说：ef\n"] {
        assert!(text.contains(part), "{part:?} in {text}");
    }
    assert_eq!(found.said().as_deref(), Some("ef"));
    assert_eq!(found.goal().as_deref(), Some("ab[31m c d"));
}

#[test]
fn a_name_is_not_taken_for_formatting() {
    let mut log = Log::new("D--work-desk");
    log.prompt("go");
    for file in [r".vscode\__init__.py", "a`b.ts"] {
        log.edits(&format!(r"D:\work\desk\{file}"));
    }
    let text = told(&log);
    let files = "- `` a`b.ts ``\n- `.vscode\\__init__.py`\n";
    assert!(text.contains(files), "{text}");
}

#[test]
fn a_long_session_gets_shorter_until_it_fits() {
    let mut log = Log::new("D--work-desk");
    let long = "很长的话".repeat(3000);
    let next = format!("## 4. Errors and fixes\n{long}\n## 9. Optional Next Step\n{long}");
    for i in 0..30 {
        log.prompt(&format!("第{i}句 {long}"));
        log.sums_up(&format!("第{i}次的结论 {long}"), &long, json!([]));
        log.ends(&format!("第{i}次的回答 {long}"));
    }
    log.prompt(&format!("第30句 {long}"));
    log.compacts(&next);
    let step = |i: usize| if i < 40 { "completed" } else { "pending" };
    let steps: Vec<_> = (0..70).map(|i| (step(i), long.as_str())).collect();
    log.plans(&steps);
    for i in 0..60 {
        log.edits(&format!(r"D:\work\desk\{}\{i}.ts", "目录".repeat(20)));
    }
    for i in 0..30 {
        log.queued("human", &format!("补充{i} {long}"));
    }
    log.says(&long);
    log.did("Bash", json!({"command": "a"}));
    let found = log.read(Tool::Claude);
    let bytes = |text: &str| {
        text.chars()
            .map(|c| if c.is_ascii() { 1 } else { 9 })
            .sum::<usize>()
    };
    let full = all(&found, None, false);
    let mut before = bytes(&full);
    assert!(before > 100_000);
    for limit in [100_000, 50_000, 24_000, 16_000] {
        let text = found.write(None, false, |text| bytes(text) < limit);
        let text = text.unwrap_or_else(|| panic!("nothing fits into {limit}"));
        assert!(bytes(&text) <= before);
        before = bytes(&text);
        println!("{limit}: {before}");
        // What is wanted now and what is left to do are always in it.
        assert!(text.contains("\n\n第30句") && text.contains("\n我又补充：补充29 "));
        assert!(text.contains("- [x] 前 ") && text.contains("- [ ] 第 41 步"));
        assert!(text.contains("第29次的回答") && text.contains("1. 我：第0句"));
        assert!(text.contains("- 等 60 个") && text.contains("……（已截短）"));
    }
    assert!(found.write(None, false, |_| false).is_none());
}

#[test]
fn the_latest_answer_stays_whole_for_longer() {
    let mut log = Log::new("D--work-desk");
    let long = |name: &str| format!("{name}{}", "很长的话".repeat(350));
    log.prompt("改导出");
    log.ends(&long("导出"));
    log.prompt("改标题");
    log.ends(&long("标题"));
    let found = log.read(Tool::Claude);
    let text = all(&found, None, true);
    assert!(text.contains(&long("导出")) && text.contains(&long("标题")));
    let less = text.chars().count() - 1;
    let text = found.write(None, true, |text| text.chars().count() <= less);
    let text = text.unwrap();
    assert!(part(&text, "结果").contains(&long("标题")));
    assert!(part(&text, "我提这个要求之前").contains("……（中间省略了 "));
    // Without an answer since then, it is the latest one.
    log.prompt("再改字号");
    let text = log.read(Tool::Claude);
    let text = text.write(None, false, |text| text.chars().count() <= less);
    assert!(part(&text.unwrap(), "我提这个要求之前").contains(&long("标题")));
}

#[test]
fn only_what_is_left_out_is_mentioned() {
    let mut log = Log::new("D--work-desk");
    let mut omits = || {
        log.prompt(&format!("第{}句", log.rows.len()));
        let text = told(&log);
        log.ends("好了。");
        let (_, rest) = text.split_once("（中间省略 ")?;
        Some(rest.split_once(" 次）").unwrap().0.to_owned())
    };
    // The latest one, the first one and twenty before the latest.
    let mut omitted: Vec<_> = (0..24).map(|_| omits()).collect();
    assert_eq!(omitted.pop(), Some(Some("2".into())));
    assert_eq!(omitted.pop(), Some(Some("1".into())));
    assert!(omitted.iter().all(Option::is_none));
}

#[test]
fn a_folder_can_be_written_in_several_ways() {
    let mut log = Log::new("sessions");
    let cwd = r"\\?\D:\Work\Größe\";
    log.row(json!({"type": "session_meta", "payload": {"id": "a", "cwd": cwd}}));
    // Letters that take up more or less room in the other case.
    for file in [
        r"d:\work\GRÖßE\a.ts",
        "D:/Work/Größe/A.ts",
        r"\\?\D:\Work\Größe\b.ts",
        r"D:\Work\Größer\c.ts",
        r"D:\Work\İİİİİ\d.ts",
        r"D:\Work",
    ] {
        log.patches(&[file]);
    }
    let found = log.read(Tool::Codex);
    assert_eq!(found.folder.as_deref(), Some(r"D:\Work\Größe\"));
    assert_eq!(found.files, ["b.ts", "A.ts"]);
}

#[test]
fn a_row_that_is_not_finished_does_no_harm() {
    let mut log = Log::new("D--work-desk");
    log.prompt("登录页加上错误提示");
    log.read(Tool::Claude);
    let mut text = fs::read_to_string(&log.path).unwrap();
    text += r#"{"type":"user","message":{"content":"半句"#;
    fs::write(&log.path, text).unwrap();
    let found = Handover::read(Tool::Claude, &log.path).unwrap();
    assert_eq!(found.goal().as_deref(), Some("登录页加上错误提示"));
    assert!(Handover::read(Tool::Claude, &log.path.with_file_name("gone")).is_err());
}
