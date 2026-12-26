# AgentDesk

AgentDesk 是一款 Windows x64 桌面应用，在本机只读分析 Claude Code 和 Codex 的会话日志，实时显示两边各用了多少 Token。同时开着几个会话时，可以看到哪个正在调用、哪个在等你回答或批准、哪个失败了，关掉窗口也能从屏幕顶部的灵动岛和 Windows 通知里得知，点一下就能切换过去。还可以查看每天的 Token 用量、输入输出占比和模型分布，按工具、项目、模型或会话查找用量来源，再打开事件核对文件、行号和计数。两边的订阅额度各剩多少，写在卡片最下面作参考。

![AgentDesk 实时监测，Claude Code 和 Codex 各一张卡，使用合成日志展示](docs/screenshots/live.png)

![AgentDesk 灵动岛的空闲、调用中、等你批准、刚结束、额度偏低和展开六种状态，使用合成日志展示](docs/screenshots/island.png)

![AgentDesk 用量概览，使用合成日志展示](docs/screenshots/overview.png)

[开发路线图](docs/roadmap.md) · [深色模式预览](docs/screenshots/dark.png) · [使用说明](docs/trial/README.txt) · [试用任务](docs/trial/tasks.md) · [匿名反馈模板](docs/trial/feedback.md)

## 安装试用版

源码仓库不包含安装包。已有安装包时，请在装有 WebView2 的 Windows x64 电脑上双击 `AgentDesk-0.5.4-x64-Setup.exe` 并确认安装。升级前请关闭 AgentDesk，安装程序会替换旧版并保留用户数据。安装包未签名，仅供内部试用。卸载时会移除桌面和开始菜单的快捷方式，保留 `%LOCALAPPDATA%\AgentDesk` 中的用户数据。

## v0.5.4 新图标

桌面快捷方式、开始菜单、安装包、应用侧栏和 Windows 通知统一使用蓝橙双色的对话气泡图标。系统托盘使用简化版，方便在小尺寸下辨认。

## v0.5.3 以 Token 用量为主

「实时监测」的每张卡先用大号数字写今日和近 5 分钟的 Token，订阅额度退到最下面一行小字，只写每个窗口剩百分之几。重置时间和更新时间在鼠标停上去时显示。灵动岛收起时只写 Token，展开后额度也在最下面。额度的来源、推算办法和低额度提醒都没有变。

## v0.5.2 Claude 重置卡与额度更新

使用重置卡后，右键点一次 Windows 任务栏右下角的 Claude 图标。菜单刚打开时可能显示上次的结果，请看下方的更新时间。Claude 写入新记录后，AgentDesk 会自动读取。Claude 显示已用 0% 时，AgentDesk 显示剩余 100%。

## v0.5.1 Claude 和 Codex 分开显示

两个应用的额度、用量和会话分开列出，各按自己的规则统计，Codex 的数字与之前一致。只连接了其中一个时，会话和用量不另外标注。

| | Claude Code | Codex |
| --- | --- | --- |
| 日志位置 | `CLAUDE_CONFIG_DIR` 下的 `projects`，未设置时在 `%USERPROFILE%\.claude` | `CODEX_HOME` 下的 `sessions`，未设置时在 `%USERPROFILE%\.codex` |
| 用量 | 每次回答记录的用量，同一次回答只计一次 | 相邻累计值之差 |
| 输入 | 已含缓存输入和缓存写入 | 已含缓存输入 |
| 等待批准 | Claude Code 自己写明 | 日志不记录，只能推测 |
| 订阅额度 | 来自 Claude 桌面版的本机记录，重置时间靠推算 | 来自会话日志，重置时间是官方的 |
| 单击会话 | 桌面版切换到 Claude 窗口，不能定位到具体会话 | 桌面版打开对应的会话 |

- **实时监测**里每个应用一张卡，列出正在做什么、今日和近 5 分钟的用量，最下面是剩余额度。会话和最近调用逐行标出应用。
- **用量概览**选「全部」时，数字卡下面分别列出两个应用的总量、占比、输入和输出，单击切换到那个应用。「每日用量」的折线图每个应用一条线，柱状图把两边叠在一起，悬停可看当天各自的用量。
- **图表颜色**在近 30 分钟、「每日用量」和「模型分布」里一致：Claude 是橙色，Codex 是蓝色，只看其中一个时也不变。
- **切换**在用量概览、事件明细和数据源的标题下方，可选「全部」「Claude Code」「Codex」。用量排行多出「工具」一项。会话、灵动岛和通知都写明是哪个工具。
- **分叉**或继续旧会话时，Claude Code 会把历史复制到新日志。复制的部分只在原来的会话里计一次，事件明细标为「另一份日志已计入」。
- **子代理**的用量归到所属的会话，`.claude\worktrees` 下的工作树归到原项目。
- **差异**来自起标题、压缩上下文等后台调用，它们不写入日志，所以数字比官方合计略低。Claude Code 默认 30 天后删除旧日志，删除后不再计入。

目前只用 Claude 桌面版的真实日志核对过，命令行和编辑器的会话按官方文档实现。

## 会话状态、通知与跳转

「实时监测」和灵动岛把每个会话单独列出，同一项目并行的几个也分得清，按需要处理的程度排列。自动审查和子代理归到所属的会话。

| 显示 | 依据 |
| --- | --- |
| 等你批准 | Claude Code 写明在等你批准一步操作或计划，等满 5 秒后显示 |
| 可能在等你批准 | Codex 有一步要你批准的操作超过 20 秒没有结果。它不记录批准请求，所以这是推测，已经批准但运行很久的命令也会这样显示 |
| 等你回答 | 会话提了问题，日志里还没有你的回答 |
| 本轮失败 | 日志记录了错误，例如额度已用完、连接失败 |
| 正在调用 | 有本轮的开始记录，还没有结束记录 |
| 中断 | 日志记录了中断，或 Claude Code 没有做完就退出了 |
| 可能已中断 | 超过 15 分钟没有新记录 |

- **通知**在等你处理、本轮失败、可能已中断、满 1 分钟的一轮结束和额度偏低时各弹一次。同一次变化只提醒一次，重启后不补发。正在操作哪个工具的桌面版，就不弹那个工具的会话通知。回答或批准后自动撤回。
- **免打扰**可选 1 小时、到明天 8 点或一直开启，在设置、托盘菜单和灵动岛卡片上都能切换。
- **跳转**通过单击灵动岛里的会话、单击通知或会话详情里的按钮进行。Codex 桌面版会打开对应的会话，Claude 桌面版只切换到它的窗口。命令行会话只在能确定唯一的终端窗口时切换过去。终端已关闭、Windows 终端开着几个标签页或会话在编辑器里时，改为打开会话详情，并写明没有跳转的原因。
- **会话名称**由 Codex 和 Claude Code 根据对话内容起，默认不读取也不显示，可在设置中打开。

## 订阅额度

额度只作参考，放在不显眼的地方。「实时监测」每张卡的最下面一行写各个窗口剩百分之几，鼠标停上去或用 Tab 键选中，可以看到重置时间、倒计时和更新时间。灵动岛展开后也在最下面分别列出，收起时不写。AgentDesk 只读本机记录，不联网查询，也不读取登录信息。

| | Claude | Codex |
| --- | --- | --- |
| 来源 | Claude 桌面版记在本机的已用比例 | Codex 写在会话日志里的官方额度记录 |
| 更新 | 桌面版启动时，以及右键点它在任务栏右下角的图标时。点过之后的 24 小时内，用着电脑时每 5 到 15 分钟自动更新 | 本机每次调用之后 |
| 重置时间 | 记录里没有，按调用时间和归零的时间推算，前面带「约」 | 官方时间 |
| 写明「之后又用过」 | 本机有比额度记录更新的回答 | 超过 15 分钟没有新记录，之后本机又有调用 |

- **截至**写在这一行的末尾，表示数字来自 20 多分钟前的记录，之后可能有变化。Claude 的数字比实际晚几分钟是正常的，不另外标出。
- **上次剩余**表示 Claude 的记录超过 20 分钟，或记录之后本机又有回答。这样的数字不变色，也不触发低额度提醒。没有新调用时，其他设备的用量和重置卡也可能改变余额。
- **刷新 Claude** 时，右键点任务栏右下角的 Claude 图标，图标可能收在「^」里。距离上次记录不足 5 分钟时可能要等下一次写入。打开用量页不会同步这份文件。
- **使用重置卡** 后，两项已用比例归零时，5 小时从下次使用开始，7 天保留原先能推算出的下一次例行重置时间。重置卡不会清除今日 Token 用量。
- **窗口**按套餐实际情况显示。没有 5 小时限制的 Codex 套餐（如 Pro）只显示 7 天。
- **颜色**只在偏低时出现，剩余 20% 及以下为黄色，5% 及以下为红色。刚变黄或变红时，灵动岛用 8 秒提醒一次，写明是哪个应用。启动时已经偏低的额度只变色，不提醒。
- **重置**时间一过就显示「已重置」，不再沿用旧比例。在网页或其他设备上的用量，要等下一次更新后才能看到。
- **推算**不出来时写「重置时间未知」。先在网页或手机上用过 Claude，就无从得知 5 小时是从什么时候开始的，停用满 5 小时后又能算出来。额度用完时日志里有官方时间，以它为准。
- **暂无额度数据**表示没有找到记录或认不出它的格式。没有安装 Claude 桌面版的电脑看不到 Claude 的额度。它的记录文件没有公开说明，Claude 更新后格式可能变化，需要重新适配。使用第三方供应商的 Codex 会话不显示额度。

## 设置

点击主窗口左下角的「设置」，或右键托盘图标选择「设置…」。修改后自动保存。

[浅色设置面板](docs/screenshots/settings-light.png) · [深色设置面板](docs/screenshots/settings-dark.png)

- **开机自启**默认关闭。开启后，在当前用户的 Windows 启动文件夹创建 `AgentDesk Login.lnk`。登录时使用 `--background` 启动并驻留托盘，手动打开仍会显示主窗口。使用自定义数据目录时沿用该目录。是否启动扫描由「数据源」单独控制。
- **外观**可选跟随系统、浅色或深色。侧栏的快捷按钮切换为固定主题。
- **通知**可分别关闭「需要处理」「一轮结束」「额度偏低」，更换提示音或静音，并发送一条测试通知。看不到通知时，先检查 Windows 的「设置 > 系统 > 通知」。
- **灵动岛**可调整显示开关、空闲显示、收起时的大小、背景不透明度和提示停留时间。关闭空闲显示后，有调用、提示或会话等你处理时才显示。可拖动定位，也可移回主屏顶部。「恢复默认设置」仅重置灵动岛显示偏好和位置。

## 从源码构建

需要 Windows x64、MSVC C++ 工具链、Windows SDK、WebView2、Node.js 24、pnpm 和 Rust。构建安装包还需要 Python 3、MakeCab 和 .NET Framework 编译器。请在项目根目录运行以下命令。

```powershell
pnpm install --frozen-lockfile --ignore-scripts
pnpm desktop
.\target\debug\agentdesk.exe
```

打包时运行以下命令。只在 `target/trial/` 输出 EXE 安装程序。Windows Installer 包作为内部资源嵌入 EXE，SHA-256 会打印到终端。

```powershell
pnpm build
cargo build --release --locked -p agentdesk-probe --features desktop --bin agentdesk
python scripts/build-msi.py
python scripts/build-msi.py --verify
```

## 打开桌面开发版

双击 `target\debug\agentdesk.exe`，默认自动加载当前用户的 Claude Code 和 Codex 会话并停在「实时监测」，「用量概览」显示近 7 天统计。查找位置见上文的表格，缺少其中一个不算错误。支持用户目录联接，不搜索其他磁盘或归档目录。两个都没有日志，也没有可用缓存时，界面会提示并显示空状态。

- 点击窗口右上角的「×」或按 Alt+F4，AgentDesk 会隐藏到 Windows 系统托盘，继续监测已连接的日志目录。单击托盘图标或再次打开 AgentDesk 可恢复窗口。要完全退出或准备升级，请右键点击托盘图标，选择「退出 AgentDesk」。
- 「灵动岛」始终显示在其他窗口前面，不会抢走键盘焦点，有全屏程序时自动隐藏。
  - 有会话等你处理时，显示黄点或红点、项目、状态和已等时间，「+1」表示还有 1 个。单击后恢复平常的显示，失败的展开看过也算。
  - 平常显示正在调用的项目、本轮用量和用时，没有调用时显示今日用量。满 1 分钟的一轮结束后，用 5 秒显示这一轮的总用量和用时。
  - 鼠标停留片刻会展开卡片，列出最多 5 个会话的状态、本轮用量、缓存占比和上下文占用，下面是今日和近 5 分钟的用量，最后是两个应用的剩余额度，点图钉可固定展开。单击会话切换到它所在的窗口，单击其他地方打开主窗口，按住可拖到别处，位置会记住。
  - 点卡片上的「×」或在托盘菜单取消「显示灵动岛」可隐藏，再次勾选即可恢复。
- 「实时监测」每秒检查一次日志，只读新增部分，按会话和模型列出状态、本轮用量、最近一次调用和上下文占用。单击会话可查看判断依据、客户端、会话标识和日志文件。用量在每次模型调用结束后才写入日志，所以数字按次更新，不逐字跳动。
- 停在其他页面时，每结束一轮，统计会自动更新，两次之间至少相隔 15 秒。实时页的今日用量可能高于概览，因为概览把无法核对的调用放进「待核对」。
- 「选择日志目录」用于真实日志。程序按日志内容判断是哪个工具的，只替换那一个，并且只读扫描所选目录。Codex 未确认的初始用量进入待核对。
- Codex 压缩旧会话生成的 `.jsonl.zst` 也会统计，边解压边读取，不改动原文件。同名的两种日志并存时只计未压缩的一份，压缩包损坏或不完整时界面会提示，并只统计能读出的部分。
- 回退对话后，Codex 会为同一会话另建一份日志，开头写明接着哪一份的哪个位置。AgentDesk 用该位置的累计值作基线，几份日志都计入。被回退的调用也计入，因为用量已经产生。时间交错或接不上的日志放进「待核对」，不影响同一会话的其他日志。
- 「模型分布」和「用量排行 → 模型」列出筛选范围内已纳入用量的思考强度。打开「事件明细」可查看每轮的档位和日志原值，例如高（high）。未记录时显示“未知”，不会根据推理输出 Token 数推算。
- 在「数据源」可点击「自动识别」重新扫描，或关闭「启动时自动识别并读取本机会话」。手动选择其他目录只对本次运行生效。读过的目录暂时不见时，继续显示上一次的完整结果并提示，清空缓存后不再显示。
- 运行 `.\target\debug\agentdesk.exe --no-scan` 可跳过启动扫描。桌面程序不内置演示数据，清空缓存后显示空状态。开发用的 `fixtures` 仅供测试和命令行复验使用。

前端产物嵌入程序，启动后无需前端服务器。开发版默认在可执行文件旁的 `AgentDesk-data` 保存 WebView2 数据及 SQLite 缓存。开发时可传入已存在且与日志源分离的目录，例如 `.\target\debug\agentdesk.exe --data-dir .local/demo`。编译目录可能在清理构建时被删除，长期保留的缓存请放到独立目录。

## 启用 SQLite 并验证重扫

在项目根目录打开 PowerShell。首次使用请先按文末说明构建。数据目录必须存在且与来源互不重叠。以下命令仅使用合成样例。

```powershell
$exe = '.\target\debug\agentdesk-ledger.exe'
New-Item -ItemType Directory -Force .local/demo | Out-Null
$opts = @('--synthetic', '--data-dir', '.local/demo', 'fixtures/minimal')
& $exe @opts --progress --text
(& $exe @opts | ConvertFrom-Json).cache.counts
& $exe @opts --cached --text
& $exe @opts --rebuild --text
```

重扫应显示 `unchanged = 3`，确认总量仍为 **1,900**。Windows 控制台中按 Ctrl+C 可取消正在进行的扫描。未传 `--data-dir` 时不创建数据库。

如需清空演示数据目录内**所有来源的统计缓存**，单独运行 `& $exe --data-dir .local/demo --clear-cache`。这会保留来源日志、配置、WebView2 文件和用于并发保护的空锁文件。

## 查看七天用量与峰值来源

以下命令分别查看合成样例的七天报告、峰值当天用量最高的会话和未知模型的用量。

```powershell
$exe = '.\target\debug\agentdesk-ledger.exe'
& $exe --synthetic --text --day 2026-12-15 --days 7 fixtures/week
& $exe --synthetic --text --day 2026-12-15 --project 'D:\work\demo' --session week-a fixtures/week
& $exe --synthetic --text --unknown-model fixtures/week
```

七天确认 **562**，峰值日 **320**。其中 `week-a` 会话贡献 **180**，可追溯至 [a.jsonl](fixtures/week/a.jsonl) 第 7 行，基线在第 6 行。

去掉 `--text` 可获取 JSON。项目、模型、会话用 `--project`、`--model`、`--session` 精确匹配，多个条件取交集。可用 `--unknown-project` 或 `--unknown-model` 单独查看未知分组。

## 复算最小账本

查看每条记录的实际入账量和判断规则。

```powershell
$r = .\target\debug\agentdesk-ledger.exe --synthetic fixtures/minimal | ConvertFrom-Json
$r.confirmed
$r.events | Format-Table session, line, baseline_line, status, rule, counted_total
```

预期确认 **1,900**，A 两次分别计入 1,200 和 700。B 缺基线，完整副本见 `$r.sources` 的 `duplicate_of`。查看 `$r.projects`、`$r.models` 和 `$r.sessions` 可按确认用量从高到低核对来源。

```powershell
cargo run --locked -- --synthetic --day 2026-12-15 fixtures/minimal
cargo run --locked -- --synthetic fixtures/fork
cargo run --locked -- fixtures/mixed
cargo run --locked -- fixtures/rolled-back
cargo run --locked -- --claude --text fixtures/claude
```

- `fixtures/rolled-back` 是回退过一次的会话，预期确认 **2,150**。第二份日志第一次调用计入 300，基线在第一份第 4 行。
- `fixtures/claude` 是 Claude Code 的日志，命令行要加 `--claude`，一次只读一种工具。预期确认 **985**，分叉会话里复制的 2 次回答被排除。
- 仅对本仓库合成样例使用 `--synthetic`。常规模式忽略测试基线，首次观测保留为待核对。
- `--day today` 使用系统本地日期。`--days 7` 或 `--days 30` 以指定日期为最后一天，默认截至今天。省略两项时统计全部日期。可传多个目录，独立样例请分开复算。
- 程序向终端输出本机路径、会话标识和统计数据，请勿直接分享完整报告。统计结果不代表费用或订阅额度。

## 测试与验证

`fixtures/` 中的 JSONL 均为合成测试样例，请勿将个人会话日志放入该目录。安装 Python Playwright 并构建桌面开发版后，可运行 `python scripts/check-desktop.py` 验证界面，并分别加上 `--auto`、`--quota`、`--sessions`、`--claude` 和 `--scale-125` 验证启动扫描、Codex 额度、会话状态与通知、两个应用并列和缩放。检查只读临时目录里的合成日志，不弹窗口，也不发真通知。自己写脚本启动开发版时，除了 `CODEX_HOME` 和 `CLAUDE_CONFIG_DIR`，还要把 `AGENTDESK_CLAUDE_APP` 指向一个临时目录，否则会读到本机 Claude 桌面版的额度记录。

本机验证环境为 Windows x64、Rust 1.97 MSVC、VS 2022 C++ 工具链、Windows SDK 和 WebView2 Runtime。下列命令验证命令行和最小 WebView2 窗口。完整桌面端需先构建前端，见上文。以下临时目录设置仅影响当前 PowerShell 会话及其子进程。

```powershell
New-Item -ItemType Directory -Force target/tmp | Out-Null
$env:TMP = $env:TEMP = (Resolve-Path target/tmp).Path
cargo build --workspace --frozen
cargo fmt --all -- --check
cargo test --workspace --frozen
cargo clippy --workspace --all-targets --frozen -- -D warnings
.\scripts\check-webview.ps1
```

`--frozen` 使用已有依赖缓存和 Cargo.lock。新环境可先联网执行 `cargo fetch --locked --target x86_64-pc-windows-msvc`。只构建命令行可用 `cargo build --locked -p agentdesk-scanner`。独立统计库位于 `crates/ledger`，不依赖 SQLite。

验证脚本先故意传入重叠目录，预期输出拒绝信息。随后隐藏窗口加载本地页面并自动关闭，脚本检查 `.local/probe-<随机标识>/data/webview` 下的 `Local State` 文件，保留本次目录供核对。手动查看窗口可以运行以下命令。

```powershell
New-Item -ItemType Directory -Force .local/manual | Out-Null
.\target\debug\agentdesk-probe.exe --data-dir .local/manual --source fixtures/minimal
```

独立的 agentdesk-probe 验证程序只检查数据目录与来源路径的关系，不读取日志内容。数据目录和来源都必须已存在。
