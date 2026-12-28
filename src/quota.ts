import type { LiveView, Quota, QuotaWindow, Tool } from './model';

/** From good to bad. */
export const levels = ['ok', 'low', 'out'] as const;
/** Yellow from a fifth, red from a twentieth, going by the number on the screen. */
export const level = (left: number) => levels[Math.floor(left) <= 5 ? 2 : Math.floor(left) <= 20 ? 1 : 0];

export function windowName(minutes: number) {
  if (minutes % 1440 === 0) return minutes / 1440 + ' 天';
  if (minutes % 60 === 0) return minutes / 60 + ' 小时';
  return minutes + ' 分钟';
}

export const percentLeft = (left: number) => Math.floor(left) + '%';

/** The clock time, with the date when it is not today. In `brief` the weekday does if it is only days away. */
export function moment(time: string, now: string, brief = false) {
  const t = new Date(time);
  const clock = t.toTimeString().slice(0, 5);
  if (t.toDateString() === new Date(now).toDateString()) return clock;
  const near = Math.abs(t.getTime() - Date.parse(now)) < 7 * 86400000;
  const day = brief && near ? '周' + '日一二三四五六'[t.getDay()] : `${t.getMonth() + 1} 月 ${t.getDate()} 日`;
  return day + ' ' + clock;
}

/** The day of a time, the way people speak of it. */
export function dayOf(time: string, now: string) {
  const [day, today] = [time, now].map((t) => new Date(t).setHours(0, 0, 0, 0));
  // Some days have 23 or 25 hours.
  const past = Math.round((today - day) / 86400000);
  const d = new Date(time);
  return ['今天', '昨天'][past] ?? `${d.getMonth() + 1} 月 ${d.getDate()} 日 周${'日一二三四五六'[d.getDay()]}`;
}

/** When a window starts over. A time that was worked out says so. */
export const resetAt = ({ resets, estimated }: QuotaWindow, now: string, brief = false) =>
  resets && (estimated ? '约 ' : '') + moment(resets, now, brief);

/** Where each quota is written down, what brings it up to date, and why there may be none. */
export const origins: Record<Tool, { name: string; update: string; refresh?: string; missing: string }> = {
  claude: {
    name: 'Claude 桌面版',
    // Its usage page does not do it. The app looks by itself for a day after a right click on its icon.
    update: 'Claude 桌面版启动时更新，右键点它在任务栏右下角的图标（可能收在「^」里）也会更新，之后 24 小时内自动更新',
    /** What the user can do about a quota that is behind. */
    refresh: '右键点 Claude 托盘图标刷新',
    missing: '没有读到 Claude 桌面版的额度记录。打开 Claude 桌面版，右键点一次它在任务栏右下角的图标（可能收在「^」里），几秒后再看。',
  },
  codex: {
    name: 'Codex 日志',
    update: '用订阅调用后更新',
    missing: '没有在 Codex 日志里读到额度记录。用订阅调用一次后再看。',
  },
};
/** What is known of the subscription of a tool. */
export const quotaOf = ({ quotas }: LiveView, tool: Tool) =>
  quotas.find((q) => q.tool === tool && q.windows.length > 0);

// A reset card can change Claude's balance even when no calls were logged.
export const historical = (quota: Quota) => quota.tool === 'claude' && quota.age !== 'fresh';

/**
 * When it was read, once that is worth a word. The app of Claude writes every 5 to 15 minutes at best,
 * so a reading that is not older than that is as good as it gets.
 */
export const asOf = (quota: Quota, now: string) =>
  (historical(quota) || quota.age === 'behind') && Date.parse(now) - Date.parse(quota.seen) > 20 * 60000
    && moment(quota.seen, now, true);

/** When a window starts over or did so, and then what it waits for. */
function outlook(w: QuotaWindow, tool: Tool, now: string) {
  const at = resetAt(w, now);
  if (tool === 'claude' && w.minutes === 300 && w.left === 100 && !at) {
    return ['首次发送消息后开始计时'];
  }
  if (w.left != null) return [at ? at + ' 重置' : w.left < 100 ? '重置时间未知' : ''];
  const past = !!w.resets && Date.parse(w.resets) <= Date.parse(now);
  return [
    !at ? '已重置' : `${!past ? '' : w.estimated ? '已于' : '已于 '}${at} 重置`,
    tool === 'claude' ? '等 Claude 更新' : '下次调用后更新',
  ];
}

function until(time: string, now: string) {
  const minutes = Math.max(1, Math.round((Date.parse(time) - Date.parse(now)) / 60000));
  if (minutes < 60) return minutes + ' 分钟';
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时 ${minutes % 60} 分`;
  return Math.floor(hours / 24) + ' 天' + (hours % 24 ? ` ${hours % 24} 小时` : '');
}

/** All that is known about a quota, line by line, for whoever wants more than the percentages. */
export function details(quota: Quota, now: string) {
  const { tool, age, seen, windows } = quota;
  const { name, refresh } = origins[tool];
  const previous = historical(quota);
  return [
    ...windows.map((w) => {
      const [reset, next] = outlook(w, tool, now);
      const title = windowName(w.minutes) + ' ';
      if (w.left == null) return title + reset + '，' + next;
      // Claude itself only names what is used.
      const left = percentLeft(w.left) + (tool === 'claude' ? `（已用 ${100 - Math.floor(w.left)}%）` : '');
      if (previous) return title + '上次剩余 ' + left;
      return [title + '剩余 ' + left, reset, w.resets && '还有 ' + until(w.resets, now)].filter(Boolean).join('，');
    }),
    `更新于 ${moment(seen, now)}，` + { fresh: '来自 ' + name, unused: '之后本机没有新的调用', behind: '之后又用过' }[age],
    refresh && (previous ? '' : '使用重置卡后，') + refresh,
  ].filter((line) => line != null);
}
