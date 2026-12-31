# AgentDesk 界面与图标

让同时使用 Claude Code 和 Codex 的开发者一眼找到要处理的会话，比较两边的用量，再按需查看任务或日志详情。

## 工作台

- 每个页面用四档字号：30、18、14、13 像素。一组里只有一个 30 像素的数字，其余用 18 像素。窄窗口下，最大的数字随列宽缩小。
- 颜色只有两种用途：能点的用蓝色，状态用红、橙、绿。带底色的标签只给需要用户处理的状态，正在调用只写绿字，其余用灰字。图表和图标里的橙与蓝表示是哪个工具。
- 分隔线从文字起点开始。能点的行在悬停时亮起一块圆角底色，两侧各超出文字 12 像素，文字仍与卡片标题对齐。
- [实时监测](../screenshots/live.png) 的两条曲线都覆盖近 30 分钟，使用相同的纵轴刻度。每个点是该工具当分钟各模型的合计。上方数字分别显示今日和近 5 分钟用量。额度过期或已重置时，保留文字说明，隐藏进度环。
- 「等你处理」包含等待批准、等待回答和失败的会话。「正在调用」只显示进行中的会话。筛选只作用于会话列表。下方分钟图可用 Tab 进入，左右键查看相邻有调用的分钟，Home 和 End 跳到首尾。
- [用量概览](../screenshots/overview.png) 将总量、分项、两个工具的占比和核对情况放进同一组，只有总量带走势线。每日用量图在每条线的最高日标出数字，两个最高日挨得太近时只标较大的一个。窄窗口下，模型分布移到每日用量下方。另见[深色模式](../screenshots/dark.png)、[事件明细](events.png)、[灵动岛](island.png)和[设置](../screenshots/settings-light.png)。

## 配色对照

采用 Apple-frontend-design 的专业工具方向。左右两列分别记录浅色与深色的原值和新值。主窗口在 `src/style.css` 中引用 `src/fd/tokens.css` 的基础色，灵动岛在 `src/island.css` 中使用深色。图表中橙色标识 Claude，蓝色标识 Codex。

| 角色 | 浅色，原值 → 新值 | 深色，原值 → 新值 |
| --- | --- | --- |
| 画布 | #F4F5F8 → #F2F2F7 | #101114 → #000000 |
| 分组表面 | #FFFFFF → #FFFFFF | #1D1F24 → #1C1C1E |
| 正文 | #191B22 → #1D1D1F | #F5F6FA → #F5F5F7 |
| 说明 | #606675 → #6E6E73 | #ADB2C0 → #98989F |
| 分隔线基色 | #E6E8EE → #D1D1D6 | #34363F → #3A3A3C |
| 灰底 | #ECEEF3 → #E5E5EA | #30333C → #3A3A3C |
| 选中行 | #E7F1FF → #E9F1FE | #173052 → #213142 |
| 链接 | #005FCF → #1063E8 | #78BAFF → #3C9EFF |
| 主按钮 | #0067DA → #1E6EF4 | #0067DA → #1E6EF4 |
| 开关开启 | #005FCF → #2E9E4F | #0A84FF → #30D158 |
| 警告文字 | #935000 → #B54B00 | #FFD186 → #FF9230 |
| 失败文字 | #BF3037 → #D40325 | #FF9399 → #FF6B65 |
| Claude 主系列 | #D97757 → #FF8D28 | #D97757 → #FF9230 |
| Codex 主系列 | #0879F7 → #0088FF | #4097F2 → #0091FF |

v0.6.2 没有增加新的颜色，只调整了用在哪里：

| 位置 | 浅色，原值 → 新值 | 深色，原值 → 新值 |
| --- | --- | --- |
| 总用量的数字 | 链接 #1063E8 → 正文 #1D1D1F | 链接 #3C9EFF → 正文 #F5F5F7 |
| 正在调用、已纳入的标签底色 | #E6F3EB → 无 | #1F3927 → 无 |
| 已纳入的文字 | #007D2D → #6E6E73 | #30D158 → #98989F |
| 上下文占用条，不到 80% | #0088FF → #6E6E73 | #0091FF → #98989F |
| 上下文占用条，80% 起 | #0088FF → #B54B00 | #0091FF → #FF9230 |
| 当前步骤，等用户处理时 | #0088FF → #FF8D28 | #0091FF → #FF9230 |
| 当前步骤，失败时 | #0088FF → #E9152D | #0091FF → #E9152D |
| 当前步骤，已经停下时 | #0088FF → #6E6E73 | #0091FF → #98989F |
| 卡片里的搜索框和次要按钮 | #F2F2F7 → rgb(118 118 128 / 12%) | #000000 → rgb(118 118 128 / 24%) |
| 搜索框里的提示文字 | #6E6E73 → #636366 | #98989F → #AEAEB2 |
| 文件和「更早的会话」的图标 | 蓝色 → #6E6E73 | 蓝色 → #98989F |
| 每日用量图的数字 | 色底白字 → 该工具的文字色 | 色底深字 → 该工具的文字色 |

## 图标文件

内置 image_gen 模型生成两张透明 PNG 母图。橙色耳机机器人代表监测助手，额头的脉冲对应实时监测。四个导航图标分别代表监测、统计、事件和本地目录。[双气泡草案](dialogue.png)仅作设计记录。

| 用途 | 文件 | 尺寸（像素） |
| --- | --- | --- |
| 机器人母图 | [assistant-master.png](assistant-master.png) | 1254 × 1254 |
| 导航母图 | [navigation-master.png](navigation-master.png) | 1254 × 1254 |
| Windows 主程序与安装程序 | [icon.ico](../../src-tauri/icons/icon.ico) | 16、20、24、32、40、48、64、96、128、256 |
| 系统托盘 | [tray-*.png](../../src-tauri/icons/) | 16、20、24、32 |
| 主窗口、空状态、灵动岛和通知 | [agentdesk.png](../../public/agentdesk.png) | 256 |
| 侧栏导航 | [live、overview、events、files](../../public/icons/) | 各 96 |

## 验证记录

在 Windows WebView2 中使用合成日志检查实时、概览、事件和数据源。分别以 770 和 1280 像素宽度检查浅色和深色，滚动条占 10 像素时实际布局宽度为 760 和 1270。插件的 visual-audit.js 对这 16 个视图均未报告色板外颜色、低对比文字或页面横向溢出。玻璃层、图片和画布另用截图检查。

v0.6.2 用模拟数据按同样的 16 个视图重查，仍然没有色板外颜色、低对比文字或页面横向溢出。留下三条提示：770 像素宽的实时和概览有五档字号，因为最大的数字随列宽缩小。1280 像素宽的实时页有四种颜色的文字，等你处理是橙色、失败是红色、正在调用是绿色，选中项是蓝色。分钟图的单列点击区比建议的窄。

桌面分段按钮和图表保留紧凑尺寸。最窄窗口内，分钟图单列约 19 像素，支持悬停和键盘查看。数据字号随列宽变化，避免长数值截断。运行、等待、失败各保留独立状态色和文字，交互使用蓝色。系统减少动效或透明度时，主界面会跟随设置。

## 图像生成提示词

### 助手机器人

```text
Use case: logo-brand
Asset type: ONE original character mascot desktop app icon on true transparent background, 1:1 square canvas. AgentDesk is a live local monitor helping two AI coding assistants work together. Its little virtual operator is always listening.
Primary request: Create a charming, unmistakably original, collectible tiny 3D designer-toy robot head wearing vivid tangerine-orange chunky headphones. Head ONLY as a free-standing die-cut silhouette with transparency around it, NO background tile. A very rounded nearly square white porcelain helmet, slightly wider than tall. Most of the front is one huge glossy dark midnight-navy face screen with TWO friendly bright cyan expressive vertical oval eyes and a tiny cyan happy curved smile. On the center of the white forehead is a single saturated blue chunky zigzag heartbeat pulse symbol for live monitoring. A short stubby antenna with a spherical orange tip comes out from the top right, very close to the shell. Glowing saturated sky blue under-chin accent. Plump orange headphone ear cups frame the head on both sides. The character has personality and intelligent curiosity, sweet and reassuring. Lovingly crafted clean icon, smooth tactile vinyl with soft reflections, subtle sculpted depth like a premium contemporary macOS app icon. Thick, simple, bold, glossy, crisp, vibrant, cute but professional. Visually legible at 24 px.
Composition: Direct FRONT VIEW, balanced centered compact square silhouette, the face looking directly at us. Icon fills 94 percent of the canvas width and about 90 percent of height. All edges intact with a small transparent margin all around. Softbox key light from top left, crisp occlusion between pieces. No human body, hands, desk, scenery, floating decorations, labels, text, letters, pedestal, badges, background plates, cast shadow on ground, or watermark. Just the robot head isolated on actual alpha transparency.
```

### 四枚导航图标

```text
Use case: logo-brand
Asset type: A transparent PNG sprite sheet of FOUR premium small navigation icons for AgentDesk, a live desktop usage monitor. Square canvas split into exactly 2 columns x 2 rows of equal square cells. Background transparent. No lines, seams, grid, labels or text. Center an identically sized upright square tile inside each cell, occupying 78% of that cell, leaving wide transparent gutters for slicing automatically. All four icons are matching super-rounded squircle tiles made of vibrant richly colored enamel with delicate luminous top edge, slight vertical shading, soft beveled rim, and ONE oversized thick porcelain white inset glyph per tile with very subtle depth. Straight-on orthographic, no perspective, no rotations, no shadows outside the colored tiles. Polished native desktop icon set. Very bold, minimal, optically balanced, legible at 22 pixels.
TOP LEFT: bright azure blue tile with a wide single white activity pulse waveform (one peak and one trough) for live status.
TOP RIGHT: vivid spring green tile with three fat rounded white vertical bars increasing in height from left to right for usage analytics, no axes.
BOTTOM LEFT: saturated tangerine orange tile with three thick white horizontal list lines, each with a white circular bullet to the left for event history.
BOTTOM RIGHT: rich iris violet tile with a simple chunky white folder silhouette with raised tab on the left for local data sources.
Exactly these four tiles. All glyphs white. No extra detail, small marks, badges, lettering, decorative dots or reflections on the background.
```
