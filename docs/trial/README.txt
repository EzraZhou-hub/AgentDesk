AgentDesk 0.5.0 | Windows x64 | 内部试用 / Internal trial

中文使用说明

AgentDesk 同时读取 Codex 和 Claude Code 的本机日志。两边都有会话时，会话、灵动岛和通知都写明是哪个工具，用量概览、事件明细和数据源的标题下方可切换「全部」「Codex」「Claude Code」。只用其中一个也可以。

「实时监测」和灵动岛把每个会话单独列出。黄点表示等你回答或批准，红点表示本轮失败。Claude Code 会写明在等你批准。Codex 不记录批准请求，所以「可能在等你批准」是推测，已经批准但运行很久的命令也会这样显示。需要处理、满 1 分钟的一轮结束和额度偏低时各发一次 Windows 通知，可在设置里分别关闭、更换提示音或打开免打扰。看不到通知时，请检查 Windows 的「设置 > 系统 > 通知」。

单击灵动岛里的会话或单击通知可切换过去。Codex 桌面版会打开对应的会话，Claude 桌面版只切换到它的窗口。命令行会话只在能确定唯一的终端窗口时切换过去，否则打开会话详情并写明原因。编辑器里的会话目前只能查看详情。会话名称来自对话内容，默认不显示，可在设置里打开。

「实时监测」顶部和灵动岛显示 Codex 订阅额度的剩余比例和重置时间。数字来自 Codex 写在本机日志里的官方记录，每次调用后更新，不联网查询。Claude Code 的日志里没有剩余比例，只在额度用完时显示重置时间。剩余 20% 及以下变黄，5% 及以下变红，刚变色时灵动岛提醒 8 秒。标明「可能过时」表示超过 15 分钟没有新记录。没有 5 小时限制的套餐只显示 7 天。

从主窗口左下角或托盘右键菜单打开「设置」。开机自启默认关闭，开启后在当前用户登录 Windows 时静默启动到托盘。外观可跟随系统。灵动岛可设置空闲显示、大小、背景不透明度、提示停留时间和重置位置。

关闭窗口后，AgentDesk 会在系统托盘继续监测。单击托盘图标可恢复窗口。升级前请右键点击托盘图标，选择「退出 AgentDesk」。

屏幕顶部的灵动岛优先显示等你处理的会话，其次是正在调用的项目、本轮用量和用时，没有调用时显示今日用量。鼠标停留可展开最多 5 个会话，单击会话切换到它所在的窗口，单击其他地方打开主窗口，按住可拖动。有全屏程序时自动隐藏。右键点击托盘图标，用「显示灵动岛」打开或关闭。

需要 Windows x64 和已安装的 Microsoft Edge WebView2 Runtime。安装包未签名，未捆绑运行时。离线机器请预先准备 Microsoft WebView2 Evergreen 独立安装程序 x64。

升级前请关闭 AgentDesk，安装程序会替换旧版并保留用户数据。双击 AgentDesk-0.5.0-x64-Setup.exe 并确认安装。安装完成后，当前用户的桌面和开始菜单都会创建 AgentDesk 快捷方式。正常启动会自动只读扫描 CODEX_HOME 下的 sessions 和 CLAUDE_CONFIG_DIR 下的 projects，未设置时使用当前用户的 .codex\sessions 和 .claude\projects。打开后停在「实时监测」，显示各会话的状态、模型和 Token 用量，每次模型调用结束后约 1 秒更新。「用量概览」显示近 7 天用量，每结束一轮会自动更新。点击事件可核对来源、行号和计数变化。

如需跳过自动扫描，安装后按 Win + R，输入 "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan，跳过启动扫描。在「数据源」可关闭启动扫描、重新自动识别或手动选择其他日志目录。未找到日志且没有缓存时会显示空状态。缓存含本地路径、项目、模型和会话标识，请勿分享私人数据。

默认程序目录为 %LOCALAPPDATA%\Programs\AgentDesk，数据目录为 %LOCALAPPDATA%\AgentDesk。要更换数据位置，先退出，创建独立的可写目录，然后复制开始菜单的快捷方式，在副本的目标路径结束引号后添加空格及 --data-dir "D:\AgentDeskData"。替换为实际目录，避免与日志目录重叠。以后使用该快捷方式。原数据保留在旧位置。

外部目录的统计缓存可在「数据源」中清空。通过 Windows 设置中的应用列表卸载程序。卸载保留数据。退出程序后，如需清理浏览器数据，仅删除所用数据目录中确认由 AgentDesk 创建的 webview 子目录。这会重置外观偏好。切勿删除源日志或整个自定义目录。

English guide

AgentDesk reads the local logs of Codex and of Claude Code. With sessions of both, every session, the island and the notifications say which tool it is, and a switch below the title of 用量概览, 事件明细 and 数据源 shows both or one of them. Using only one of the two is fine.

实时监测 and the island list every session by itself. A yellow dot means that it asked you something (等你回答) or waits for your approval (等你批准), a red dot that its turn failed (失败). Claude Code says itself that it waits for an approval. For Codex it is a guess (可能在等你批准), because Codex does not log such requests, and a long command that you have approved looks the same. Windows shows one notification when a session needs you, when a turn of a minute or more ends and when the quota runs low. Under 设置 you can turn each kind off, choose a sound or switch on 免打扰 (do not disturb). If nothing appears, check Settings > System > Notifications in Windows.

Click a session on the island, or a notification, to go to it. The Codex app opens on that session. Of the Claude app only the window comes to the front. For the command line, AgentDesk only switches when there is a single terminal window it can be, and otherwise shows the session details with the reason. Sessions in an editor only have details for now. Session names come from the conversation, so they stay hidden until you turn them on.

The top of 实时监测 and the island show how much of your Codex subscription quota is left and when it resets. The numbers come from official records that Codex writes to its local logs after each call. AgentDesk does not go online for them. The logs of Claude Code have no such numbers, only the reset time once a limit is reached. They turn yellow at 20% and red at 5%, and the island says so for 8 seconds when that happens. 可能过时 means that nothing new was recorded for 15 minutes. Plans without a five hour limit show the seven day window only.

Open 设置 from the sidebar or tray menu. 开机自启 starts AgentDesk in the tray at Windows sign-in for this user only and is off by default. Choose the system, light or dark theme and adjust island visibility, compact strip size, background opacity, how long hints stay and position.

Closing the window keeps monitoring active in the system tray. Click the tray icon to restore the window. Before upgrading, right-click the icon and select 退出 AgentDesk to quit.

A small black island at the top of the screen shows the sessions that need you first, then the project in use with the tokens and duration of its current turn, or today's tokens when nothing is running. Rest the pointer on it to see up to five sessions, click one to go to it, click anywhere else to open the window, or drag it elsewhere. It hides while an app is full screen. Turn it on or off with 显示灵动岛 in the tray menu.

Requires 64-bit Windows and Microsoft Edge WebView2 Runtime. This unsigned installer does not include the runtime. For offline systems, prepare the x64 Evergreen Standalone Installer in advance.

Close AgentDesk before upgrading. Setup replaces the previous version and keeps user data. Double-click AgentDesk-0.5.0-x64-Setup.exe and confirm the per-user installation. Shortcuts appear on your desktop and Start menu. A normal launch automatically reads sessions under CODEX_HOME and projects under CLAUDE_CONFIG_DIR or, if unset, %USERPROFILE%\.codex\sessions and %USERPROFILE%\.claude\projects. It opens on 实时监测, which shows the state of each session, its model and its tokens about a second after each model call ends. The overview (用量概览) shows the last seven days and updates when a turn ends. Open an event to inspect its source, line and delta. The interface is in Chinese.

To skip the initial scan, press Win + R and enter "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan to skip startup scanning. Under 数据源, disable scanning on startup, retry detection or choose another log directory. If logs and cache are unavailable, the dashboard stays empty. Scanning is read-only. Cache metadata includes paths, projects, models and session IDs. Keep it private.

Program files are under %LOCALAPPDATA%\Programs\AgentDesk. Data defaults to %LOCALAPPDATA%\AgentDesk. To use a separate writable folder, quit, create the folder, copy the Start shortcut and append a space followed by --data-dir "D:\AgentDeskData" to the target. Substitute your own folder, separate from the log source. Launch via the copy. Existing data stays in its original location.

Clear statistics from 数据源 after selecting an external source. Uninstall from Windows Settings. Data is retained. To reset WebView data and appearance, quit and remove only the webview subfolder created by AgentDesk inside the active data folder. Keep source logs and unrelated files intact.
