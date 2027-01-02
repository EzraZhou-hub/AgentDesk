AgentDesk 0.6.4 | Windows x64 | 内部试用 / Internal trial

中文使用说明

AgentDesk 同时读取 Claude Code 和 Codex 的本机日志。「实时监测」里两个应用各有一张卡，分别列出正在做什么、今日和近 5 分钟的用量，中间的曲线是近 30 分钟的用量，两边刻度相同，最下面一行小字是剩余额度。会话、灵动岛和通知都写明是哪个应用。「用量概览」选「全部」时分别列出两边的用量，每日用量图也分开画，标题下方可切换「全部」「Claude Code」「Codex」。只用其中一个也可以。

「实时监测」和灵动岛把每个会话单独列出，在「实时监测」里可以只看等你处理或正在调用的。橙点表示等你回答或批准，红点表示本轮失败。Claude Code 会写明在等你批准。Codex 不记录批准请求，所以「可能在等你批准」是推测，已经批准但运行很久的命令也会这样显示。需要处理、满 1 分钟的一轮结束和额度偏低时各发一次 Windows 通知，可在设置里分别关闭、更换提示音或打开免打扰。看不到通知时，请检查 Windows 的「设置 > 系统 > 通知」。

会话自己列了步骤时，灵动岛写「3/5」，展开后和「实时监测」里写「第 3/5 步」并带进度条。没有列步骤的只写正在做什么。键盘和鼠标停了 10 分钟以上再动，灵动岛弹出一次摘要，写明离开期间哪些做完了、哪些失败了或在等你、用了多少 Token，30 分钟内可以从展开的卡片再打开。

会话失败或可能已中断时，可以在灵动岛里点「交给 Codex」或「交给 Claude」，其他会话在会话详情里交。结束满 30 分钟的会话会从列表里收走，在「实时监测」会话列表的最下面点开「更早的会话」，按天列出近 7 天的，每行右边就是交接按钮，昨天额度用完、没做完的任务从这里找。先自己打开另一边的桌面版，AgentDesk 不会替你启动它。没有打开时按钮是灰的「先打开 Codex」或「先打开 Claude」，这个功能用不了，打开后一两秒自动可用。窗口最小化也算打开，只留在托盘里不算。AgentDesk 从日志里摘出现在要做的、做到哪了和之前的来龙去脉，点「填到 Codex」或「填到 Claude」，那里会出现填好内容的新会话，由你检查后发送。你和它说过的话是原样引用的，可能提到项目以外的文件或地址，发送前请看一遍。没有填好时，点「复制」再粘贴过去。另一边新会话的输入框里有没发送的草稿时会被替换，填之前有提醒。交给 Claude 时，中文的逗号、冒号和括号会变成英文的，文件名里的也一样。Codex 桌面版在 Windows 里的名称可能是 ChatGPT。

单击灵动岛里的会话或单击通知可切换过去。Codex 桌面版会打开对应的会话，Claude 桌面版只切换到它的窗口。两边都要先由你打开，没有打开时不会启动它，改为打开会话详情并写明原因。命令行会话只在能确定唯一的终端窗口时切换过去，否则打开会话详情并写明原因。编辑器里的会话目前只能查看详情。会话名称和步骤的文字来自对话内容，默认不显示，可在设置里打开。

订阅额度只作参考，写在每张卡的最下面一行，灵动岛展开后也在最下面。鼠标停在卡片的这一行上，可以看到重置时间和更新时间。额度不联网查询，也不读取登录信息。Codex 的数字来自它写在本机日志里的官方记录，每次调用后更新。Claude 的数字来自 Claude 桌面版的本机记录，桌面版启动时更新一次。右键点它在任务栏右下角的图标也会更新，图标可能收在「^」里，之后 24 小时内每 5 到 15 分钟自动更新。Claude 的重置时间是推算的，前面带「约」，推算不出来时写「重置时间未知」。没有安装 Claude 桌面版时显示「暂无额度数据」。剩余 20% 及以下变橙，5% 及以下变红，刚变色时灵动岛提醒 8 秒并写明是哪个应用。Claude 的数字比实际晚几分钟是正常的。数字来自 20 多分钟前的记录、之后可能有变化时，行尾写着「截至」和记录的时间。Claude 的旧记录不变色，也不触发提醒。使用重置卡后，右键点 Claude 托盘图标，确认更新时间已变化。距离上次写入不足 5 分钟时可能要等下一次更新。两项已用 0% 对应两项剩余 100%，5 小时从下次使用开始，周额度仍按原有时间重置。没有 5 小时限制的 Codex 套餐只显示 7 天。

从主窗口左下角或托盘右键菜单打开「设置」。开机自启默认关闭，开启后在当前用户登录 Windows 时静默启动到托盘。外观可跟随系统。灵动岛可设置空闲显示、大小、背景不透明度、提示停留时间和重置位置。「回来时汇总」可选离开 10 分钟、30 分钟或 1 小时以上，也可以关闭。

关闭窗口后，AgentDesk 会在系统托盘继续监测。单击托盘图标可恢复窗口。升级前请右键点击托盘图标，选择「退出 AgentDesk」。

屏幕顶部的灵动岛优先显示等你处理的会话，其次是正在调用的项目、做到第几步、本轮用量和用时，没有调用时显示今日用量。一起跑的其他会话是小圆，中间是项目名的第一个字，外圈是步骤进度。会话结束、失败或等你处理时，它自己放大几秒，点一下就过去，收回后留下绿勾或感叹号，看过才消失。鼠标停留片刻可展开最多 5 个会话、今日用量和两边的额度，单击会话切换到它所在的窗口，单击其他地方打开主窗口，按住可拖动。有全屏程序时自动隐藏。右键点击托盘图标，用「显示灵动岛」打开或关闭。

需要 Windows x64 和已安装的 Microsoft Edge WebView2 Runtime。安装包未签名，未捆绑运行时。离线机器请预先准备 Microsoft WebView2 Evergreen 独立安装程序 x64。

升级前请关闭 AgentDesk，安装程序会替换旧版并保留用户数据。双击 AgentDesk-0.6.4-x64-Setup.exe 并确认安装。安装完成后，当前用户的桌面和开始菜单都会创建 AgentDesk 快捷方式。正常启动会自动只读扫描 CODEX_HOME 下的 sessions 和 CLAUDE_CONFIG_DIR 下的 projects，未设置时使用当前用户的 .codex\sessions 和 .claude\projects。打开后停在「实时监测」，显示各会话的状态、模型和 Token 用量，每次模型调用结束后约 1 秒更新。「用量概览」显示近 7 天用量，每次模型调用后自动更新，最多晚 15 秒，不用点刷新。点击事件可核对来源、行号和计数变化。

如需跳过自动扫描，安装后按 Win + R，输入 "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan，跳过启动扫描。在「数据源」可关闭启动扫描、重新自动识别或手动选择其他日志目录。未找到日志且没有缓存时会显示空状态。缓存含本地路径、项目、模型和会话标识，请勿分享私人数据。

默认程序目录为 %LOCALAPPDATA%\Programs\AgentDesk，数据目录为 %LOCALAPPDATA%\AgentDesk。要更换数据位置，先退出，创建独立的可写目录，然后复制开始菜单的快捷方式，在副本的目标路径结束引号后添加空格及 --data-dir "D:\AgentDeskData"。替换为实际目录，避免与日志目录重叠。以后使用该快捷方式。原数据保留在旧位置。

外部目录的统计缓存可在「数据源」中清空。通过 Windows 设置中的应用列表卸载程序。卸载保留数据。退出程序后，如需清理浏览器数据，仅删除所用数据目录中确认由 AgentDesk 创建的 webview 子目录。这会重置外观偏好。切勿删除源日志或整个自定义目录。

English guide

AgentDesk reads the local logs of Claude Code and of Codex. Under 实时监测 each of the two has a card of its own with what it is doing, the tokens of today and of the last five minutes, a line for the last 30 minutes on the same scale for both and, in small print at the bottom, the quota left. Every session, the island and the notifications say which of them it is. 用量概览 lists the tokens of both and draws them apart in its daily chart. A switch below its title and those of 事件明细 and 数据源 shows both or one of them. Using only one of the two is fine.

实时监测 and the island list every session by itself. The buttons above the list of 实时监测 only show those that wait for you (等你处理) or are running (正在调用). An orange dot means that it asked you something (等你回答) or waits for your approval (等你批准), a red dot that its turn failed (失败). Claude Code says itself that it waits for an approval. For Codex it is a guess (可能在等你批准), because Codex does not log such requests, and a long command that you have approved looks the same. Windows shows one notification when a session needs you, when a turn of a minute or more ends and when the quota runs low. Under 设置 you can turn each kind off, choose a sound or switch on 免打扰 (do not disturb). If nothing appears, check Settings > System > Notifications in Windows.

When a session keeps a list of its steps, the island says 3/5, and the open island and 实时监测 say 第 3/5 步 (step 3 of 5) with a bar. Without a list they only say what it is doing. When you come back after the keyboard and the mouse have been still for 10 minutes or more, the island shows a summary once: which sessions are done, which failed or wait for you, and how many tokens were used. For 30 minutes you can open it again from the card of the island.

When a session has failed or may have stopped, 交给 Codex or 交给 Claude on the island hands it over to the other app. For any other session the button is in its details. Sessions leave the list 30 minutes after they end. Open 更早的会话 (earlier sessions) at the bottom of the sessions of 实时监测 to find those of the last seven days, listed by day, each with the button next to it. A task that ran out of quota yesterday is there. Open the other app yourself first, AgentDesk never starts it. While it is not open the button is gray, says 先打开 Codex or 先打开 Claude (open it first) and cannot be used. It turns on by itself a second or two after you have opened the app. A minimized window counts as open, an icon in the tray alone does not. From the log AgentDesk takes what is to be done now, how far it got and what led there. Choose 填到 Codex or 填到 Claude: a new session with that text filled in appears there. You check it and send it yourself. It quotes you and the assistant word for word, so it can name files or addresses outside the project. Read it before you send it. If nothing is filled in, choose 复制 (copy) and paste it. An unsent draft in a new session of the other app is replaced, as a note says before. Claude turns full-width commas, colons and brackets into plain ones, in file names too. Windows may call the Codex app ChatGPT.

Click a session on the island, or a notification, to go to it. The Codex app opens on that session. Of the Claude app only the window comes to the front. Either app has to be open already: AgentDesk does not start it and shows the session details with the reason instead. For the command line, AgentDesk only switches when there is a single terminal window it can be, and otherwise shows the session details with the reason. Sessions in an editor only have details for now. Session names and the words of the steps come from the conversation, so they stay hidden until you turn them on.

What is left of your Claude and of your Codex subscription quota is there for reference, on the last line of each card and of the open island. Rest the pointer on that line of a card for the reset times and the time of the last update. AgentDesk does not go online for the quotas and does not read your sign-in. The numbers of Codex come from official records that it writes to its local logs after each call. Those of Claude come from local records of the Claude desktop app. It adds one when it starts and one when you right-click its icon at the right end of the taskbar, which may be hidden behind ^. For 24 hours after that click it adds one every 5 to 15 minutes. The reset times of Claude are worked out and marked 约 (about), or 重置时间未知 (unknown) where that is not possible. Without the Claude desktop app its card says 暂无额度数据 (no quota data). The numbers turn orange at 20% and red at 5%, and the island says so for 8 seconds when that happens. The numbers of Claude are normally a few minutes behind. Where a reading is more than 20 minutes old and may have changed since, the line ends with 截至 (as of) and its time. Old readings of Claude have no color and do not trigger alerts. After using a reset card, right-click the Claude tray icon and check the timestamp. Updates may take a few minutes. When both counters show 0% used, both balances are 100%. The next message starts a new five-hour window. The weekly schedule stays the same. Codex plans without a five hour limit show the seven day window only.

Open 设置 from the sidebar or tray menu. 开机自启 starts AgentDesk in the tray at Windows sign-in for this user only and is off by default. Choose the system, light or dark theme and adjust island visibility, compact strip size, background opacity, how long it stays larger when it tells you something, and position. 回来时汇总 sets how long you have to be away to get a summary, or turns it off.

Closing the window keeps monitoring active in the system tray. Click the tray icon to restore the window. Before upgrading, right-click the icon and select 退出 AgentDesk to quit.

A small black island at the top of the screen shows the sessions that need you first, then the project in use with its step and the tokens and duration of its current turn, or today's tokens when nothing is running. Other sessions at work are small rings around the first letter of their project, and the ring shows how far they are. When a session ends, fails or needs you, the island grows for a few seconds and says so. Click it to go there. A green check or an exclamation mark then stays until you have seen it. Rest the pointer on the island for a moment to see up to five sessions, today's tokens and both quotas, click one to go to it, click anywhere else to open the window, or drag it elsewhere. It hides while an app is full screen. Turn it on or off with 显示灵动岛 in the tray menu.

Requires 64-bit Windows and Microsoft Edge WebView2 Runtime. This unsigned installer does not include the runtime. For offline systems, prepare the x64 Evergreen Standalone Installer in advance.

Close AgentDesk before upgrading. Setup replaces the previous version and keeps user data. Double-click AgentDesk-0.6.4-x64-Setup.exe and confirm the per-user installation. Shortcuts appear on your desktop and Start menu. A normal launch automatically reads sessions under CODEX_HOME and projects under CLAUDE_CONFIG_DIR or, if unset, %USERPROFILE%\.codex\sessions and %USERPROFILE%\.claude\projects. It opens on 实时监测, which shows the state of each session, its model and its tokens about a second after each model call ends. The overview (用量概览) shows the last seven days and updates by itself after each model call, at most 15 seconds later. Open an event to inspect its source, line and delta. The interface is in Chinese.

To skip the initial scan, press Win + R and enter "%LOCALAPPDATA%\Programs\AgentDesk\agentdesk.exe" --no-scan to skip startup scanning. Under 数据源, disable scanning on startup, retry detection or choose another log directory. If logs and cache are unavailable, the dashboard stays empty. Scanning is read-only. Cache metadata includes paths, projects, models and session IDs. Keep it private.

Program files are under %LOCALAPPDATA%\Programs\AgentDesk. Data defaults to %LOCALAPPDATA%\AgentDesk. To use a separate writable folder, quit, create the folder, copy the Start shortcut and append a space followed by --data-dir "D:\AgentDeskData" to the target. Substitute your own folder, separate from the log source. Launch via the copy. Existing data stays in its original location.

Clear statistics from 数据源 after selecting an external source. Uninstall from Windows Settings. Data is retained. To reset WebView data and appearance, quit and remove only the webview subfolder created by AgentDesk inside the active data folder. Keep source logs and unrelated files intact.
