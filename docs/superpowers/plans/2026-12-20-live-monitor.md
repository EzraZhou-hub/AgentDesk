# 「实时监测」页 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 AgentDesk 里实时显示每个工作空间正在调用的模型及其 Token 用量。

**Architecture:** `agentdesk-ledger` 新增纯逻辑模块，逐行更新单份日志的状态并汇总。`agentdesk-scanner` 新增监测器，每次只读日志的新增行。桌面程序提供 `live` 命令，前端每秒查询一次并渲染新页面。

**Tech Stack:** Rust 2024（serde_json、chrono）、Tauri 2、React 19、TypeScript、CSS。

**Spec:** `docs/superpowers/specs/2026-12-20-live-monitor-design.md`

## Global Constraints

- 不新增依赖。对来源目录只读，不联网，快照里不得出现对话内容。
- 阈值：安静 15 分钟为可能已中断，2 小时后移除，刚结束的保留 30 分钟，近期用量取 5 分钟，图表 30 个一分钟格，最近调用 10 条。
- 界面文案为中文，沿用现有颜色变量、深浅主题和最小窗口 770×600。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`、`cargo test --workspace --all-features --locked`、`pnpm build` 全部通过。
- 工作树里有压缩日志功能的未提交改动，不得回退。不提交、不推送，由用户决定。

## Review Focus

1. Codex 中途退出，没有结束记录：15 分钟后标为可能已中断，2 小时后消失（Task 1）。
2. 概览刷新时 Codex 正在写日志：不得显示「来源不可用」（Task 3）。
3. 恢复几天前的会话：模型和空间正确，旧用量不算新用量（Task 2）。
4. 监测期间日志目录离线又恢复：提示读取失败，恢复后自动继续（Task 2、5）。
5. 会话目录里有日志副本：只计一次（Task 1）。

---

### Task 1: 单份日志的实时状态与汇总

**Files:**
- Create: `crates/ledger/src/live.rs`
- Modify: `crates/ledger/src/lib.rs`（`pub mod live;`）、`crates/ledger/src/input.rs`（`label`、`reasoning_effort` 改为 `pub(crate)`，抽出 `time`）、`crates/ledger/src/report.rs`（`Totals` 加 `Clone`，`add` 改为 `pub(crate)`）
- Test: `crates/ledger/tests/live.rs`

**Interfaces（Produces）:**
- `Session::default()`、`Session::apply(&mut self, row: &[u8]) -> bool`（本行是否结束了一轮）、`Session::active(&self, now) -> bool`、`Session::prune(&mut self, now)`
- `live::stamp(row: &[u8]) -> Option<DateTime<Local>>`、`live::current(time, now) -> bool`（今天，或 2 小时内）
- `live::summarize(sessions, now) -> Live`
- `Live { now, today, recent: Totals, workspaces: Vec<Workspace>, chart: Vec<Series>, calls: Vec<Call> }`
- `Workspace { project, state, since, models }`，`Model { model, reasoning_effort, state, sessions, turn, last, context }`，`State { Running, Stalled, Idle }`，`Series { model, minutes }`，`Call { time, project, model, usage }`

- [x] **Step 1: 写失败的测试**
  - `a_turn_is_running_until_its_end_record`：开始后为 `running`，模型和强度来自 `turn_context`，`since` 为开始时间。结束后为 `idle`，`apply` 仅在结束行返回 `true`。
  - `each_call_counts_once_and_inherited_history_does_not`：首个累计值 61,000,000、单次值 120，重复记录一次，再来一次 80，`today.total == 200`。
  - `models_in_one_workspace_stay_apart_and_sessions_of_one_model_join`：同目录的主模型与 `codex-auto-review` 为两行，两个主会话合为一行且 `sessions == 2`。
  - `silence_marks_a_turn_as_stalled_then_drops_it`：14 分钟 `running`，16 分钟 `stalled`，121 分钟后不在列表。
  - `copies_of_a_log_count_once`：同一内容喂两个 `Session`，总量不变，`sessions == 1`。
  - `today_and_the_chart_follow_the_clock_across_midnight`：23:50 的调用在 00:10 不计入今日，但仍在图表里。
  - `opening_an_old_session_is_not_activity`：只有 `thread_settings_applied` 时列表为空。
  - `damaged_rows_and_odd_values_are_ignored`：坏 JSON、`info: null`、缓存大于输入都不改变总量。
  - `a_new_turn_replaces_one_that_never_ended`、`logs_without_turn_records_still_show_their_calls`、`finished_workspaces_fade_and_running_ones_come_first`、`summaries_hold_no_message_text`。
- [x] **Step 2:** `cargo test --locked -p agentdesk-ledger --test live`，预期编译失败。
- [x] **Step 3:** 实现 `live.rs`。图表格序号为 `29 - (now 分钟 - 调用分钟)`，未来时间归入最后一格。
- [x] **Step 4:** 同一命令，预期 12 项通过。

### Task 2: 只读新增行的监测器

**Files:**
- Create: `crates/scanner/src/live.rs`
- Modify: `crates/scanner/src/lib.rs`（`pub mod live;`）、`crates/scanner/Cargo.toml`（chrono 加 `serde` 特性）、`crates/ledger/src/input.rs`（`discover` 改用目录项自带属性，不再逐个打开文件）
- Test: `crates/scanner/tests/live.rs`

**Interfaces:**
- Consumes: Task 1 全部，`open_source(path, roots) -> io::Result<(File, String)>`
- Produces: `Monitor::open(root: &Path) -> io::Result<Monitor>`、`Monitor::poll(&mut self, now) -> io::Result<()>`、`Monitor::view(&self, now) -> View`，`View { finished: u64, unreadable: usize, #[serde(flatten)] live: Live }`

- [x] **Step 1: 写失败的测试**
  - `rows_appear_while_codex_keeps_the_file_open`：写入句柄不关闭，每次 `poll` 都能看到新增。
  - `an_unfinished_row_waits_and_counts_once`：先写半行，再补全。
  - `old_sessions_stay_unread_until_resumed`：旧会话不出现。恢复后模型和空间来自历史，今日只含新调用。
  - `rewritten_and_deleted_logs_do_not_double_count`：缩短、同名替换、删除。
  - `an_offline_folder_is_an_error_and_recovers`。
  - `finished_turns_are_reported_after_the_first_look`：首次读取不增加 `finished`，之后每轮加一。
  - `snapshots_never_contain_conversation_text`。
  - `many_idle_logs_are_checked_in_batches`：600 份旧日志，恢复其中一份，3 次 `poll` 内出现。
  - `a_new_day_lets_go_of_finished_sessions`、`archives_and_other_files_are_left_alone`、`one_locked_log_does_not_hide_the_others`。
- [x] **Step 2:** `cargo test --locked -p agentdesk-scanner --test live`，预期编译失败。
- [x] **Step 3:** 实现 `live.rs`。已读位置只推进到最后一个完整行；文件标识变化或长度小于已读位置时从头读取。
- [x] **Step 4:** 同一命令，预期 11 项通过。

### Task 3: 扫描时允许日志继续变长

**Files:**
- Modify: `crates/scanner/src/lib.rs`（`refresh` 内的 `read`）
- Test: `crates/scanner/tests/cache.rs`

- [x] **Step 1:** 写失败的测试 `a_log_that_codex_is_still_writing_is_not_a_failed_source`：另一线程持续追加（有行数上限），连续 20 次扫描都为 `fresh`，停止后计入新增行。
- [x] **Step 2:** 运行该测试，预期扫描失败。
- [x] **Step 3:** 仅当文件标识变化、长度变小，或长度相同而修改时间改变时返回 `SourceError`。
- [x] **Step 4:** `cargo test --locked -p agentdesk-scanner`，预期全部通过。

### Task 4: 桌面命令 `live`

**Files:**
- Modify: `src-tauri/desktop/app.rs`、`src-tauri/desktop/main.rs`

**Interfaces（Produces）:** 命令 `live`，返回 `View | null`。未连接日志时为 `null`，读取失败时返回错误文本。

- [x] **Step 1:** 写失败的测试 `live_view_follows_the_selected_source`：无来源为 `None`，有来源返回快照，切换来源后只含新来源。
- [x] **Step 2:** `cargo test --locked -p agentdesk-probe --features desktop --bin agentdesk`，预期编译失败。
- [x] **Step 3:** 实现 `watch(watched: &mut Option<(PathBuf, Monitor)>, root: Option<PathBuf>, now) -> io::Result<Option<View>>` 和命令，在阻塞线程里运行。
- [x] **Step 4:** 同一命令，预期全部通过。

### Task 5: 页面与自动更新

**Files:**
- Create: `src/Live.tsx`
- Modify: `src/model.ts`（类型与时间格式）、`src/main.tsx`（导航、默认页、自动更新）、`src/style.css`、`src-tauri/desktop/smoke.js`

**Interfaces（Produces）:** `useLive(): { view?: LiveView | null; colors; error: string }`、`LivePage({ live, busy, connect })`

- [x] **Step 1:** 上一次查询返回后再等 1 秒发起下一次，不并发。失败时保留上次数据并提示正在重试。
- [x] **Step 2:** 图表颜色跟随模型，首次出现时固定，排名变化不换色。
- [x] **Step 3:** 轮次结束后静默刷新：不显示进度横幅，不重置页码和筛选，至少相隔 15 秒。手动操作先等待静默刷新完成。
- [x] **Step 4:** `pnpm build` 通过。

### Task 6: 界面验证与说明

**Files:**
- Modify: `scripts/check-desktop.py`、`README.md`、`docs/trial/README.txt`、`docs/trial/tasks.md`

- [x] **Step 1:** 脚本适配新的默认页，并新增实时场景：保持句柄打开写入日志，断言页面依次显示正在调用、用量增长、已结束，概览随后自动更新。
- [x] **Step 2:** 在真实窗口检查深浅主题和 770、1000、1280 宽度。
- [x] **Step 3:** 运行 Global Constraints 中的全部检查。
- [x] **Step 4:** 更新说明。
