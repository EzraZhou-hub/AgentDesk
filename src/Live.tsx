import { Fragment, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Icon, scaleLabel } from './Charts';
import {
  type Counts, type LiveView, type Quota, type Task, type Totals, effortLabel, leaf, num, path, toolNames,
} from './model';
import { level, moment, percentLeft, until, windowName } from './quota';
import { keyOf, label, status, waits } from './sessions';

/** Which model holds which chart color. Free places are undefined. */
type Colors = (string | null | undefined)[];
type Live = { view?: LiveView | null; colors: Colors; error: string };
type Paint = (model: string | null) => string;

/** A model keeps its color for as long as it is on the page. */
function assign(colors: Colors, view: LiveView | null): Colors {
  const shown = new Set(
    view && [...view.chart, ...view.tasks.flatMap((t) => t.models), ...view.calls].map((m) => m.model),
  );
  const next = colors.map((m) => (m !== undefined && shown.has(m) ? m : undefined));
  for (const model of shown) {
    const free = next.indexOf(undefined);
    if (free >= 0 && !next.includes(model)) next[free] = model;
  }
  return next;
}

/** Ask once a second, and only after the previous answer. The last view stays up while reading fails. */
export function useLive() {
  const [live, setLive] = useState<Live>({ colors: Array(4).fill(undefined), error: '' });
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
/** Nothing has to be told apart while there is only one. */
export const several = (view: LiveView) => view.tools.length > 1;
/** What each tool has of a total. */
const shares = (view: LiveView, of: 'today' | 'recent') => several(view) && (
  <small className="shares">
    {view.split.map((part, i) => (
      <Fragment key={part.tool}>{i > 0 && ' · '}<span>{toolNames[part.tool]} {num(part[of].total)}</span></Fragment>
    ))}
  </small>
);
const tokens = (c: Counts) => c.input_tokens + c.output_tokens;

function Tiles({ view }: { view: LiveView }) {
  const running = view.tasks.filter((t) => t.state === 'running');
  const models = new Set(running.flatMap((t) => t.models).filter((m) => m.state === 'running').map((m) => m.model));
  const waiting = view.tasks.filter(waits).length;
  const tiles = [
    { title: '正在调用', icon: 'bolt', value: running.length, unit: '个会话',
      detail: [waiting && waiting + ' 个等你处理', models.size && models.size + ' 个模型'].filter(Boolean).join(' · ')
        || '没有进行中的调用' },
    { title: '近 5 分钟', icon: 'timer', value: view.recent.total, detail: split(view.recent),
      more: shares(view, 'recent') },
    { title: '今日', icon: 'chart-bar', value: view.today.total, detail: split(view.today),
      more: shares(view, 'today') },
  ];
  return (
    <div className="metrics">
      {tiles.map(({ title, icon, value, unit, detail, more }) => (
        <div className="card metric" key={title}>
          <span><Icon id={icon} />{title}</span>
          <strong className={num(value).length > 10 ? 'longValue' : undefined}>
            {num(value)}{unit && <small>{unit}</small>}
          </strong>
          <small>{detail}</small>
          {more}
        </div>
      ))}
    </div>
  );
}

function Sessions({ view, paint, open }: { view: LiveView; paint: Paint; open: (task: Task) => void }) {
  if (!view.tasks.length) {
    return (
      <section className="card">
        <h2>会话</h2>
        <p className="noMatches">
          近 30 分钟没有调用。{view.tools.map((tool) => toolNames[tool]).join(' 或 ')} 开始工作后会自动出现在这里。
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
                  <Icon id="folder-fill" />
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
            {task.models.map((m, i) => (
              <tr key={i && JSON.stringify([m.model, m.reasoning_effort])}>
                <th scope="row" title={m.model ?? undefined}>
                  <i style={{ background: paint(m.model) }} />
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

/** What is left of the subscription, as far as the logs know. */
function Limits({ quota, now }: { quota: Quota; now: string }) {
  return (
    <section className="card limits" data-stale={quota.stale || undefined}>
      <div className="between">
        <h2>订阅额度</h2>
        <span className="seen">
          来自 Codex 日志 · <span>{quota.stale && '可能过时，'}更新于 {moment(quota.seen, now)}</span>
        </span>
      </div>
      {quota.windows.map(({ minutes, left, resets }) => (
        <div className="limit" key={minutes} data-level={left == null ? 'gone' : level(left)}>
          <span>{windowName(minutes)}</span>
          <b>{left == null ? '—' : <><small>剩余</small> {percentLeft(left)}</>}</b>
          <span className="meter" aria-hidden><i style={{ width: (left ?? 0) + '%' }} /></span>
          <span className="reset">
            {left == null
              ? `已于 ${moment(resets, now)} 重置，下次调用后更新`
              : `${moment(resets, now)} 重置 · 还有 ${until(resets, now)}`}
          </span>
        </div>
      ))}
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
  const place = (model: string | null) => (colors.indexOf(model) + 5) % 5;
  // Stacked by color, so that a model stays in its layer.
  const series = [...view.chart].sort((a, b) => place(a.model) - place(b.model));
  const others = series.filter((s) => !colors.includes(s.model)).length;
  const last = Math.floor(Date.parse(view.now) / 60000);
  const count = series[0]?.minutes.length ?? 0;
  const columns = Array.from({ length: count }, (_, i) => {
    const minute = last - count + 1 + i;
    const parts = series.map((s) => ({ model: s.model, value: s.minutes[i] })).filter((p) => p.value);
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
          {series.filter((s) => colors.includes(s.model)).map((s) => (
            <span key={s.model}><i style={{ background: paint(s.model) }} />{s.model ?? '未知模型'}</span>
          ))}
          {others > 0 && <span><i style={{ background: 'var(--live-4)' }} />其余 {others} 个模型</span>}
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
                  <span key={p.model} style={{ height: height(p.value), background: paint(p.model) }} />
                ))}
                {minute % 5 === 0 && <time>{time}</time>}
                {total > 0 && (
                  <div className="tip" data-side={i < count / 2 ? 'right' : 'left'}>
                    <b>{num(total)}</b> {time}
                    {parts.map((p) => (
                      <div key={p.model}>
                        <i style={{ background: paint(p.model) }} /><b>{num(p.value)}</b> {p.model ?? '未知模型'}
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
          {view.calls.map(({ time, project, model, usage }) => (
            <tr key={[time, project, model, tokens(usage)].join()}>
              <td>{time.slice(11, 19)}</td>
              <td title={path(project ?? '未知')}>{leaf(project)}</td>
              <td title={model ?? undefined}><i style={{ background: paint(model) }} />{model ?? '未知模型'}</td>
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
  const paint: Paint = (model) => `var(--live-${(colors.indexOf(model) + 5) % 5})`;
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
          {!!view.quota?.windows.length && <Limits quota={view.quota} now={view.now} />}
          <Tiles view={view} />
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
          <p>自动查找本机的 Codex 和 Claude Code 会话，或选择存放 JSONL 日志的文件夹。</p>
          <div className="emptyActions">
            <button className="primary" onClick={() => connect('auto')}>自动识别</button>
            <button className="link" onClick={() => connect('choose')}><Icon id="folder" />选择日志目录</button>
          </div>
        </section>
      )}
    </div>
  );
}
