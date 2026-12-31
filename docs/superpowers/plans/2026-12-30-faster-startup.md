# 启动扫描提速实施计划

**目标**：启动等待的时间不再随日志的总大小增长。

**设计**：[2026-12-30-faster-startup-design.md](../specs/2026-12-30-faster-startup-design.md)，用户 2026-12-30 批准，在原会话里直接实施。

## 约束

- 统计规则、`Log::RULES`、界面样式和设置都不变。
- 旧缓存继续可用，不重新解析。
- 不动 `docs/roadmap.md` 里用户还没提交的改动，只在其上补版本。
- 提交由用户决定。

## 任务 1：没变的 Codex 日志不再重读

文件：`crates/ledger/src/input.rs`、`crates/scanner/src/lib.rs`，测试 `crates/scanner/tests/cache.rs`。

- `Log` 加 `#[serde(default)] version: Option<(u64, SystemTime)>`，记文件本身的长度和修改时间。
- `ReadMode` 加 `Verified`：内容没变，但 `version` 是新的。计入 `unchanged`，并且要保存。
- `Log::read` 先比较 `path` 和 `version`，相同就返回 `Unchanged`，不读内容。

- [x] 测试 `an_untouched_log_is_not_read_again`：普通日志和 `.zst` 各一份。内容换成同样长度、时间改回原值后，仍是 `unchanged` 且总量不变，`Mode::Rebuild` 能得出新的总量。
- [x] 测试 `a_log_with_a_new_time_is_verified_once`：只改时间，`unchanged` 为 1，缓存里的 `version` 是新的。
- [x] 测试 `a_cache_without_file_times_stays_good`：从缓存里删去 `version`，再扫描 `unchanged` 为 1 且 `version` 补上。
- [x] 先看到失败，再实现，再看到通过。

## 任务 2：后端先给出上次的结果

文件：`src-tauri/desktop/app/sources.rs`、`src-tauri/desktop/app.rs`、`crates/scanner/src/live.rs`，测试在各自文件里。

- `sources::change` 加动作 `recall`：对 `find()` 的每个目录用 `Mode::Cached`，没有缓存的略过。都没有时返回 `(None, None)`。
- `update_source`：清空已连接来源从 `startup` 挪到 `recall`，两者都遵守 `skip_scan`。
- `Monitor::learn(&mut self, answers: Answers)` 把回答时间补给 `Plan`，不重新开始监测。
- `app::learn(watched: &mut [Watched], old: &Sources, new: &Sources)`：来源换成新的扫描结果时调用上一项。

- [x] 测试 `the_last_result_comes_before_the_scan`：没有缓存时为空；只有一边有时只给那边；日志变化后 `recall` 仍是旧总量，`startup` 是新总量。
- [x] 取消扫描后上次的结果还在：没有单独写 Rust 测试，由 `check-desktop.py --start` 在真实窗口里覆盖。
- [x] 测试 `answers_from_a_later_scan_reach_the_monitor`：旧账本缺一次回答，补上后重置时间与直接用新账本相同，且没有新的提醒。

## 任务 3：页面分两步启动

文件：`src/main.tsx`，检查 `scripts/check-desktop.py`。

- `update('startup')` 先调用 `recall`。有结果就立即显示，随后的扫描不重置页面、日期和筛选。
- 有上次结果时，扫描满 1 秒才显示进度条。
- 扫描失败或取消且有上次结果时，提示「没有更新成功，显示的是上次的结果。」加原因。

- [x] 界面检查：第二次打开时先出现旧数字，再变成新数字，扫描期间选的页面和筛选还在。

## 任务 4：核对和发布

- [x] 全部 Rust 测试、界面检查、`clippy`、`fmt`、`tsc`。
- [x] 真实日志：新旧程序的统计逐项一致，对比耗时。
- [x] 版本改为 0.6.1，更新 README 和路线图，生成安装包。

## 复查时补上的

- 修改时间早于 1970 年的日志不再让扫描失败：测试 `a_log_with_an_odd_time_is_still_counted`。
- 打开时不再闪「尚未加载日志」，连上日志后立刻唤醒监测：由 `check-desktop.py --start` 覆盖。
- 数据源页只在真正扫描过后显示「最近扫描」。

## 最可能出问题的地方

- Codex 正在写的日志：长度变了就走原来的追加，不受影响。由现有测试 `a_log_that_codex_is_still_writing_is_not_a_failed_source` 覆盖。
- 扫描期间被压缩或还原：现有测试 `a_log_compressed_or_restored_during_the_scan_is_still_counted`。
- 网页重新加载：`recall` 先清空再读，行为与原来的 `startup` 相同。
- 缓存损坏或被另一个进程占用：`recall` 略过，照常扫描。
- 上次之后日志目录不见了：先显示上次结果，扫描后写明读不到。
