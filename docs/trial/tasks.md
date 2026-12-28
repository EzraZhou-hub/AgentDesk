# AgentDesk · 使用检查 / Quick check

1. 安装后从开始菜单打开 AgentDesk，查看是否识别到 Claude Code 和 Codex 会话。若没有日志，应显示空状态。
2. 在 Codex 中开始一轮对话，查看「实时监测」是否出现对应的会话和模型，用量是否在每次调用后增加，结束后状态是否改变。
3. 关闭窗口，在 Codex 中再开始一轮，查看屏幕顶部的灵动岛是否显示项目、本轮用量和用时。鼠标划过时它应只略微变大，停住片刻才展开明细。把它拖到别处，再单击会话以外的地方打开窗口。
4. 打开「用量概览」。有可确认的用量时，点击近 7 天用量图中的峰值，查看当天的项目排行。切换到会话，打开一条事件核对计数变化。
5. 点击刷新。如日志未变化，确认总量也不变。请勿发送日志、路径或私人截图。

6. 从主窗口和托盘分别打开设置，切换主题和灵动岛大小，修改空闲显示和提示停留时间。退出后再打开，检查是否保留。测试拖到副屏、移回主屏及恢复默认设置。
7. 如愿意测试开机自启，开启后重新登录 Windows，检查托盘中只有一个实例且不弹出主窗口。手动启动应恢复窗口。测试后关闭开机自启。
8. 在 Codex 中完成一次调用，把鼠标停在 Codex 卡片最下面的「额度剩余」上，把剩余比例和重置时间与官方客户端显示的对照。停用 15 分钟后再停上去，应写着「之后本机没有新的调用」，剩余比例不变。
9. 在同一项目里同时开始两个 Codex 会话，查看两行能否分清，状态和用量是否各归各的。
10. 在设置里发送一条测试通知。再切换到别的程序，让一轮持续 1 分钟以上，结束时应弹出一次通知，灵动岛也应自己放大几秒，收回后留下绿勾，展开看过后消失。Codex 提问或等待批准时，它应放大并写明在等什么，收回后仍是橙点。打开免打扰后重复一次，应当不弹通知，灵动岛也不放大，只留记号。
11. 单击灵动岛卡片里的会话，检查是否回到对应的会话。如用命令行，分别在终端开着一个和几个标签页时单击，后者应打开详情并写明原因。
12. 如使用 Claude Code，开始一轮对话，查看「实时监测」是否出现写着 Claude Code 的会话，提问、等待批准和结束时状态是否跟着变。在「用量概览」标题下方切换「全部」「Claude Code」「Codex」，后两项之和应等于全部，「全部」下的「每日用量」应有橙色和蓝色两条线。单击 Claude 桌面版的会话，应切换到 Claude 窗口。
13. 如安装了 Claude 桌面版，右键点它在任务栏右下角的图标。只要离上次更新已满 5 分钟，把鼠标停在 Claude 卡片最下面的「额度剩余」上，更新时间应在几秒内变成现在。再打开 Claude 的用量页，把剩余比例和带「约」的重置时间与它对照。再看灵动岛，收起时应只写 Token，展开后两边的额度在最下面。
14. 在 Claude Code 中开始一个步骤较多的任务，查看灵动岛和「实时监测」是否写出做到第几步，与 Claude 窗口里的清单对照。在设置里打开「显示会话名称和步骤」后，应能看到每一步写了什么。
15. 让一个任务继续运行，离开电脑 10 分钟以上再回来。灵动岛应弹出摘要，查看离开的时长、会话的结果和用量是否符合，再从展开的卡片打开一次。
16. 先不要打开另一边的桌面版。打开一个已经结束的会话的详情，交接的按钮应是灰的「先打开 Codex」或「先打开 Claude」，不能点。自己打开它之后一两秒，按钮应变成「交给 Codex」或「交给 Claude」。点它，看一遍要交过去的内容和草稿会被替换的提醒。内容应写明最近的要求、做到哪了和它最后说的话，与原会话对照。再点「填到」。那边应出现填好内容和项目目录的新会话，没有自动发送。没有填好时用「复制全文」粘贴。
17. 关掉 Codex 桌面版，单击它的一个会话，再单击它的一条通知。两次都应打开会话详情，写明 Codex 还没打开，Codex 也没有被启动。
18. 在「实时监测」的会话上方切换「全部」「等你处理」「正在调用」，应只列出对应的会话。对比两张卡上的曲线，用量大的一边应更高。切换到深色模式再看一遍。
19. 在「实时监测」会话列表的最下面点开「更早的会话」。应按天列出近 7 天的会话。找一个昨天没做完的，点它右边的「交给 Codex」或「交给 Claude」，应直接打开要交过去的内容。再看看有没有漏掉自己记得的会话。
20. 让两个会话同时运行。灵动岛应写出先开始的那个，另一个是带项目首字的小圆，列了步骤的，外圈应跟着走。其中一个满 1 分钟后结束时，灵动岛应自己放大，点一下应切换过去。

## English

1. Open AgentDesk from Start. Check that it detects your Claude Code and Codex sessions or shows an empty dashboard if no logs are available.
2. Start a Codex turn. Check that 实时监测 shows its session and model, that the tokens grow after each call, and that the state changes when the turn ends.
3. Close the window and start another Codex turn. Check that the island at the top of the screen shows the project, the tokens and the duration. Pass over it with the pointer: it should only swell a little. Rest on it for a moment for details, drag it elsewhere, then click it beside the sessions to open the window.
4. Open 用量概览. With confirmed usage, select the busiest day, review the project ranking, then open a session and inspect an event.
5. Refresh. With unchanged logs the total should stay the same. Keep your logs, paths and screenshots private.

6. Open settings from the sidebar and tray. Check theme, strip size, idle visibility and 提示停留时间 (how long it stays larger) after restarting. Move the island between screens, recenter it and restore its defaults.
7. Optionally enable 开机自启, sign back into Windows and verify one tray instance without a main window. Launch manually to restore the window, then disable 开机自启.
8. After a Codex call, rest the pointer on 额度剩余 at the bottom of the Codex card and compare the quota left and the reset times with the official client. Leave Codex idle for 15 minutes and look again. It should then say 之后本机没有新的调用, with the same numbers.
9. Start two Codex sessions in the same project. Check that you can tell the two rows apart and that each has its own state and tokens.
10. Send a test notification from the settings. Switch to another program and let a turn run for more than a minute. One notification should appear when it ends, and the island should grow for a few seconds and then keep a green check until you have opened it. When Codex asks something or waits for an approval, the island should grow, say so and keep an orange dot. Repeat with 免打扰 on. No notification should appear, and the island should only show the mark.
11. Click a session on the island card and check that it leads to that session. With the command line, try it with one terminal tab and with several. In the second case the details should open and say why.
12. If you use Claude Code, start a turn. Check that 实时监测 shows a session marked Claude Code and that its state follows when it asks something, waits for an approval or ends. Switch between 全部, Claude Code and Codex below the title of 用量概览. The last two should add up to the first, and with 全部 the chart 每日用量 should have an orange and a blue line. Click a session of the Claude app and check that its window comes to the front.
13. If you have the Claude desktop app, right-click its icon at the right end of the taskbar. If the last update was at least five minutes ago, rest the pointer on 额度剩余 at the bottom of the Claude card. The time of the update should become the current time within seconds. Then open the usage page of Claude and compare the quota left and the reset times marked 约 with it. The line of the island should only have tokens, and its card should list both quotas at the bottom.
14. Start a task with several steps in Claude Code. Check that the island and 实时监测 say which step it is at, and compare it with the list in the window of Claude. Turn on 显示会话名称和步骤 in the settings and check that you can read the steps.
15. Let a task run, leave the computer for more than 10 minutes and come back. The island should show a summary. Check the time, how the sessions came out and the tokens, then open it once more from the card of the island.
16. Keep the other app closed and open the details of a session that has ended. The button should be gray, say 先打开 Codex or 先打开 Claude and do nothing. Open the app yourself: a second or two later the button should say 交给 Codex or 交给 Claude. Choose it, read the text and the note that an unsent draft will be replaced. The text should have your latest request, how far it got and what the assistant said last, so compare it with the session. Then press 填到. A new session with the text and the project folder should appear there, and nothing should be sent by itself. If nothing is filled in, use 复制全文 and paste it.
17. Close the Codex app and click one of its sessions, then one of its notifications. Both times the session details should open and say that Codex is not open, and Codex should not start.
18. Above the sessions of 实时监测 switch between 全部 (all), 等你处理 (waiting for you) and 正在调用 (running). Only those sessions should be listed. Compare the lines on the two cards: the app that used more should reach higher. Look at both again in dark mode (深色模式).
19. At the bottom of the sessions of 实时监测 open 更早的会话 (earlier sessions). It should list the sessions of the last seven days by day. Pick one of yesterday that was not finished and choose 交给 Codex or 交给 Claude next to it. The text to hand over should open at once. Check whether a session you remember is missing.
20. Let two sessions run at the same time. The island should name the one that began first and show the other as a ring around the first letter of its project, which follows the steps if it has a list. When one of them ends after a minute or more, the island should grow by itself, and a click should lead there.

[匿名反馈 / Feedback](feedback.md)
