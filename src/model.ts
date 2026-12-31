export type Tool = 'codex' | 'claude';
/** In the order that they have everywhere. */
export const tools: Tool[] = ['claude', 'codex'];
export const inOrder = <T extends { tool: Tool }>(items: T[]) =>
  tools.flatMap((tool) => items.filter((item) => item.tool === tool));
/** As their makers write them. */
export const toolNames: Record<Tool, string> = { codex: 'Codex', claude: 'Claude Code' };
/** What the subscription is called. It also does where there is little room. */
export const shortNames: Record<Tool, string> = { codex: 'Codex', claude: 'Claude' };

export type Totals = {
  total: number;
  input: number;
  output: number;
  cached_input: number | null;
  reasoning_output: number | null;
};
export type Day = {
  day: string;
  usage: Totals;
  /** What each tool has of it. */
  split: Partial<Record<Tool, Totals>>;
  included: number;
  review: number;
};
/** Models also know what used them. */
export type Group = { name: string | null; usage: Totals; reasoning_efforts?: (string | null)[]; tools?: Tool[] };

const efforts = new Map([
  ['none', '关闭'], ['minimal', '最低'], ['low', '低'],
  ['medium', '中'], ['high', '高'], ['xhigh', '超高'], ['max', '最高'],
]);
const effortOrder = [...efforts.keys()];

function effortRank(value: string | null) {
  return value && efforts.has(value) ? effortOrder.indexOf(value) : effortOrder.length;
}

export function effortLabel(value: string | null, detailed = false) {
  if (!value) return '未知';
  const label = efforts.get(value);
  return label && detailed ? `${label}（${value}）` : label ?? value;
}

export function modelEfforts(group: Group) {
  const levels = [...(group.reasoning_efforts ?? [null])].sort((a, b) => effortRank(a) - effortRank(b));
  return '思考强度 ' + levels.map((v) => effortLabel(v)).join('、');
}

export type Counts = {
  input_tokens: number;
  output_tokens: number;
  cached_input_tokens: number | null;
  reasoning_output_tokens: number | null;
  total_tokens: number | null;
};
export type Row = {
  tool: Tool;
  file: string;
  line: number;
  timestamp: string | null;
  session: string | null;
  model: string | null;
  reasoning_effort: string | null;
  project: string | null;
  status: 'included' | 'excluded' | 'review';
  rule: string;
  counted_total: number | null;
  baseline_line: number | null;
  baseline_file: string | null;
  cumulative: Counts | null;
  baseline: Counts | null;
  last: Counts | null;
  /** The part of the input that went to the cache, if the log says so. */
  written: number | null;
  delta: Counts | null;
  derived_total: number | null;
};
export type Source = {
  file: string;
  bytes: number;
  duplicate_of: string | null;
  shared_with: string | null;
  shared_through_line: number | null;
};
export type Report = {
  confirmed: Totals;
  daily: Day[];
  projects: Group[];
  models: Group[];
  sessions: Group[];
  tools: Group[];
  scanned_at: string;
  synthetic: boolean;
  included: number;
  review: number;
  undated: number;
  excluded: number;
  events: Row[];
  sources: Source[];
  duplicates: number;
  damaged: number;
  roots: string[];
};
/** The logs of one tool, as of the last scan. */
export type Connection = {
  tool: Tool;
  files: number;
  scanned_at: string;
  cache: {
    /** Just scanned, or the result of an earlier scan. */
    status: 'fresh' | 'cached' | 'stale';
    bindings: { selected: string; resolved: string }[];
    warning: string | null;
    counts: { full: number; appended: number; unchanged: number; removed: number };
  };
};
export type Result = {
  report: Report;
  connected: Connection[];
  files: number;
  count: number;
  trend: Day[];
  today: string;
  zone: string;
  data: string;
};
/** What a session is doing, from what needs the user most to what is over. */
export type State = 'approval' | 'asking' | 'failed' | 'running' | 'stalled' | 'interrupted' | 'finished' | 'idle';
export type LiveModel = {
  model: string | null;
  reasoning_effort: string | null;
  state: State;
  since: string;
  sessions: number;
  turn: Totals | null;
  last: Counts | null;
  context: number | null;
};
/** One of the steps that a session lists itself. What it says is only there if the user wants to see it. */
export type Step = { stage: 'pending' | 'doing' | 'done'; text: string | null };
export type Action = 'command' | 'edit' | 'read' | 'web' | 'browser' | 'agent' | 'other';
/** One session. The first model is its own, the others are those of its helpers. */
export type Task = {
  tool: Tool;
  id: string | null;
  client: 'desktop' | 'cli' | 'editor' | 'unknown';
  project: string | null;
  opened: string | null;
  /** Only there if the user wants to see it. */
  name: string | null;
  log: string | null;
  state: State;
  since: string;
  started: string | null;
  seen: string;
  failure: 'quota' | 'context' | 'network' | 'login' | 'busy' | 'other' | null;
  /** When the limit is lifted that it failed for. */
  resets: string | null;
  /** Its list, if it kept one in this turn. */
  steps: Step[];
  /** The call that it waits for. */
  act: { action: Action; since: string } | null;
  /** Files of the project that were changed in this turn, as far as the log says. */
  changed: number;
  models: LiveModel[];
};
/** One subscription window. `left` is unknown once it has reset. Claude's reset times are worked out. */
export type QuotaWindow = { minutes: number; left: number | null; resets: string | null; estimated: boolean };
export type Quota = {
  tool: Tool;
  seen: string;
    /** Claude falls behind as soon as a newer answer arrives. Codex allows for delayed readings. */
  age: 'fresh' | 'unused' | 'behind';
  /** Where it was read, if that is not the logs. */
  file: string | null;
  windows: QuotaWindow[];
};
/** Something worth a word, about a session or about a subscription window. */
export type Alert = { at: string; task?: Task; quota?: QuotaWindow & { tool: Tool } };
/** What happened between the last input before an absence and the first one after it. */
export type Away = { from: string; to: string; used: Totals; tasks: (Task & { used: Totals })[] };
export type LiveView = {
  now: string;
  /** Those that are followed, and those of them whose logs cannot be read right now. */
  tools: Tool[];
  offline: Tool[];
  /** Those whose app is on this computer, but not open. */
  closed: Tool[];
  finished: number;
  unreadable: number;
  /** Only those that are known. */
  quotas: Quota[];
  today: Totals;
  recent: Totals;
  split: { tool: Tool; today: Totals; recent: Totals }[];
  tasks: Task[];
  /** Those of the last moments. */
  alerts: Alert[];
  /** Only there if the user has come back not long ago. */
  away: Away | null;
  chart: { tool: Tool; model: string | null; minutes: number[] }[];
  calls: { tool: Tool; time: string; project: string | null; model: string | null; usage: Counts }[];
};
/** Every session of the last seven days, the latest first. */
export type Week = {
  /** Whether the user wants to see what they are called. */
  names: boolean;
  tasks: Task[];
};
export type Section = 'live' | 'overview' | 'events' | 'files';
export type Dimension = 'project' | 'model' | 'session';
export type Filters = Partial<Record<Dimension, string | null> & { day: string }>;
export const labels = { project: '项目', model: '模型', session: '会话', day: '日期', tool: '工具' };
export const statuses = {
  all: '全部',
  included: '已纳入',
  review: '待核对',
  excluded: '已排除',
  undated: '无日期',
};
export const rules: Record<string, string> = {
  cumulative_delta: '相邻累计值之差',
  answer_usage: '每次回答的用量',
  partial_answer: '回答没有写完，输出只记到开头',
  copied_history: '另一份日志已计入',
  missing_baseline: '缺少初始基线',
  unknown_inheritance: '继承量未知',
  overlapping_session: '同一会话记录分歧',
  unchanged: '累计值未变',
  last_conflict: '单次值与差值冲突',
  total_mismatch: '分项与总量不符',
  missing_time: '缺少有效时间',
  ambiguous_interval: '时间或模型归属不明',
  invalid_json: '损坏行',
  unfinished_line: '末行未写完',
  missing_info: '缺少用量信息',
  unknown_format: '未知格式',
  invalid_counts: '计数无效',
  invalid_subset: '子项超过总项',
  overflow: '计数溢出',
  rollback: '累计回退',
  untrusted_sequence: '累计序列已中断',
  invalid_session: '会话标识无效',
  invalid_baseline: '基线无效',
  unverified_usage_record: '独立用量记录尚未验证',
  damaged_archive: '压缩包损坏或不完整',
};
export const num = (n?: number | null) => (n == null ? '—' : n.toLocaleString('en-US'));
/** The size of a file, the way Windows counts it. */
export function size(bytes: number) {
  const units = ['B', 'KB', 'MB', 'GB'];
  const step = Math.min(units.length - 1, Math.max(0, Math.floor(Math.log2(bytes || 1) / 10)));
  const value = bytes / 1024 ** step;
  return `${step && value < 10 ? value.toFixed(1) : Math.round(value)} ${units[step]}`;
}
export const leaf = (s: string | null) => s?.split(/[\\/]/).filter(Boolean).pop() || s || '未知';
export const path = (s: string) => s.replace(/^\\\\\?\\/, '');
/** The folder that something is in. */
export const parent = (s: string) => path(s).replace(/[\\/]+[^\\/]*[\\/]*$/, '');
/** A day in words. The year only matters if it is another one. */
export function dayName(day: string, today: string) {
  const [year, month, d] = day.split('-').map(Number);
  return `${day.slice(0, 4) === today.slice(0, 4) ? '' : year + ' 年 '}${month} 月 ${d} 日`;
}
export const date = (d: Date) =>
  [
    d.getFullYear(),
    String(d.getMonth() + 1).padStart(2, '0'),
    String(d.getDate()).padStart(2, '0'),
  ].join('-');
export function dates(end: string, length: number) {
  const d = new Date(end + 'T12:00:00');
  d.setDate(d.getDate() - length + 1);
  return Array.from({ length }, () => {
    const day = date(d);
    d.setDate(d.getDate() + 1);
    return day;
  });
}
export const selector = (s: string | null | undefined) =>
  s === undefined ? 'any' : s === null ? 'unknown' : { exact: s };
