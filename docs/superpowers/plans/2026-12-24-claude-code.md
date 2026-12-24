# Claude Code 适配 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 用量、会话状态、通知和跳转同时支持 Claude Code，按来源标注，Codex 的数字不变。

**Architecture:** 账本库新增 `claude.rs`，把 Claude 日志读成每次回答一条的快照，再得出与 Codex 相同类型的 `Ledger`，查询时合并几个 `Ledger`。实时部分共用 `Session` 和 `summarize`，只换一套逐行解析，并由扫描库读取 `~/.claude/sessions` 的登记文件补充状态。桌面端从一个来源改为每种工具至多一个来源。

**Tech Stack:** Rust 2024、Tauri 2、`windows` 0.62 与 `windows-sys` 0.61（已有依赖，增加 feature）、`memchr`（已在 Cargo.lock 中）、React 19、TypeScript。

**Spec:** `docs/superpowers/specs/2026-12-24-claude-code-design.md`

## Global Constraints

- Codex 的解析、规则、`RULES = 4`、缓存范围字符串都不改。原有的 Codex 测试除类型改名外不改预期。
- 对日志目录只读，不联网，不改 Claude 配置。不读 `.credentials.json` 和 `*.key`，不用 `cost-state`。
- 对话正文不得进入界面、缓存、通知和测试记录。会话名称默认不读。测试只用合成数据。
- 界面检查用 `CLAUDE_CONFIG_DIR` 指向临时目录，绝不读开发者自己的 `~/.claude`。不打开真实的 Codex 或 Claude，不弹窗口。
- 除 `memchr` 外不新增依赖。版本 0.5.0。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`、`cargo test --workspace --all-features --locked`、`pnpm build` 全部通过。
- 不提交、不推送，由用户决定。

实现中改过的接口和测试名已按实际改写。

## Review Focus

1. 会话分叉后两边都在用：历史只计一次，两边的新回答都计入，分叉出来还没有动过的会话不出现在列表里（Task 1、3）。
2. 正在写入的 200 MB 日志：每次刷新只读新增部分，没变的日志不重读（Task 1、2）。
3. Claude 被强行关闭或电脑重启后，登记文件残留，进程号可能已被别的程序占用：不能显示成正在调用（Task 4）。
4. 只装了其中一个工具，或其中一个目录暂时读不到：另一个照常工作（Task 2、5）。
5. 日志格式变化：认不出的回答进入待核对，不崩溃，不当作零（Task 1）。

---

### Task 1: 账本

**Files:** Create `crates/ledger/src/claude.rs`，`crates/ledger/tests/claude.rs`，`fixtures/claude/**`。Modify `crates/ledger/src/{lib,report,input}.rs`，`crates/ledger/Cargo.toml`

**Interfaces（Produces）:**
- `enum Tool { Codex, Claude }`，序列化为 `codex`、`claude`，`Tool::name()` 为 `Codex`、`Claude Code`
- `Event { tool: Tool, written: Option<u64>, .. }`（`written` 是缓存写入），`Source { tool: Tool, .. }`，`Report { tools: Vec<Group>, .. }`（`name` 为 `codex` 或 `claude`）
- `report::query(ledgers: impl IntoIterator<Item = &Ledger>, Query) -> io::Result<Report>`，`Ledger::query` 改为调用它。`scanned_at` 取最早的
- `claude::Log`：`read(path, File, prior: Option<Self>, check) -> io::Result<(Self, ReadMode)>`，`path()`、`bytes()`、`offset()`
- `claude::ledger(roots, logs, synthetic, scanned_at) -> Ledger`，`claude::read(roots, synthetic)` 不经缓存直接读。规则名：`answer_usage`、`partial_answer`（纳入），`copied_history`（排除）
- `claude::project(cwd: &str, log: &Path) -> String`

- [x] **Step 1: 写失败的测试**
  - `an_answer_counts_once_however_many_rows_it_has`：三行同一 `message.id`，输入 10、写入 20、读取 70、输出 5、思考 2，计 105，缓存输入 70，推理输出 2，`written` 20，行号是第一行。
  - `copied_history_counts_in_its_own_session_only`：副本里行的 `sessionId` 是原会话时，原会话计入，副本 `copied_history`。`sessionId` 已改写时取文件创建较早的。副本用量为零时不影响。副本里的新回答照常计入。原件已删除时副本计入。
  - `helpers_count_for_their_session`：`subagents/agent-1.jsonl` 的回答归到所属会话。
  - `subfolders_and_worktrees_belong_to_the_project`：`D:\work\demo\src` 和 `D:\work\demo\.claude\worktrees\x` 都归到 `D:\work\demo`，不匹配文件夹名的路径保持原样。
  - `what_cannot_be_counted_is_kept_for_review`：没有时间为 `missing_time`，用量为零或缺失为 `missing_info`，类型不对为 `invalid_counts`，含 `"assistant"` 的坏行为 `invalid_json`，末行没写完为 `unfinished_line`。`<synthetic>` 不出现。
  - `an_answer_that_was_cut_off_counts_as_far_as_it_was_recorded`：没有写完的回答按已记录的数计入，规则为 `partial_answer`。
  - `only_new_rows_are_read`：长度和修改时间不变为 `Unchanged`，变长为 `Appended`，旧内容被改为 `Full`，三种情况的结果与重新读取相同。
  - `no_text_is_kept`：快照的 JSON 里没有正文、标题和工具参数。
  - `two_tools_add_up_and_stay_apart`：Codex 与 Claude 一起查询时 `tools` 两项之和等于总量，Codex 一项与单独查询相同。
- [x] **Step 2:** `cargo test --locked -p agentdesk-ledger --test claude`，预期编译失败。
- [x] **Step 3:** 实现。先用 `memchr::memmem` 找 `"assistant"`，再解析，避免解析 1 GB 的无关行。
- [x] **Step 4:** `cargo test -p agentdesk-ledger`，预期全部通过。

### Task 2: 扫描与命令行

**Files:** Modify `crates/scanner/src/{lib,storage,main,text}.rs`，`crates/scanner/tests/{cache,engine}.rs`

**Interfaces:**
- Produces: `trait Kind`（`Log` 与 `claude::Log` 实现），`Request { tool: Tool, .. }`，`fn recognize(root: &Path) -> io::Result<Option<Tool>>`（看目录里第一份能认出的日志），`Cancel::cancelled()`，命令行 `--claude`
- Claude 的缓存范围为 `(目录, synthetic, "claude")`，`RULES = 1`

- [x] **Step 1: 写失败的测试**
  - `each_tool_has_its_own_cache`：同一数据目录先后扫描两种日志，再各自刷新，都是 `unchanged`，数字互不影响。
  - `a_claude_log_that_grew_is_read_from_where_it_ended`：`appended = 1`，其余 `unchanged`。
  - `folders_are_recognized_by_their_logs`：两种目录各自认出，空目录为 `None`。
  - 命令行 `--claude --text fixtures/claude` 列出确认用量和「另一份日志已计入」。
- [x] **Step 2:** 预期失败。 **Step 3:** 实现。 **Step 4:** `cargo test -p agentdesk-scanner`，预期全部通过。
- [x] **Step 5:** 对本机日志各跑一次命令行，Claude 的总数与 `scratchpad` 里的 Python 结果一致，Codex 的总数与改动前一致。

### Task 3: 实时状态

**Files:** Modify `crates/ledger/src/live.rs`，`crates/ledger/src/alerts.rs`，Create `crates/ledger/src/live/claude.rs`，`crates/ledger/tests/claude_live.rs`

**Interfaces（Produces）:**
- `Session::codex(log)`、`Session::claude(log, created: Option<Time>, names: bool)`，`apply` 按来源分派。`Session::note(Program)`，`Program` 是没有登记、已经退出或 `Open { pid, opened, doing: Option<Doing>, since }`，`Doing { Busy, Idle, Approval, Asking }`
- `Session::opened_as() -> Option<&str>` 给扫描库对应登记文件
- `Alerts::look(tasks: impl IntoIterator<Item = &Task>, quota, now)`
- `Task { tool: Tool, pid: Option<u32>, resets: Option<Time>, .. }`，`Live { split: Vec<Part { tool, today, recent }>, .. }`

- [x] **Step 1: 写失败的测试**
  - `a_turn_runs_from_the_prompt_to_its_last_answer`：提问后 `Running`，`end_turn` 后 `Finished`，同一回答的后续行不重复计数。`isMeta`、`<command-name>`、`<local-command-stdout>` 不开始新的一轮。结束后不经提问又有回答时，仍是同一轮。
  - `questions_and_plans_wait_for_the_user`：`AskUserQuestion` 为 `Asking`，`ExitPlanMode` 为 `Approval`，有结果后恢复。
  - `a_failure_says_why_and_until_when`：`usage_limit_reached` 为 `Quota` 并带重置时间，`connection_failed` 为 `Network`，`stop_reason: tool_use` 的错误不结束这一轮。
  - `the_registry_settles_what_the_log_leaves_open`：`Busy` 时 20 分钟没有新记录仍是 `Running`，`Approval` 时为 `Approval`，`Idle` 超过 20 秒为 `Interrupted`，登记消失时立即为 `Interrupted`，从未登记时 15 分钟后为 `Stalled`。
  - `helpers_belong_to_their_session_and_end_with_a_handback`。
  - `a_fork_is_listed_once_it_does_something`。
  - `context_goes_by_the_whole_input`：Opus 5.6 按 1M，未知模型没有占比。
  - `names_stay_out_unless_wanted`。
  - `a_turn_does_not_go_on_in_a_program_that_was_started_later`：重新打开的会话不接着上一轮。
  - `alerts.rs`：Claude 的 `Approval` 不加 20 秒，只等 5 秒。
- [x] **Step 2–4:** 同上，`cargo test -p agentdesk-ledger`。

### Task 4: 监测两边

**Files:** Create `crates/scanner/src/registry.rs`，Modify `crates/scanner/src/live.rs`，`crates/scanner/Cargo.toml`，`crates/scanner/tests/live.rs`

**Interfaces（Produces）:** `Monitor::open(root, Tool)`，`live::view(monitors: &[&Monitor], now) -> View`，`View { tools: Vec<Tool>, .. }`

- [x] **Step 1: 写失败的测试**
  - `an_open_session_is_known_by_its_process`：用测试进程自己的进程号和创建时间写登记文件，状态随之变化。创建时间不符时视为已退出。`.key` 文件和坏 JSON 被忽略。
  - `an_entry_without_a_status_leaves_it_to_the_log`。
  - `both_tools_share_one_view`：两个监测合成一个 `View`，`split` 各记各的，额度只来自 Codex。
  - `turning_names_on_reads_them_from_the_log`。
- [x] **Step 2–4:** 同上，`cargo test -p agentdesk-scanner`。
- [x] **Step 5:** 对本机真实目录只读运行一次，记录首次读取用时和每次轮询用时，本会话应为 `Running`。

### Task 5: 桌面端

**Files:** Create `src-tauri/desktop/app/sources.rs`。Modify `src-tauri/desktop/{app,jump,notify,picker,main}.rs`，`src-tauri/Cargo.toml`

**Interfaces（Produces）:**
- `Sources = Vec<Arc<Source>>`，`Source { tool, root, ledger, cache }`，`sources::change(action, ..)` 处理识别、选择、刷新、重建和清空
- `dashboard` 的 `view` 增加 `tool: Option<Tool>`，返回值用 `connected: [{ tool, files, scanned_at, cache }]` 取代 `cache`
- `update_source` 返回 `[changed, problem]`，`problem` 是没有读成的来源及原因，进度为 `[tool, done, all]`
- `live` 增加 `offline: Vec<Tool>`，全部读不到时才报错
- `jump::is_app(tool, image) -> bool` 认出桌面版，`window_of` 按程序找它的可见窗口。终端会话沿登记的进程找。`--locate` 接受日志路径或进程号

- [x] **Step 1: 写失败的测试**
  - `each_tool_has_a_folder_that_a_variable_can_move`：`CODEX_HOME`、`CLAUDE_CONFIG_DIR` 与默认位置，相对路径报错。
  - `a_tool_that_was_never_used_is_no_problem`：缺一个时只连接另一个，两个都缺时报错。
  - `choosing_a_folder_replaces_only_its_tool`。
  - `a_folder_that_cannot_be_read_leaves_the_other_alone`。
  - `each_session_leads_somewhere_or_says_why_not`、`the_window_of_an_app_is_one_the_user_can_see`、`a_program_can_be_asked_for_by_its_number`。
  - `claude_says_for_sure_that_it_waits_and_when_a_limit_ends`：第二行写明工具，Claude 的通知没有链接，文案区分「等你批准」与「可能在等你批准」。
- [x] **Step 2–4:** 同上，`cargo test -p agentdesk-probe --features desktop`。

### Task 6: 界面

**Files:** Create `src/Sources.tsx`。Modify `src/{model,sessions}.ts`，`src/{main,Live,Details,Settings,Island}.tsx`，`src/{style,island}.css`，`scripts/check-desktop.py`

- [x] **Step 1:** 先写 `check-desktop.py --claude`：合成一份 Claude 目录和一份 Codex 目录，检查来源标签、切换、数据源页、状态文案、灵动岛、通知文字和「打开 Claude」。其余模式也把 `CLAUDE_CONFIG_DIR` 指向不存在的临时目录。预期失败。
- [x] **Step 2:** 实现，`pnpm build` 后重编桌面端，五种旧模式和新模式全部通过，770 px 宽不溢出，浅色深色各看一遍。

### Task 7: 收尾

- [x] README、路线图、使用说明、试用任务和反馈模板写明 Claude Code。版本改为 0.5.0，重拍受影响的截图。
- [x] 全部检查通过后 `python scripts/build-msi.py` 和 `--verify`。
- [x] 用真实目录只读启动一次开发版，核对两边的总数。更新记忆。
