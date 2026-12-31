import { type KeyboardEvent, useEffect, useReducer, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Icon, Mark, Spark, scaleLabel } from './Charts';
import { pass } from './handover';
import {
  type Counts, type LiveView, type Quota, type Step, type Task, type Tool, type Totals, type Week,
  effortLabel, leaf, num, parent, path, shortNames, toolNames, tools,
} from './model';
import { asOf, dayOf, details, historical, level, moment, origins, percentLeft, quotaOf, windowName } from './quota';
import { doing, ending, gone, keyOf, label, outcome, progress, status, waits } from './sessions';

type Model = { tool: Tool; model: string | null };
/** Which models hold the two colors of each tool. Free places are undefined. */
type Colors = Record<Tool, (string | null | undefined)[]>;
type Live = { view?: LiveView | null; colors: Colors; error: string };
type Paint = (of: Model) => string;
/** Show what is known of a session, or at once what goes over to the other app. */
type Open = (task: Task, over?: boolean) => void;

/** A model keeps its color for as long as it is on the page. In the table it only gets one that is left over. */
function assign(colors: Colors, view: LiveView | null): Colors {
  function places(tool: Tool) {
    const tasks = view?.tasks.flatMap((t) => t.models.map(({ model }) => ({ tool: t.tool, model }))) ?? [];
    const [busy, past] = [[...view?.chart ?? [], ...tasks], view?.calls ?? []].map((all: Model[]) =>
      new Set(all.filter((m) => m.tool === tool).map((m) => m.model)));
    const next = colors[tool].map((m) => (m !== undefined && (busy.has(m) || past.has(m)) ? m : undefined));
    for (const model of [...busy, ...past]) {
      if (next.includes(model)) continue;
      const free = next.indexOf(undefined);
      const place = free < 0 && busy.has(model) ? next.findIndex((m) => !busy.has(m!)) : free;
      if (place >= 0) next[place] = model;
    }
    return next;
  }
  return { claude: places('claude'), codex: places('codex') };
}
/** Its color among the three of its tool. The last one is for all models without a place. */
const place = (colors: Colors, { tool, model }: Model) => (colors[tool].indexOf(model) + 3) % 3;

/** Ask once a second, and only after the previous answer. The last view stays up while reading fails. */
export function useLive() {
  const [live, setLive] = useState<Live>(() => {
    const free = [undefined, undefined];
    return { colors: { claude: free, codex: free }, error: '' };
  });
  useEffect(() => {
    let active = true;
    let timer = 0;
    async function look() {
      let next = 1000;
      try {
        const view = await invoke<LiveView | null>('live');
        // Logs that were just connected should not have to wait for the next second.
        if (!view) next = 200;
        if (active) setLive((old) => !view && old.view === null && !old.error ? old
          : { view, colors: assign(old.colors, view), error: '' });
      } catch (e) {
        if (active) setLive((old) => ({ ...old, error: String(e) }));
      }
      // On the second, so that a running clock never skips one.
      if (active) timer = window.setTimeout(look, next - (Date.now() % next));
    }
    void look();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, []);
  return live;
}

const split = (t: Totals) => `输入 ${num(t.input)} · 输出 ${num(t.output)}`;
export const followed = (view: LiveView) => tools.filter((tool) => view.tools.includes(tool));
/** Nothing has to be told apart while there is only one. */
export const several = (view: LiveView) => view.tools.length > 1;
const tokens = (c: Counts) => c.input_tokens + c.output_tokens;

/** What is left of a subscription in as few words as possible. Only what runs low has a color. */
export function Remains({ quota, now, rings }: { quota: Quota; now: string; rings?: boolean }) {
  const since = asOf(quota, now);
  return (
    <>
      {quota.windows.map((w) => (
        <span key={w.minutes} data-level={w.left == null || historical(quota) ? undefined : level(w.left)}>
          {rings && w.left != null && !historical(quota) && (
            <svg className="balance" viewBox="0 0 16 16" aria-hidden="true">
              <circle cx="8" cy="8" r="6" />
              <circle cx="8" cy="8" r="6" pathLength="100" strokeDasharray={w.left + ' 100'} />
            </svg>
          )}
          {windowName(w.minutes)} {w.left == null ? '已重置' : percentLeft(w.left)}
        </span>
      ))}
      {since && <span className="since">截至 {since}</span>}
    </>
  );
}

/** One part for each step of a list. */
export function Bar({ steps }: { steps: Step[] }) {
  return <span className="steps" aria-hidden="true">{steps.map(({ stage }, i) => <i key={i} data-stage={stage} />)}</span>;
}

/** What one tool is doing and what it used. What it has left is a footnote that tells more when pointed at. */
function AppCard({ view, tool, minutes, peak }: {
  view: LiveView; tool: Tool; minutes: number[]; peak: number;
}) {
  const offline = view.offline.includes(tool);
  const tasks = view.tasks.filter((t) => t.tool === tool);
  // The first one is the most urgent.
  const busy = !offline && tasks.find((t) => waits(t) || t.state === 'running');
  const quota = quotaOf(view, tool);
  const { today, recent } = view.split.find((part) => part.tool === tool)!;
  return (
    <section className="card app" data-tool={tool}>
      <div className="who" data-state={busy ? busy.state : undefined}>
        <Mark tool={tool} />
        <h2>{toolNames[tool]}</h2>
        <span className="state">{offline ? '暂时读不到日志' : doing(tasks)}</span>
      </div>
      <div className="amounts">
        {([['今日', today], ['近 5 分钟', recent]] as const).map(([title, { total, input, output }]) => (
          <div key={title}>
            <span>{title}</span>
            <strong>{num(total)}</strong>
            <small><span>输入 {num(input)}</span> <span>输出 {num(output)}</span></small>
          </div>
        ))}
      </div>
      {peak > 0 && (
        <div className="activity" title={toolNames[tool] + ' · 近 30 分钟每分钟用量'}>
          <Spark points={minutes} peak={peak} />
        </div>
      )}
      <div className="quota" tabIndex={0}>
        {quota ? <><span>额度剩余</span><Remains quota={quota} now={view.now} rings /></> : '暂无额度数据'}
        <div className="tip">
          {(quota ? details(quota, view.now) : [origins[tool].missing]).map((line) => <div key={line}>{line}</div>)}
        </div>
      </div>
    </section>
  );
}

/** Both plots share a scale. Sum models within each minute before comparing tools. */
function UsageCards({ view }: { view: LiveView }) {
  const count = view.chart[0]?.minutes.length ?? 0;
  const series = followed(view).map((tool) => {
    const minutes = Array<number>(count).fill(0);
    for (const row of view.chart) {
      if (row.tool === tool) row.minutes.forEach((n, i) => { minutes[i] += n; });
    }
    return { tool, minutes };
  });
  const peak = Math.max(0, ...series.flatMap((row) => row.minutes));
  return (
    <div className="apps" data-both={several(view) || undefined}>
      {series.map(({ tool, minutes }) => (
        <AppCard key={tool} view={view} tool={tool} minutes={minutes} peak={peak} />
      ))}
    </div>
  );
}

/** What happened while nobody was there, until it is put away. */
function Summary({ view, open }: { view: LiveView; open: Open }) {
  const [closed, setClosed] = useState<string>(localStorage.awayClosed);
  const { away } = view;
  if (!away || away.to === closed) return null;
  return (
    <section className="card past">
      <div className="between">
        <h2>{gone(away)}</h2>
        <span>用了 <b>{num(away.used.total)}</b></span>
        <button className="icon" aria-label="收起摘要" onClick={() => setClosed(localStorage.awayClosed = away.to)}>
          <Icon id="xmark" />
        </button>
      </div>
      {away.tasks.map((task) => {
        const { done, words, more } = outcome(task, view.now);
        return (
          <button key={keyOf(task)} data-state={task.state} data-done={done || undefined}
            title={path(task.project ?? '未知') + ' · 查看会话详情'} onClick={() => open(task)}>
            {several(view) ? <Mark tool={task.tool} /> : <Icon id="folder-fill" />}
            <b>{leaf(task.project)}</b>
            <small>{[task.name, '用了 ' + num(task.used.total), more].filter(Boolean).join(' · ')}</small>
            <span className="state">{words}</span>
            <Icon id="chevron-right" />
          </button>
        );
      })}
    </section>
  );
}

/** How far it is in its own list, unless that is done. */
function Progress({ task }: { task: Task }) {
  const at = progress(task);
  return at && !at.over && (
    <tr>
      <td colSpan={4}>
        <div className="progress">
          <Bar steps={task.steps} />
          <span>{at.words}</span>
          {at.text && <span title={at.text}>{at.text}</span>}
        </div>
      </td>
    </tr>
  );
}

/** Days that are listed at first. Most who look for a session look for one of yesterday. */
const DAYS = 2;

/** The sessions of the last week that have left the list above. They are read when somebody asks for them. */
function Older({ view, open }: { view: LiveView; open: Open }) {
  // Until the app ends, also when the user looks at other pages.
  const [shown, setShown] = useState(sessionStorage.older === 'on');
  const [week, setWeek] = useState<Week>();
  const [error, setError] = useState('');
  const [all, setAll] = useState(false);
  const [asked, ask] = useReducer((n: number) => n + 1, 0);
  const above = view.tasks.map(keyOf);
  // Changes when a session leaves the list, and when somebody goes on with an old one.
  const known = [...view.tools, ...[...above].sort()].join('\n');
  useEffect(() => {
    // They may have got their names.
    window.addEventListener('notify-changed', ask);
    return () => window.removeEventListener('notify-changed', ask);
  }, []);
  useEffect(() => {
    if (!shown) return;
    let active = true;
    invoke<Week>('week')
      .then((week) => { if (active) { setWeek(week); setError(''); } })
      .catch((e) => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [shown, asked, known]);
  // One that has just ended can still be running in what was read before.
  const tasks = week?.tasks.filter((task) => task.state !== 'running' && !above.includes(keyOf(task))) ?? [];
  const days: [string, Task[]][] = [];
  for (const task of tasks) {
    const day = dayOf(task.since, view.now);
    if (days.at(-1)?.[0] !== day) days.push([day, []]);
    days.at(-1)![1].push(task);
  }
  const listed = all ? days : days.slice(0, DAYS);
  const rest = tasks.length - listed.reduce((n, [, of]) => n + of.length, 0);
  return (
    <>
      <button className="fold" aria-expanded={shown} onClick={() => {
        sessionStorage.older = shown ? 'off' : 'on';
        setShown(!shown);
        setAll(false);
      }}>
        <Icon id="clock" />
        <b>更早的会话</b>
        <small>近 7 天{several(view) && '，没做完的可以交给另一个应用'}</small>
        <Icon id={shown ? 'chevron-up' : 'chevron-down'} />
      </button>
      {shown && (
        <div className="older">
          {error && (
            <p role="alert">没能读取更早的会话。{error}<button className="link" onClick={ask}>重试</button></p>
          )}
          {!week && !error && <p className="noMatches" role="status">正在读取近 7 天的日志…</p>}
          {week && !tasks.length && <p className="noMatches">近 7 天没有别的会话</p>}
          {tasks.length > 0 && !week!.names && (
            <p>
              分不清是哪个会话时，可以打开「显示会话名称和步骤」。
              <button className="link" onClick={() => window.dispatchEvent(new Event('open-settings'))}>打开设置</button>
            </p>
          )}
          {listed.map(([day, tasks]) => (
            <section key={day}>
              <h3>{day}</h3>
              {tasks.map((task) => (
                <div key={keyOf(task)} data-state={task.state}>
                  <button title={path(task.project ?? '未知') + ' · 查看会话详情'} onClick={() => open(task)}>
                    {several(view) ? <Mark tool={task.tool} /> : <Icon id="folder-fill" />}
                    <b>{leaf(task.project)}</b>
                    <small>
                      {[label(task, task.since), task.state !== 'finished' && progress(task)?.words, parent(task.project ?? '')]
                        .filter(Boolean).join(' · ')}
                    </small>
                    <time>{moment(task.since, task.since)}</time>
                    <span className="state">{ending(task)}</span>
                  </button>
                  {several(view) && <button className="hand" onClick={() => open(task, true)} {...pass(task, view.closed)} />}
                </div>
              ))}
            </section>
          ))}
          {rest > 0 && <button className="link" onClick={() => setAll(true)}>显示更多 · 还有 {rest} 个</button>}
        </div>
      )}
    </>
  );
}

/** From here on a session may soon have to shorten what it knows. */
const NEARLY_FULL = 0.8;

function Sessions({ view, paint, open }: { view: LiveView; paint: Paint; open: Open }) {
  const [filter, setFilter] = useState<'all' | 'waiting' | 'running'>('all');
  const groups = {
    all: view.tasks,
    waiting: view.tasks.filter(waits),
    running: view.tasks.filter((t) => t.state === 'running'),
  };
  const tasks = groups[filter];
  return (
    <section className="card sessionPanel">
      <div className="between">
        <h2>会话</h2>
        {view.tasks.length > 0 && (
          <div className="tabs" role="group" aria-label="会话状态">
            {([['all', '全部'], ['waiting', '等你处理'], ['running', '正在调用']] as const).map(([key, title]) => (
              <button key={key} aria-pressed={filter === key} onClick={() => setFilter(key)}>
                {title} {groups[key].length}
              </button>
            ))}
          </div>
        )}
      </div>
      {!view.tasks.length ? (
        <div className="idleSessions">
          <img src="/agentdesk.png" width="48" height="48" alt="" />
          <p>
            近 30 分钟没有调用。{followed(view).map((tool) => toolNames[tool]).join(' 或 ')}
            {' '}开始工作后会自动出现在这里。
          </p>
        </div>
      ) : !tasks.length ? (
        <div className="noMatches" role="status">
          {filter === 'waiting' ? '当前没有等你处理的会话' : '当前没有正在调用的会话'}
          <button className="link" onClick={() => setFilter('all')}>查看全部</button>
        </div>
      ) : (
        <table className="sessions" aria-label="会话用量">
          <thead>
            <tr>
              <th scope="col">会话 / 模型</th>
              <th scope="col">本轮用量</th>
              <th scope="col">最近一次</th>
              <th scope="col" title="最近一次调用占模型上下文窗口的比例">上下文</th>
            </tr>
          </thead>
          {tasks.map((task) => (
            <tbody key={keyOf(task)} data-state={task.state}>
              <tr>
                <th colSpan={4} scope="rowgroup">
                  <button title={path(task.project ?? '未知') + ' · 查看会话详情'} onClick={() => open(task)}>
                    {several(view) ? <Mark tool={task.tool} /> : <Icon id="folder-fill" />}
                    <b>{leaf(task.project)}</b>
                    <small>
                      {[label(task, view.now), parent(task.project ?? '')].filter(Boolean).join(' · ')}
                    </small>
                    <span className="state">{status(task, view.now)}</span>
                    <Icon id="chevron-right" />
                  </button>
                </th>
              </tr>
              <Progress task={task} />
              {task.models.map((m, i) => (
                <tr key={i && JSON.stringify([m.model, m.reasoning_effort])}>
                  <th scope="row" title={m.model ?? undefined}>
                    <i style={{ background: paint({ tool: task.tool, model: m.model }) }} />
                    {m.model ?? '未知模型'}
                    <small>
                      {[
                        m.reasoning_effort && '思考强度 ' + effortLabel(m.reasoning_effort),
                        i > 0 && (m.sessions > 1 ? m.sessions + ' 个子会话' : '子会话'),
                        m.state !== task.state && status({ ...m, tool: task.tool }, view.now),
                      ].filter(Boolean).join(' · ')}
                    </small>
                  </th>
                  <td title={m.turn ? split(m.turn) : undefined}><b>{num(m.turn?.total)}</b></td>
                  <td>{num(m.last && tokens(m.last))}</td>
                  <td>
                    {m.context == null ? '—' : (
                      <div className="share" data-full={m.context >= NEARLY_FULL || undefined}>
                        <span><i style={{ width: Math.min(100, 100 * m.context) + '%' }} /></span>
                        <span>{Math.round(100 * m.context)}%</span>
                      </div>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          ))}
        </table>
      )}
      <Older view={view} open={open} />
    </section>
  );
}

/** Round steps that cover `peak` with at most four lines above zero. */
function ticks(peak: number) {
  if (peak <= 0) return [0, 1];
  const size = 10 ** Math.floor(Math.log10(peak / 4));
  const step = Math.max(1, size * [1, 2, 2.5, 5, 10].find((n) => n * size * 4 >= peak)!);
  return Array.from({ length: Math.ceil(peak / step) + 1 }, (_, i) => i * step);
}

function Minutes({ view, colors, paint }: { view: LiveView; colors: Colors; paint: Paint }) {
  const [cursor, setCursor] = useState<number>();
  const layer = (of: Model) => 3 * tools.indexOf(of.tool) + place(colors, of);
  // Stacked by color, so that a model stays in its layer.
  const series = [...view.chart].sort((a, b) => layer(a) - layer(b));
  const legend = [0, 1, 2, 3, 4, 5].map((n) => series.filter((s) => layer(s) === n)).filter((s) => s.length);
  const last = Math.floor(Date.parse(view.now) / 60000);
  const count = series[0]?.minutes.length ?? 0;
  const columns = Array.from({ length: count }, (_, i) => {
    const minute = last - count + 1 + i;
    const parts = series.map(({ tool, model, minutes }) => ({ tool, model, value: minutes[i] })).filter((p) => p.value);
    return {
      minute,
      time: new Date(minute * 60000).toTimeString().slice(0, 5),
      parts,
      total: parts.reduce((n, p) => n + p.value, 0),
    };
  });
  const lines = count ? ticks(Math.max(...columns.map((c) => c.total))) : [];
  const height = (n: number) => (100 * n) / lines[lines.length - 1] + '%';
  // Keep one tab stop as the chart rolls forward. Skip minutes with no readings.
  const readings = columns.filter((column) => column.total > 0);
  const current = readings.find((column) => column.minute === cursor) ?? readings.at(-1);
  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    const bars = [...event.currentTarget.querySelectorAll<HTMLElement>('[tabindex]')];
    const index = bars.indexOf(event.target as HTMLElement);
    if (index < 0) return;
    let next: number;
    switch (event.key) {
      case 'ArrowLeft': next = index - 1; break;
      case 'ArrowRight': next = index + 1; break;
      case 'Home': next = 0; break;
      case 'End': next = bars.length - 1; break;
      default: return;
    }
    event.preventDefault();
    bars[next]?.focus();
  }
  return (
    <section className="card">
      <div className="between">
        <h2>近 30 分钟每分钟用量</h2>
        <div className="legend">
          {legend.map(([first, ...more]) => (
            <span key={layer(first)}>
              <i style={{ background: paint(first) }} />
              {!more.length ? first.model ?? '未知模型'
                : `${several(view) ? shortNames[first.tool] + ' ' : ''}其余 ${more.length + 1} 个模型`}
            </span>
          ))}
        </div>
      </div>
      {!count ? <p className="noMatches">近 30 分钟没有调用</p> : (
        <div className="minutes">
          {lines.map((n) => <span key={n} style={{ bottom: height(n) }}>{scaleLabel(n)}</span>)}
          <div role="group" aria-label="每分钟用量，用左右方向键查看有调用的分钟" onKeyDown={navigate}>
            {columns.map(({ minute, time, parts, total }, i) => (
              <div
                key={minute}
                role="img"
                tabIndex={total ? (current?.minute === minute ? 0 : -1) : undefined}
                onFocus={() => setCursor(minute)}
                aria-label={`${time} 用量 ${num(total)}` + parts.map((p) => `，${p.model ?? '未知模型'} ${num(p.value)}`).join('')}
              >
                {parts.map((p) => (
                  <span key={p.tool + p.model} style={{ height: height(p.value), background: paint(p) }} />
                ))}
                {minute % 5 === 0 && <time>{time}</time>}
                {total > 0 && (
                  <div className="tip" data-side={i < count / 2 ? 'right' : 'left'}>
                    <b>{num(total)}</b> {time}
                    {parts.map((p) => (
                      <div key={p.tool + p.model}>
                        <i style={{ background: paint(p) }} /><b>{num(p.value)}</b> {p.model ?? '未知模型'}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}

function Calls({ view, paint }: { view: LiveView; paint: Paint }) {
  return (
    <section className="card">
      <h2>最近调用</h2>
      <table className="calls">
        <thead>
          <tr>
            {['时间', '项目', '模型', '输入', '缓存输入', '输出'].map((t) => <th scope="col" key={t}>{t}</th>)}
          </tr>
        </thead>
        <tbody>
          {view.calls.map(({ tool, time, project, model, usage }) => (
            <tr key={[tool, time, project, model, tokens(usage)].join()}>
              <td>{time.slice(11, 19)}</td>
              <td title={path(project ?? '未知')}>{several(view) && <Mark tool={tool} />}{leaf(project)}</td>
              <td title={model ?? undefined}><i style={{ background: paint({ tool, model }) }} />{model ?? '未知模型'}</td>
              <td>{num(usage.input_tokens)}</td>
              <td>{num(usage.cached_input_tokens)}</td>
              <td>{num(usage.output_tokens)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

export function LivePage({ live: { view, colors, error }, empty, connect, open }: {
  live: Live;
  /** No logs are connected, and none are being looked for. */
  empty: boolean;
  connect: (action: 'auto' | 'choose') => void;
  open: Open;
}) {
  const paint: Paint = (of) => `var(--${of.tool}-${place(colors, of)})`;
  return (
    <div className="live">
      {error && <div className="banner warning" role="alert">暂时读不到日志，正在重试。{error}</div>}
      {!!view?.offline.length && (
        <div className="banner warning" role="alert">
          暂时读不到 {view.offline.map((tool) => toolNames[tool]).join('、')} 的日志，正在重试。其余照常更新。
        </div>
      )}
      {!!view?.unreadable && (
        <div className="banner warning" role="status">{view.unreadable} 份日志暂时读不到，下面的数字可能偏低。</div>
      )}
      {view && (
        <>
          <UsageCards view={view} />
          <Summary view={view} open={open} />
          <Sessions view={view} paint={paint} open={open} />
          <Minutes view={view} colors={colors} paint={paint} />
          {view.calls.length > 0 && <Calls view={view} paint={paint} />}
          <footer>
            每次模型调用结束后更新。今日用量包含概览中「待核对」的调用，可能高于用量概览。
          </footer>
        </>
      )}
      {view === null && empty && (
        <section className="card empty">
          <img src="/agentdesk.png" width="88" height="88" alt="" />
          <h2>尚未加载日志</h2>
          <p>自动查找本机的 Claude Code 和 Codex 会话，或选择存放 JSONL 日志的文件夹。</p>
          <div className="emptyActions">
            <button className="primary" onClick={() => connect('auto')}>自动识别</button>
            <button className="link" onClick={() => connect('choose')}><Icon id="folder" />选择日志目录</button>
          </div>
        </section>
      )}
    </div>
  );
}
