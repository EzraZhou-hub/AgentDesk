AgentDesk 0.1.7 | Windows x64 | 内部试用 / Internal trial

中文使用说明

从主窗口左下角或托盘右键菜单打开「设置」。开机自启默认关闭，开启后在当前用户登录 Windows 时静默启动到托盘。外观可跟随系统。灵动岛可设置空闲显示、大小、背景不透明度、结束提示时长和重置位置。

关闭窗口后，AgentDesk 会在系统托盘继续监测。单击托盘图标可恢复窗口。升级前请右键点击托盘图标，选择「退出 AgentDesk」。

屏幕顶部的灵动岛显示正在调用的工作空间、本轮用量和用时，没有调用时显示今日用量。鼠标停留可展开明细，单击打开主窗口，按住可拖动。有全屏程序时自动隐藏。右键点击托盘图标，用「显示灵动岛」打开或关闭。

需要 Windows x64 和已安装的 Microsoft Edge WebView2 Runtime。安装包未签名，未捆绑运行时。离线机器请预先准备 Microsoft WebView2 Evergreen 独立安装程序 x64。

升级前请关闭 AgentDesk，安装程序会替换旧版并保留用户数据。双击 AgentDesk-0.1.7-x64-Setup.exe 并确认安装。安装完成后，当前用户的桌面和开始菜单都会创建 AgentDesk 快捷方式。正常启动会自动只读扫描 CODEX_HOME 下的 sessions，未设置时使用当前用户的 .codex\sessions。打开后停在「实时监测」，显示正在调用的工作空间、模型和 Token 用量，每次模型调用结束后约 1 秒更新。「用量概览」显示近 7 天用量，Codex 每结束一轮会自动更新。点击事件可核对来源、行号和计数变化。

如需跳过自动扫描，安装后按 Win + R，输入 "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan，跳过启动扫描。在「数据源」可关闭启动扫描、重新自动识别或手动选择其他日志目录。未找到日志且没有缓存时会显示空状态。缓存含本地路径、项目、模型和会话标识，请勿分享私人数据。

默认程序目录为 %LOCALAPPDATA%\Programs\AgentDesk，数据目录为 %LOCALAPPDATA%\AgentDesk。要更换数据位置，先退出，创建独立的可写目录，然后复制开始菜单的快捷方式，在副本的目标路径结束引号后添加空格及 --data-dir "D:\AgentDeskData"。替换为实际目录，避免与日志目录重叠。以后使用该快捷方式。原数据保留在旧位置。

外部目录的统计缓存可在「数据源」中清空。通过 Windows 设置中的应用列表卸载程序。卸载保留数据。退出程序后，如需清理浏览器数据，仅删除所用数据目录中确认由 AgentDesk 创建的 webview 子目录。这会重置外观偏好。切勿删除源日志或整个自定义目录。

English guide

Open 设置 from the sidebar or tray menu. 开机自启 starts AgentDesk in the tray at Windows sign-in for this user only and is off by default. Choose the system, light or dark theme and adjust island visibility, compact strip size, background opacity, completion duration and position.

Closing the window keeps monitoring active in the system tray. Click the tray icon to restore the window. Before upgrading, right-click the icon and select 退出 AgentDesk to quit.

A small black island at the top of the screen shows the workspace in use with the tokens and duration of its current turn, or today's tokens when nothing is running. Rest the pointer on it for details, click it to open the window, or drag it elsewhere. It hides while an app is full screen. Turn it on or off with 显示灵动岛 in the tray menu.

Requires 64-bit Windows and Microsoft Edge WebView2 Runtime. This unsigned installer does not include the runtime. For offline systems, prepare the x64 Evergreen Standalone Installer in advance.

Close AgentDesk before upgrading. Setup replaces the previous version and keeps user data. Double-click AgentDesk-0.1.7-x64-Setup.exe and confirm the per-user installation. Shortcuts appear on your desktop and Start menu. A normal launch automatically reads sessions under CODEX_HOME or, if unset, %USERPROFILE%\.codex\sessions. It opens on 实时监测, which shows the workspaces and models in use and their tokens about a second after each model call ends. The overview (用量概览) shows the last seven days and updates when a Codex turn ends. Open an event to inspect its source, line and delta. The interface is in Chinese.

To skip the initial scan, press Win + R and enter "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan to skip startup scanning. Under 数据源, disable scanning on startup, retry detection or choose another log directory. If logs and cache are unavailable, the dashboard stays empty. Scanning is read-only. Cache metadata includes paths, projects, models and session IDs. Keep it private.

Program files are under %LOCALAPPDATA%\Programs\AgentDesk. Data defaults to %LOCALAPPDATA%\AgentDesk. To use a separate writable folder, quit, create the folder, copy the Start shortcut and append a space followed by --data-dir "D:\AgentDeskData" to the target. Substitute your own folder, separate from the log source. Launch via the copy. Existing data stays in its original location.

Clear statistics from 数据源 after selecting an external source. Uninstall from Windows Settings. Data is retained. To reset WebView data and appearance, quit and remove only the webview subfolder created by AgentDesk inside the active data folder. Keep source logs and unrelated files intact.
