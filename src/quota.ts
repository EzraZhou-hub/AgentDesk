import type { QuotaWindow } from './model';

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

/** The clock time, with the date when it is not today. */
export function moment(time: string, now: string) {
  const t = new Date(time);
  const clock = t.toTimeString().slice(0, 5);
  return t.toDateString() === new Date(now).toDateString() ? clock : `${t.getMonth() + 1} 月 ${t.getDate()} 日 ${clock}`;
}

export function until(time: string, now: string) {
  const minutes = Math.max(1, Math.round((Date.parse(time) - Date.parse(now)) / 60000));
  if (minutes < 60) return minutes + ' 分钟';
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时 ${minutes % 60} 分`;
  return Math.floor(hours / 24) + ' 天' + (hours % 24 ? ` ${hours % 24} 小时` : '');
}

/** The window that runs out first, among those whose value is still known. */
export function tightest(windows: QuotaWindow[]) {
  return windows
    .filter((w): w is QuotaWindow & { left: number } => w.left != null)
    .sort((a, b) => a.left - b.left)[0];
}
