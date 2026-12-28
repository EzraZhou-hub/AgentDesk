import { type Action, type Away, type State, type Task, toolNames } from './model';
import { moment } from './quota';

/** The same words as in notify.rs. */
const reasons = {
  quota: '额度已用完',
  context: '上下文已满',
  network: '连接失败',
  login: '需要重新登录',
  busy: '服务繁忙',
  other: '',
};
const actions: Record<Action, string> = {
  command: '执行命令',
  edit: '改文件',
  read: '读文件',
  web: '查网页',
  browser: '操作浏览器',
  agent: '等子任务',
  other: '使用工具',
};

export function clientName({ tool, client }: Task) {
  switch (client) {
    case 'desktop': return tool === 'claude' ? 'Claude 桌面版' : 'Codex 桌面版';
    case 'cli': return toolNames[tool] + ' 命令行';
    case 'editor': return toolNames[tool] + ' 编辑器扩展';
    case 'unknown': return '未知';
  }
}
/** A helper whose session is not listed has no id to go by. */
export const keyOf = (task: Task) => task.id ?? task.log ?? '';
/** Its window may be found. Editors offer no way to a single session. */
export const reachable = ({ id, client }: Task) => !!id && (client === 'desktop' || client === 'cli');
/** Only Codex shows the session itself. */
export const wayBack = ({ tool, client }: Task) =>
  tool === 'claude' && client === 'desktop' ? '切换到 Claude' : '回到会话';
/** These do not go on without the user. */
export const waits = ({ state }: { state: State }) => ['approval', 'asking', 'failed'].includes(state);
/** What goes on in some sessions, in a few words. */
export function doing(tasks: Task[]) {
  const waiting = tasks.filter(waits).length;
  const running = tasks.filter((t) => t.state === 'running').length;
  return [waiting && waiting + ' 个等你处理', running && running + ' 个正在调用'].filter(Boolean).join(' · ')
    || (tasks.length ? '没有进行中的调用' : '近 30 分钟没有调用');
}
/** Tells the sessions of one project apart. */
export const label = (task: Task, now: string) =>
  task.name ?? (task.opened ? moment(task.opened, now) + ' 开始' : '');

export function elapsed(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const two = (n: number) => String(n).padStart(2, '0');
  const tail = two(Math.floor(s / 60) % 60) + ':' + two(s % 60);
  return s < 3600 ? tail : Math.floor(s / 3600) + ':' + tail;
}

/** A stretch of time in words. */
export function span(ms: number) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return s + ' 秒';
  const [minutes, hours, days] = [Math.floor(s / 60), Math.floor(s / 3600), Math.floor(s / 86400)];
  if (!hours) return minutes + ' 分钟';
  const [whole, rest] = days ? [days + ' 天', hours % 24 && hours % 24 + ' 小时']
    : [hours + ' 小时', minutes % 60 && minutes % 60 + ' 分钟'];
  return rest ? whole + ' ' + rest : whole;
}

/** A call that takes its time. Shorter ones would only flicker. */
function busyWith({ act }: Partial<Pick<Task, 'act'>>, now: string) {
  const ms = act ? Date.parse(now) - Date.parse(act.since) : 0;
  return act && ms >= 5000 ? `正在${actions[act.action]}，已 ${span(ms)}` : '';
}

/** How far a session is in its own list. */
export function progress({ steps, state }: Task) {
  if (!steps.length) return;
  const stages = steps.map((step) => step.stage);
  const done = stages.filter((stage) => stage === 'done').length;
  // Several can be in progress at once. The last one of them is the latest.
  const at = stages.lastIndexOf('doing') + 1;
  const count = `${at || done}/${steps.length}`;
  const going = state === 'running' || state === 'approval' || state === 'asking';
  return {
    count,
    words: at ? `${going ? '' : '停在'}第 ${count} 步` : '已完成 ' + count,
    text: steps[at - 1]?.text,
    share: (done + (at ? .5 : 0)) / steps.length,
    /** There is nothing more to say about it. */
    over: state === 'finished' && done === steps.length,
  };
}

function why({ failure, resets }: Partial<Pick<Task, 'failure' | 'resets'>>, now: string) {
  const reason = failure && reasons[failure];
  return reason && resets ? `${reason}，${moment(resets, now)} 重置` : reason;
}

export function status(
  task: Pick<Task, 'tool' | 'state' | 'since'> & Partial<Pick<Task, 'failure' | 'resets' | 'act'>>, now: string,
) {
  const ms = Date.parse(now) - Date.parse(task.since);
  const minutes = Math.floor(ms / 60000);
  const ago = minutes < 1 ? '刚刚' : minutes < 60 ? minutes + ' 分钟前' : moment(task.since, now) + ' ';
  const reason = why(task, now);
  const call = busyWith(task, now);
  switch (task.state) {
    // Claude Code says so itself. For Codex it is a guess.
    case 'approval': return (task.tool === 'claude' ? '等你批准 ' : '可能在等你批准 ') + elapsed(ms);
    case 'asking': return '等你回答 ' + elapsed(ms);
    case 'failed': return ago + '失败' + (reason ? ' · ' + reason : '');
    case 'running': return (call ? call + ' · 本轮 ' : '正在调用 ') + elapsed(ms);
    case 'stalled': return `可能已中断 · ${span(ms)}没有新记录`;
    case 'interrupted': return ago + '中断';
    case 'finished': return ago + '结束';
    case 'idle': return ago + '有调用';
  }
}

/** In as few words as the island has room for. */
export function brief(task: Task, now: string) {
  const reason = task.failure && reasons[task.failure];
  if (task.state === 'failed' && reason) return '失败 · ' + reason;
  if (task.state === 'stalled') return '可能已中断';
  return (task.state === 'running' && busyWith(task, now)) || status(task, now);
}

/** What else there is to say about one that stopped by itself. */
export function halt({ state, since, resets }: Task, now: string) {
  if (state === 'stalled') return span(Date.parse(now) - Date.parse(since)) + '没有新记录';
  return state === 'failed' && resets ? moment(resets, now) + ' 重置' : '';
}

/** How a session was left. A list that is in order of time has that in a place of its own. */
export function ending(task: Task) {
  const at = progress(task);
  switch (task.state) {
    case 'approval': return task.tool === 'claude' ? '等你批准' : '可能在等你批准';
    case 'asking': return '等你回答';
    case 'failed': return task.failure && reasons[task.failure] || '失败';
    case 'stalled': return '可能已中断';
    case 'interrupted': return '已中断';
    case 'running': return '正在调用';
    case 'idle': return '只有调用记录';
    // Only its own list can say that it is done. The end of a turn does not mean that much.
    case 'finished': return !at ? '本轮结束' : at.over ? '做完了' : at.words;
  }
}

/** How a session came out, for someone who was not there. */
export function outcome(task: Task, now: string) {
  const at = progress(task);
  const files = task.changed > 0 && `改了 ${task.changed} 个文件`;
  const join = (...parts: (string | false | undefined)[]) => parts.filter(Boolean).join('，');
  if (task.state !== 'finished') return { done: false, words: brief(task, now), more: join(at?.words, files) };
  const took = task.started && elapsed(Date.parse(task.since) - Date.parse(task.started));
  return { done: !!at?.over, words: ending(task), more: join(files, took ? '用时 ' + took : undefined) };
}
export const gone = ({ from, to }: Away) => '你离开了 ' + span(Date.parse(to) - Date.parse(from));

/** What the logs say, and what is only a guess. */
export function evidence(task: Task, now: string) {
  const reason = why(task, now);
  const claude = task.tool === 'claude';
  switch (task.state) {
    case 'approval':
      return claude ? `Claude Code 写明它从 ${moment(task.since, now)} 起在等你批准。`
        : '有一步可能需要你批准的操作迟迟没有结果。Codex 不记录批准请求，所以这是推测：'
          + '已经批准、只是运行较久的命令也会这样显示。';
    case 'asking':
      return claude ? `Claude Code 写明它从 ${moment(task.since, now)} 起在等你回答。`
        : `Codex 在 ${moment(task.since, now)} 提了问题，日志里还没有你的回答。`;
    case 'failed': return reason ? `日志记录了本轮出错：${reason}。` : '日志记录了本轮出错，没有写明可以识别的原因。';
    case 'running': return '日志有本轮的开始记录，还没有结束记录。';
    case 'stalled': return '本轮没有结束记录，也很久没有新记录。可能已经中断，也可能有一步运行得很久。';
    case 'interrupted':
      return claude ? '本轮被中断，或者没有做完程序就退出了。' : '日志记录了本轮被中断。';
    case 'finished': return '日志记录了本轮结束。一轮结束不代表整个任务完成。';
    case 'idle': return '这份日志没有轮次记录，只能看到最近一次调用。';
  }
}
