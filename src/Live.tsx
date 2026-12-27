import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Icon, Mark, scaleLabel } from './Charts';
import {
  type Counts, type LiveView, type Quota, type Step, type Task, type Tool, type Totals,
  effortLabel, leaf, num, path, shortNames, toolNames, tools,
} from './model';
import { asOf, details, historical, level, origins, percentLeft, quotaOf, windowName } from './quota';
import { doing, gone, keyOf, label, outcome, progress, status, waits } from './sessions';

type Model = { tool: Tool; model: string | null };
/** Which models hold the two colors of each tool. Free places are undefined. */
type Colors = Record<Tool, (string | null | undefined)[]>;
type Live = { view?: LiveView | null; colors: Colors; error: string };
type Paint = (of: Model) => string;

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
      try {
        const view = await invoke<LiveView | null>('live');
        if (active) setLive(({ colors }) => ({ view, colors: assign(colors, view), error: '' }));
      } catch (e) {
        if (active) setLive((old) => ({ ...old, error: String(e) }));
      }
      // On the second, so that a running clock never skips one.
      if (active) timer = window.setTimeout(look, 1000 - (Date.now() % 1000));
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
export function Remains({ quota, now }: { quota: Quota; now: string }) {
  const since = asOf(quota, now);
  return (
    <>
      {quota.windows.map((w) => (
        <span key={w.minutes} data-level={w.left == null || historical(quota) ? undefined : level(w.left)}>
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
function AppCard({ view, tool }: { view: LiveView; tool: Tool }) {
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
      <div className="quota" tabIndex={0}>
        {quota ? <><span>额度剩余</span><Remains quota={quota} now={view.now} /></> : '暂无额度数据'}
        <div className="tip">
          {(quota ? details(quota, view.now) : [origins[tool].missing]).map((line) => <div key={line}>{line}</div>)}
        </div>
      </div>
    </section>
  );
}

/** What happened while nobody was there, until it is put away. */
function Summary({ view, open }: { view: LiveView; open: (task: Task) => void }) {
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

function Sessions({ view, paint, open }: { view: LiveView; paint: Paint; open: (task: Task) => void }) {
  if (!view.tasks.length) {
    return (
      <section className="card">
        <h2>会话</h2>
        <p className="noMatches">
          近 30 分钟没有调用。{followed(view).map((tool) => toolNames[tool]).join(' 或 ')}
          {' '}开始工作后会自动出现在这里。
        </p>
      </section>
    );
  }
  return (
    <section className="card">
      <h2>会话</h2>
      <table className="sessions">
        <thead>
          <tr>
            <th scope="col">模型</th>
            <th scope="col">本轮用量</th>
            <th scope="col">最近一次</th>
            <th scope="col" title="最近一次调用占模型上下文窗口的比例">上下文</th>
          </tr>
        </thead>
        {view.tasks.map((task) => (
          <tbody key={keyOf(task)} data-state={task.state}>
            <tr>
              <th colSpan={4} scope="rowgroup">
                <button title={path(task.project ?? '未知') + ' · 查看会话详情'} onClick={() => open(task)}>
                  {several(view) ? <Mark tool={task.tool} /> : <Icon id="folder-fill" />}
                  <b>{leaf(task.project)}</b>
                  <small>
                    {[several(view) && toolNames[task.tool], label(task, view.now), path(task.project ?? '')]
                      .filter(Boolean).join(' · ')}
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
                    <div className="share">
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
    </section>
  );
}

/** Round steps that cover `peak` with at most four lines above zero. */
function ticks(peak: number) {
  const size = 10 ** Math.floor(Math.log10(peak / 4));
  const step = Math.max(1, size * [1, 2, 2.5, 5, 10].find((n) => n * size * 4 >= peak)!);
  return Array.from({ length: Math.ceil(peak / step) + 1 }, (_, i) => i * step);
}

function Minutes({ view, colors, paint }: { view: LiveView; colors: Colors; paint: Paint }) {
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
          <div>
            {columns.map(({ minute, time, parts, total }, i) => (
              <div
                key={minute}
                role="img"
                tabIndex={total ? 0 : undefined}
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
            {['时间', '工作空间', '模型', '输入', '缓存输入', '输出'].map((t) => <th scope="col" key={t}>{t}</th>)}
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

export function LivePage({ live: { view, colors, error }, busy, connect, open }: {
  live: Live;
  busy: boolean;
  connect: (action: 'auto' | 'choose') => void;
  open: (task: Task) => void;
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
          <div className="apps" data-both={several(view) || undefined}>
            {followed(view).map((tool) => <AppCard key={tool} view={view} tool={tool} />)}
          </div>
          <Summary view={view} open={open} />
          <Sessions view={view} paint={paint} open={open} />
          <Minutes view={view} colors={colors} paint={paint} />
          {view.calls.length > 0 && <Calls view={view} paint={paint} />}
          <footer>
            每次模型调用结束后更新。今日用量包含概览中「待核对」的调用，可能高于用量概览。
          </footer>
        </>
      )}
      {view === null && !busy && (
        <section className="card empty">
          <Icon id="tray" />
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
