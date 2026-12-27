use agentdesk_ledger::{Tool, live::Handover};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tempfile::TempDir;

/// A log with one row a second.
struct Log {
    tmp: TempDir,
    path: PathBuf,
    rows: Vec<Value>,
}

impl Log {
    fn new(folder: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(folder).join("a.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let rows = Vec::new();
        Self { tmp, path, rows }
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
    fn claude(&mut self, kind: &str, content: Value) {
        self.row(
            json!({"type": kind, "cwd": r"D:\work\desk\src", "gitBranch": "login",
            "message": {"role": kind, "content": content, "model": "claude-opus-5-6"}}),
        );
    }
    fn prompt(&mut self, text: &str) {
        self.claude("user", json!(text));
    }
    fn says(&mut self, text: &str) {
        self.claude("assistant", json!([{"type": "text", "text": text}]));
    }
    fn did(&mut self, name: &str, input: Value) {
        let id = format!("call-{}", self.rows.len());
        let call = json!({"type": "tool_use", "id": id, "name": name, "input": input});
        self.claude("assistant", json!([call]));
        let result = json!({"type": "tool_result", "tool_use_id": id, "content": "secret-5967"});
        self.claude("user", json!([result]));
    }

    // As Codex does.
    fn item(&mut self, item: Value) {
        let payload = json!({"type": "item_completed", "item": item});
        self.row(json!({"type": "event_msg", "payload": payload}));
    }
    fn wants(&mut self, text: &str) {
        let content = json!([{"type": "text", "text": text}]);
        self.item(json!({"type": "UserMessage", "content": content}));
    }
}

fn all(found: &Handover, why: Option<&str>, over: bool) -> String {
    found.write(why, over, |_| true).unwrap()
}

#[test]
fn a_session_of_claude_is_told_in_the_words_of_the_user() {
    let mut log = Log::new("D--work-desk");
    log.prompt("<system-reminder>\nsecret-5967\n</system-reminder>\n登录页加上错误提示\n要能重试");
    log.row(json!({"type": "user", "isMeta": true, "message": {"content": "secret-5967"}}));
    log.row(json!({"type": "user", "isSidechain": true, "message": {"content": "secret-5967"}}));
    log.row(json!({"type": "user", "promptSource": "system",
        "message": {"content": "<task-notification>secret-5967</task-notification>"}}));
    let plan = |statuses: [&str; 3]| {
        let names = ["读代码", "改登录页", "跑测试"];
        let items = names.iter().zip(statuses);
        let items = items.map(|(name, status)| json!({"content": name, "status": status}));
        json!({"items": items.collect::<Vec<_>>()})
    };
    let begun = plan(["in_progress", "pending", "pending"]);
    log.did("mcp__ccd_turn__update_plan", begun);
    log.did("Read", json!({"file_path": r"D:\work\desk\read.ts"}));
    log.did("Edit", json!({"file_path": r"D:\work\desk\src\auth.ts"}));
    log.did("Edit", json!({"file_path": r"D:\elsewhere\secret-5967.ts"}));
    log.did("mcp__ccd_turn__update_plan", json!({"advance": true}));
    let queued = |kind: &str, text: &str| {
        json!({"type": "attachment", "attachment": {"type": "queued_command",
            "commandMode": "prompt", "origin": {"kind": kind}, "prompt": text}})
    };
    log.row(queued("human", "颜色用红色"));
    log.row(queued("peer", "secret-5967"));
    log.prompt("[Request interrupted by user]");
    log.prompt("<command-name>/clear</command-name>\n<command-args></command-args>");
    log.prompt("<command-name>/polish</command-name>\n<command-args>按钮再大一点</command-args>");
    log.claude(
        "user",
        json!([{"type": "image", "source": {}}, {"type": "text", "text": "像这张图"}]),
    );
    log.did("Write", json!({"file_path": "d:/Work/desk/src/Login.tsx"}));
    log.says("登录页改好了，正在跑测试。");
    log.row(
        json!({"type": "assistant", "message": {"model": "<synthetic>",
        "content": [{"type": "text", "text": "secret-5967"}]}}),
    );

    let found = log.read(Tool::Claude);
    assert_eq!(found.folder.as_deref(), Some(r"D:\work\desk"));
    assert_eq!(found.files, [r"src\Login.tsx", r"src\auth.ts"]);
    let text = all(&found, Some("额度已用完，14:30 重置"), false);
    let expected = "\
接着做 Claude Code 没做完的任务。先看一下改过的文件和 git 状态，确认现状，再从没做完的步骤继续，不要重做已完成的部分。

## 我的要求（从早到晚，以最后一条为准）

1. 登录页加上错误提示 要能重试
2. 颜色用红色
3. /polish 按钮再大一点
4. 像这张图
   （原来附了 1 张图片，没有带过来）

## 进展

- [x] 第 1 步 读代码
- [ ] 第 2 步 改登录页（做到这一步）
- [ ] 第 3 步 跑测试

## Claude Code 最后说

登录页改好了，正在跑测试。

## 改过的文件（来自日志，不含命令改的）

- `src\\Login.tsx`
- `src\\auth.ts`

停下的原因：额度已用完，14:30 重置
项目目录：`D:\\work\\desk`
分支：`login`
";
    assert_eq!(text, expected);
}

#[test]
fn a_session_of_codex_is_told_without_what_the_app_adds() {
    let mut log = Log::new("sessions");
    log.row(
        json!({"type": "session_meta", "payload": {"id": "a", "cwd": r"D:\work\desk",
        "git": {"branch": "main"}}}),
    );
    log.row(
        json!({"type": "response_item", "payload": {"type": "message", "role": "user",
        "content": [{"type": "input_text", "text": "secret-5967"}]}}),
    );
    log.wants("修好导出");
    let marked = "\n# Files mentioned by the user:\n\n## a.png: D:/pics/a.png\nImage size: 5\n\n\
        # Response annotations:\n<response-annotations>\nsecret-5967\n</response-annotations>\n\n\
        ## My request:\n标题也改一下\n";
    let content = json!([{"type": "text", "text": marked},
        {"type": "local_image", "path": r"D:\pics\a.png"},
        {"type": "local_image", "path": r"D:\pics\b.png"}]);
    log.item(json!({"type": "UserMessage", "content": content}));
    let reply = json!([{"questionItemId": "x", "question": "用哪种格式？", "answer": "CSV"}]);
    log.wants(&format!(
        "<send_user_message_question_reply>\n{reply}\n</send_user_message_question_reply>"
    ));
    let says = |text: &str| {
        json!({"type": "AgentMessage", "phase": "commentary",
            "content": [{"type": "Text", "text": text}]})
    };
    log.item(says("先看代码"));
    let changes = json!({r"D:\work\desk\src\export.ts": {"type": "update"},
        r"C:\Temp\secret-5967.txt": {"type": "add"}});
    log.item(json!({"type": "FileChange", "status": "completed", "changes": changes}));
    log.item(says("导出已改成 CSV。"));

    let found = log.read(Tool::Codex);
    let goal = found.goal();
    assert_eq!(goal.as_deref(), Some("回答它的问题：用哪种格式？→ CSV"));
    let expected = "\
接着做 Codex 没做完的任务。先看一下改过的文件和 git 状态，确认现状，再继续，不要重做已完成的部分。

## 我的要求（从早到晚，以最后一条为准）

1. 修好导出
2. 标题也改一下
   （附带的文件：D:/pics/a.png、D:\\pics\\b.png）
3. 回答它的问题：用哪种格式？ → CSV

## Codex 最后说

导出已改成 CSV。

## 改过的文件（来自日志，不含命令改的）

- `src\\export.ts`

项目目录：`D:\\work\\desk`
分支：`main`
";
    assert_eq!(all(&found, None, false), expected);
    // Nothing is left to do, so what comes next is up to the user.
    let over = all(&found, Some("本轮结束"), true);
    assert!(over.starts_with("在 Codex 做过的基础上继续。"));
    assert!(over.ends_with("分支：`main`\n\n接下来要做的是："));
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
    assert!(!all(&other.read(Tool::Claude), None, false).contains("分支"));
}

#[test]
fn a_nudge_is_not_what_the_user_wants() {
    let mut log = Log::new("D--work-desk");
    let goal = |log: &Log| log.read(Tool::Claude).goal();
    assert_eq!(goal(&log), None);
    log.prompt("继续");
    assert_eq!(goal(&log).as_deref(), Some("继续"));
    log.prompt("登录页加上错误提示，\n要能重试\r\n  use red");
    log.prompt("刚才出了点问题。请从中断的地方继续。");
    log.prompt("Continue");
    let wanted = "登录页加上错误提示，要能重试 use red";
    assert_eq!(goal(&log).as_deref(), Some(wanted));
}

#[test]
fn nothing_in_the_text_ends_it_too_early() {
    let mut log = Log::new("D--work-desk");
    log.prompt("a\0b\u{1b}[31m\r\nc\td");
    log.says("e\u{7}f\u{9d}");
    let items = json!([{"content": "g\0h", "status": "pending"}]);
    log.did("mcp__ccd_turn__update_plan", json!({"items": items}));
    let found = log.read(Tool::Claude);
    let text = all(&found, None, false);
    assert!(!text.contains(|c: char| c.is_control() && c != '\n' && c != '\t'));
    for part in ["1. ab[31m\n   c\td\n", "第 1 步 gh\n", "\n\nef\n"] {
        assert!(text.contains(part), "{part:?} in {text}");
    }
    assert_eq!(found.said().as_deref(), Some("ef"));
}

#[test]
fn a_name_is_not_taken_for_formatting() {
    let mut log = Log::new("D--work-desk");
    log.prompt("go");
    for file in [r".vscode\__init__.py", "a`b.ts"] {
        log.did(
            "Edit",
            json!({"file_path": format!(r"D:\work\desk\{file}")}),
        );
    }
    let text = all(&log.read(Tool::Claude), None, false);
    let files = "- `` a`b.ts ``\n- `.vscode\\__init__.py`\n";
    assert!(text.contains(files), "{text}");
}

#[test]
fn a_long_session_gets_shorter_until_it_fits() {
    let mut log = Log::new("D--work-desk");
    let long = "很长的话".repeat(3000);
    for i in 0..30 {
        log.prompt(&format!("第{i}句 {long}"));
    }
    let step = |i: usize| {
        let status = if i < 40 { "completed" } else { "pending" };
        json!({"content": long, "status": status})
    };
    let items: Vec<_> = (0..70).map(step).collect();
    log.did("mcp__ccd_turn__update_plan", json!({"items": items}));
    for i in 0..60 {
        let file = format!(r"D:\work\desk\{}\{i}.ts", "目录".repeat(20));
        log.did("Edit", json!({"file_path": file}));
    }
    log.says(&long);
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
        assert!(text.contains("30. 第29句") && text.contains("- [x] 前 "));
        assert!(text.contains("- [ ] 第 41 步") && text.contains("……（已截短）"));
        assert!(text.contains("1. 第0句") && text.contains("- 等 60 个"));
    }
    assert!(found.write(None, false, |_| false).is_none());
}

#[test]
fn only_prompts_that_are_left_out_are_mentioned() {
    let mut log = Log::new("D--work-desk");
    let mut omits = || {
        log.prompt(&format!("第{}句", log.rows.len()));
        let text = all(&log.read(Tool::Claude), None, false);
        let (_, rest) = text.split_once("省略 ")?;
        Some(rest.split_once(" 条").unwrap().0.to_owned())
    };
    // The first one, twelve in short and three in full.
    let mut omitted: Vec<_> = (0..18).map(|_| omits()).collect();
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
        let changes = json!({file: {"type": "update"}});
        log.item(json!({"type": "FileChange", "status": "completed", "changes": changes}));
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
