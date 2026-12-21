import './fd/tokens.css';
import './fd/components.css';
import './fd/icons.js';
import './fd/components.js';
import './style.css';
import { type SetStateAction, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Icon, Models, Spark, Trend } from './Charts';
import { Events, Evidence, Files, Modal } from './Details';
import { LivePage, useLive } from './Live';
import { Settings, type Theme } from './Settings';
import {
  type Dimension,
  type Filters,
  type Report,
  type Result,
  type Row,
  type Section,
  type Totals,
  date,
  dates,
  labels,
  leaf,
  modelEfforts,
  num,
  path,
  selector,
} from './model';

const names = { live: '实时监测', overview: '用量概览', events: '事件明细', files: '数据源' };
const navigation = { live: 'bolt', overview: 'grid', events: 'list-bullet', files: 'folder' };
const metrics = [
  ['total', '总用量', 'chart-bar'],
  ['input', '输入', 'arrow-down-right'],
  ['output', '输出', 'arrow-up-right'],
  ['cached_input', '缓存输入', 'archive'],
] as const;
const groups = { project: 'projects', model: 'models', session: 'sessions' } as const;

function Summary({ data, days, open }: { data: Result; days: string[]; open: () => void }) {
  const usage = data.report.confirmed;
  const byDay = new Map(data.trend.map((d) => [d.day, d.usage]));
  const percent = (value: number | null, base: number) =>
    value == null || !base ? '—' : ((100 * value) / base).toFixed(1) + '%';
  const details = {
    total: days.length > 1 ? '日均 ' + num(Math.round(usage.total / days.length)) : 'Tokens',
    input: '占总量 ' + percent(usage.input, usage.total),
    output: '占总量 ' + percent(usage.output, usage.total),
    cached_input: '占输入 ' + percent(usage.cached_input, usage.input),
  };
  return (
    <div className="metrics">
      {metrics.map(([key, title, icon]) => (
        <button
          className={'card metric ' + key}
          key={key}
          onClick={open}
          title={title + ' · ' + num(usage[key]) + ' Tokens，查看已纳入事件'}
        >
          <span><Icon id={icon} />{key === 'total' ? 'Token 总用量' : title}</span>
          <strong data-total={key === 'total' ? usage.total : undefined}
            className={num(usage[key]).length > 10 ? 'longValue' : undefined}>
            {num(usage[key])}
          </strong>
          <span className="metricFoot">
            <small>{details[key]}</small>
            <Spark points={days.map((day) => {
              const entry = byDay.get(day);
              return entry ? entry[key] : 0;
            })} />
          </span>
        </button>
      ))}
    </div>
  );
}

function Ranking({ report, pick }: { report: Report; pick: (k: Dimension, n: string | null) => void }) {
  const [dimension, setDimension] = useState<Dimension>('project');
  const [sort, setSort] = useState<keyof Totals>('total');
  const [reverse, setReverse] = useState(false);
  const [limit, setLimit] = useState(5);
  const [query, setQuery] = useState('');
  const items = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return report[groups[dimension]]
      .filter((g) => (g.name ?? '未知').toLowerCase().includes(needle))
      .sort((a, b) => ((b.usage[sort] ?? -1) - (a.usage[sort] ?? -1)) * (reverse ? -1 : 1));
  }, [report, dimension, query, sort, reverse]);
  function reorder(k: keyof Totals) {
    setReverse(sort === k ? !reverse : false);
    setSort(k);
  }
  return (
    <section className="card ranking">
      <div className="between rankTools">
        <h2>用量排行</h2>
        <label className="search">
          <Icon id="magnifier" />
          <input
            type="search"
            aria-label={'搜索' + labels[dimension]}
            placeholder={'搜索' + labels[dimension]}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setLimit(5);
            }}
          />
        </label>
        <div className="tabs">
          {(Object.keys(groups) as Dimension[]).map((d) => (
            <button
              aria-pressed={d === dimension}
              key={d}
              onClick={() => {
                setDimension(d);
                setQuery('');
                setLimit(5);
              }}
            >
              {labels[d]}
            </button>
          ))}
        </div>
      </div>
      <div className="rankRow tableHead">
        <span>{labels[dimension]}名称</span>
        <span>用量占比</span>
        {metrics.map(([key, title]) => (
          <button key={key} onClick={() => reorder(key)}
            aria-label={title + (sort === key ? (reverse ? '，当前升序' : '，当前降序') : '') + '，点击排序'}>
            {title}
            {sort === key && <Icon id={reverse ? 'arrow-up' : 'arrow-down'} />}
          </button>
        ))}
      </div>
      {items.slice(0, limit).map((g, i) => {
        const rate = (100 * g.usage.total) / report.confirmed.total;
        return (
          <button
            className="rankRow item"
            key={JSON.stringify([dimension, g.name])}
            onClick={() => pick(dimension, g.name)}
            title={dimension === 'model' ? (g.name ?? '未知') + ' · ' + modelEfforts(g) : g.name ?? '未知'}
          >
            <span className="rankName">
              <small>{String(i + 1).padStart(2, '0')}</small>
              <Icon
                id={dimension === 'project' ? 'folder-fill' : dimension === 'model' ? 'sparkles' : 'doc-text'}
              />
              <span>
                {dimension === 'project' ? leaf(g.name) : (g.name ?? '未知')}
                {dimension === 'model' && <small>{modelEfforts(g)}</small>}
              </span>
            </span>
            <span className="share">
              <span>
                <i style={{ width: rate + '%' }} />
              </span>
              <span>{rate.toFixed(1)}%</span>
            </span>
            {metrics.map(([key]) => (
              <span key={key}>{num(g.usage[key])}</span>
            ))}
            <Icon id="chevron-right" />
          </button>
        );
      })}
      {!items.length && (
        <p className="noMatches" role="status">
          没有匹配的{labels[dimension]}
          {query && <button className="link" onClick={() => setQuery('')}>清除搜索</button>}
        </p>
      )}
      {items.length > limit && (
        <button className="link" onClick={() => setLimit(limit + 25)}>
          显示更多 · 还有 {items.length - limit} 项
        </button>
      )}
    </section>
  );
}

function App() {
  const [settings, setSettings] = useState(false);
  const [theme, setTheme] = useState<Theme>(() =>
    ['dark', 'light'].includes(localStorage.theme) ? localStorage.theme : 'system',
  );
  const system = useMemo(() => matchMedia('(prefers-color-scheme: dark)'), []);
  const [systemDark, setSystemDark] = useState(system.matches);
  const dark = theme === 'system' ? systemDark : theme === 'dark';
  const [section, setSection] = useState<Section>('live');
  const [range, setRange] = useState(7);
  const [end, setEnd] = useState(() => date(new Date()));
  const [filters, setFilters] = useState<Filters>({});
  const [version, setVersion] = useState(0);
  const [status, setStatus] = useState('all');
  const [page, setPage] = useState(0);
  const [data, setData] = useState<Result>();
  const [error, setError] = useState('');
  const [pending, setPending] = useState('');
  const [autoStart, setAutoStart] = useState(() => localStorage.codexAutoStart !== 'off');
  const [progress, setProgress] = useState<[number, number]>();
  const [event, setEvent] = useState<Row>();
  const [confirm, setConfirm] = useState(false);
  const live = useLive();
  const days = useMemo(() => dates(end, range), [end, range]);
  const r = data?.report;
  const source = !r ? '正在加载…' : !data?.cache ? '未连接日志' :
    leaf(r.roots[0]) === 'sessions' ? 'Codex 会话' : leaf(r.roots[0]);
  const busy = !!pending;
  const connected = section === 'live' ? !!live.view && !live.error : !!data?.cache && !data.cache.warning;
  const ranged = section === 'overview' || section === 'events';
  // The automatic update in progress, and the turns it or the last one covered.
  const quiet = useRef<Promise<void>>(Promise.resolve());
  const covered = useRef({ turns: 0, at: 0 });
  const turns = live.view?.finished ?? 0;
  useEffect(() => {
    if (section === 'live' || busy || turns === covered.current.turns) return;
    const timer = setTimeout(() => {
      covered.current = { turns, at: Date.now() };
      quiet.current = quiet.current
        .then(() => invoke<boolean>('update_source', { action: 'refresh', progress: new Channel() }))
        .then((changed) => { if (changed) reload(); })
        .catch((e) => setError(String(e)));
    }, Math.max(0, covered.current.at + 15000 - Date.now()));
    return () => clearTimeout(timer);
  }, [section, busy, turns]);
  useLayoutEffect(() => {
    document.documentElement.dataset.fdTheme = dark ? 'dark' : 'light';
    localStorage.theme = theme;
  }, [dark, theme]);
  useEffect(() => {
    const sync = () => setSystemDark(system.matches);
    const open = () => setSettings(true);
    system.addEventListener('change', sync);
    window.addEventListener('open-settings', open);
    return () => {
      system.removeEventListener('change', sync);
      window.removeEventListener('open-settings', open);
    };
  }, [system]);
  useEffect(() => {
    void update(autoStart ? 'startup' : 'reset');
  }, []);
  useEffect(() => {
    if (!version) return;
    let active = true;
    const view = {
      section,
      status,
      page,
      day: filters.day ?? null,
      range: {
        start: days[0],
        end,
        project: selector(filters.project),
        model: selector(filters.model),
        session: selector(filters.session),
      },
    };
    invoke<Result>('dashboard', { view })
      .then((result) => {
        if (active) setData(result);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, [version, days, end, filters, section, status, page]);

  /** A range that ended today still does after midnight. */
  function follow() {
    setEnd((day) => (day === data?.today ? date(new Date()) : day));
  }
  function reload() {
    follow();
    setVersion((v) => v + 1);
  }
  function nav(s: SetStateAction<Section>, next = 'all') {
    follow();
    setSection(s);
    setPage(0);
    setStatus(next);
    setEvent(undefined);
    window.scrollTo(0, 0);
  }
  function filter(next: Filters) {
    setFilters(next);
    setPage(0);
    setStatus('all');
  }
  function period(n: number) {
    setRange(n);
    setEnd(date(new Date()));
    filter({ ...filters, day: undefined });
  }
  function pick(key: Dimension, value: string | null) {
    filter({ ...filters, [key]: value });
    if (key === 'session') nav('events');
    else window.scrollTo(0, 0);
  }
  async function update(action: string) {
    if (busy) return;
    const automatic = action === 'startup' || action === 'auto';
    setPending(action);
    setError('');
    setProgress(undefined);
    const channel = new Channel<[number, number]>();
    channel.onmessage = setProgress;
    await quiet.current;
    try {
      const changed = await invoke<boolean>('update_source', { action, progress: channel });
      if (changed) {
        if (automatic || ['reset', 'choose', 'clear'].includes(action)) {
          setRange(7);
          setEnd(date(new Date()));
          filter({});
          nav((s) => (s === 'live' ? s : 'overview'));
        }
        setPage(0);
        if (action !== 'startup') reload();
      }
    } catch (e) {
      const reason = String(e);
      setError(action === 'startup'
        ? `未加载本机 Codex 会话。可重新识别或手动选择目录。${reason}`
        : reason);
    } finally {
      if (action === 'startup') setVersion(1);
      setPending('');
    }
  }
  const conditions = (Object.keys(filters) as (keyof Filters)[]).filter((k) => filters[k] !== undefined);
  const noSelection = conditions.length === 0;
  const refresh = (
    <button
      className="icon refresh"
      aria-busy={busy}
      disabled={busy}
      aria-label="刷新"
      title="刷新"
      onClick={() => update(data?.cache ? 'refresh' : 'auto')}
    >
      <Icon id="arrow-clockwise" />
    </button>
  );
  return (
    <div className="layout">
      <aside>
        <div className="brand">
          <img src="/agentdesk.png" width="38" height="38" alt="" />
          <span>AgentDesk</span>
        </div>
        <nav aria-label="主导航">
          {(Object.keys(names) as Section[]).map((k) => (
            <button
              key={k}
              title={names[k]}
              aria-current={section === k ? 'page' : undefined}
              onClick={() => nav(k)}
            >
              <Icon id={navigation[k] + (section === k && k !== 'events' ? '-fill' : '')} />
              <span>{names[k]}</span>
            </button>
          ))}
        </nav>
        <section className="sideSource">
          <small>当前数据源</small>
          <button className="sourceInfo" onClick={() => nav('files')} title={source + ' · 查看数据源'} aria-label="查看数据源">
            <Icon id="tray" />
            <span>{source}{data?.cache && <small>{num(data.files)} 份日志文件</small>}</span>
            <Icon id="chevron-right" />
          </button>
          <button
            disabled={busy || !r}
            className="choose"
            title="选择日志目录"
            onClick={() => update('choose')}
          >
            <Icon id="plus" />
            <span>选择日志目录</span>
          </button>
        </section>
        <div className="sideBottom">
          <button title={dark ? '浅色模式' : '深色模式'} onClick={() => setTheme(dark ? 'light' : 'dark')}>
            <Icon id={dark ? 'sun' : 'moon'} />
            <span>{dark ? '浅色模式' : '深色模式'}</span>
          </button>
          <button title="设置" aria-label="设置" onClick={() => setSettings(true)}>
            <Icon id="gear" />
            <span>设置</span>
          </button>
          <div title="仅在本机处理">
            <Icon id="lock" />
            <span>仅在本机处理</span>
          </div>
        </div>
      </aside>
      <main>
        <header>
          <div>
            <h1>{names[section]}</h1>
            {data && (
              <div className="sub">
                <span className="connection" data-connected={connected} title={source}>{source}</span>
                {ranged && (
                  <span>
                    {days[0]}
                    {range > 1 ? ' 至 ' + end : ''}
                  </span>
                )}
                <span>UTC{data.zone}</span>
              </div>
            )}
          </div>
          <div className="controls">
            {ranged && data && (
              <>
                <div className="fd-segmented" role="radiogroup" aria-label="统计周期">
                  {[1, 7, 30].map((n) => (
                    <label key={n}>
                      <input
                        type="radio"
                        name="period"
                        checked={range === n && end === data.today}
                        onChange={() => period(n)}
                      />
                      <span>{n === 1 ? '今日' : '近 ' + n + ' 天'}</span>
                    </label>
                  ))}
                </div>
                <label className="icon calendar" title="选择结束日期" data-custom={end !== data.today}>
                  <Icon id="calendar" />
                  <input
                    type="date"
                    aria-label="选择结束日期"
                    value={end}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault();
                        e.currentTarget.showPicker();
                      }
                    }}
                    onChange={(e) => {
                      if (e.target.value) {
                        setEnd(e.target.value);
                        filter({ ...filters, day: undefined });
                      }
                    }}
                  />
                </label>
              </>
            )}
            {section !== 'live' ? refresh : (
              <span className="connection" data-connected={connected}>
                {connected ? '监测中' : live.error ? '正在重试' : '未监测'}
              </span>
            )}
          </div>
        </header>
        {busy && (
          <div className="banner" role="status">
            {progress
              ? progress[1]
                ? '正在扫描 ' + progress.join(' / ')
                : '正在查找日志文件…'
              : pending.startsWith('choose')
                ? '请选择日志目录'
                : pending === 'startup' || pending === 'auto'
                  ? '正在识别本机 Codex 会话…'
                  : '正在更新账本…'}
            {pending !== 'clear' && progress && (
              <button onClick={() => invoke('cancel')}>取消扫描</button>
            )}
          </div>
        )}
        {error && (
          <div className="banner warning" role="alert">
            {error}
            <button onClick={() => setError('')}>关闭</button>
          </div>
        )}
        {section !== 'live' && data?.cache?.warning && (
          <div className="banner warning" role="alert">
            来源不可用，当前显示上一次完整结果。{data.cache.warning}
          </div>
        )}
        {section !== 'live' && !!r?.damaged && (
          <div className="banner warning" role="alert">
            {r.damaged} 份压缩日志损坏或不完整，只统计了能读出的部分。
            <button
              onClick={() => {
                filter({});
                nav('events', 'undated');
              }}
            >
              查看
            </button>
          </div>
        )}
        {ranged && !noSelection && (
          <div className="chips">
            {conditions.map((k) => (
              <button
                key={k}
                onClick={() => filter({ ...filters, [k]: undefined })}
                title={filters[k] ?? '未知'}
              >
                <span>
                  {labels[k]} · {k === 'project' ? leaf(filters[k] ?? null) : (filters[k] ?? '未知')}
                </span>
                <Icon id="xmark" />
              </button>
            ))}
            <button className="link" onClick={() => filter({})}>
              清空筛选
            </button>
          </div>
        )}
        {section === 'live' && <LivePage live={live} busy={busy} connect={update} />}
        {section !== 'live' && data && r && (
          <>
            {section === 'overview' && (
              <>
                {r.confirmed.total > 0 && (
                  <Summary data={data} days={filters.day ? [filters.day] : days}
                    open={() => nav('events', 'included')} />
                )}
                {data.cache && (
                  <div className="notice">
                    <button onClick={() => nav('events', 'included')}>
                      <Icon id="checkmark-circle" />
                      已纳入 {r.included} 条
                    </button>
                    <button onClick={() => nav('events', 'review')}>
                      <Icon id="clock" />
                      待核对 {r.review} 条
                    </button>
                    <button onClick={() => nav('files', 'duplicate')}>
                      <Icon id="doc-text" />
                      完整副本 {r.duplicates} 份
                    </button>
                    <small>更新于 {r.scanned_at.slice(0, 16).replace('T', ' ')}</small>
                  </div>
                )}
                {r.confirmed.total > 0 ? (
                  <>
                    <div className="charts">
                      <Trend
                        days={days}
                        trend={data.trend}
                        selected={filters.day}
                        dark={dark}
                        choose={(d) => filter({ ...filters, day: filters.day === d ? undefined : d })}
                      />
                      <Models
                        models={r.models}
                        total={r.confirmed.total}
                        onPick={(n) => pick('model', n)}
                      />
                    </div>
                    <Ranking report={r} pick={pick} />
                  </>
                ) : (
                  <section className="card empty" data-total={r.confirmed.total}>
                    <Icon id="tray" />
                    <h2>{!data.cache ? '尚未加载 Codex 日志' : data.files ? '当前范围没有可确认的用量' : '目录中没有 JSONL 文件'}</h2>
                    <p>{!data.cache ? '自动查找本机 Codex 会话，或选择存放 JSONL 日志的文件夹。'
                      : data.files ? '试试更改统计周期或筛选条件。' : '请选择包含 Codex 会话日志的文件夹。'}</p>
                    <div className="emptyActions">
                      {!data.cache && (
                        <button className="primary" disabled={busy} onClick={() => update('auto')}>
                          自动识别 Codex
                        </button>
                      )}
                      {data.cache && (range !== 30 || end !== data.today) && !!data.files && (
                        <button className="primary" onClick={() => period(30)}>查看近 30 天</button>
                      )}
                      {r.review > 0 && (
                        <button className="link" onClick={() => nav('events', 'review')}>
                          查看待核对事件
                        </button>
                      )}
                      {!noSelection && (
                        <button className="link" onClick={() => filter({})}>
                          清空筛选
                        </button>
                      )}
                      <button className="link" disabled={busy} onClick={() => update('choose')}>
                        <Icon id="folder" />{data.cache ? '更换目录' : '选择日志目录'}
                      </button>
                    </div>
                  </section>
                )}
              </>
            )}
            {section === 'events' && (
              <Events r={r} status={status} change={(s) => nav('events', s)} open={setEvent} />
            )}
            {section === 'files' && (
              <>
                <section className="card source">
                  <div className="between">
                    <h2>
                      {data.cache ? '本机日志' : '未连接日志'} ·{' '}
                      {data.files} 份文件
                    </h2>
                    <button className="primary" disabled={busy} onClick={() => update('choose')}>
                      <Icon id="folder" />
                      选择目录
                    </button>
                  </div>
                  <dl>
                    <div>
                      <dt>日志源</dt>
                      <dd>{data.cache ? path(r.roots[0]) : '未选择'}</dd>
                    </div>
                    {data.cache && path(r.roots[0]) !== data.cache.bindings[0].selected && (
                      <div>
                        <dt>选择入口</dt>
                        <dd>{data.cache.bindings[0].selected}</dd>
                      </div>
                    )}
                    <div>
                      <dt>数据目录</dt>
                      <dd>{path(data.data)}</dd>
                    </div>
                    <div>
                      <dt>扫描时间</dt>
                      <dd>{data.cache ? r.scanned_at.slice(0, 19).replace('T', ' ') : '尚未扫描'}</dd>
                    </div>
                    {data.cache && (
                      <div>
                        <dt>最近扫描</dt>
                        <dd>
                          完整解析 {data.cache.counts.full} · 追加 {data.cache.counts.appended} · 复用{' '}
                          {data.cache.counts.unchanged} · 移除 {data.cache.counts.removed}
                        </dd>
                      </div>
                    )}
                  </dl>
                  <div className="tools">
                    <button disabled={busy} onClick={() => update('auto')}>
                      自动识别 Codex
                    </button>
                    {data.cache && (
                      <>
                        <button disabled={busy} onClick={() => update('rebuild')}>
                          重建缓存
                        </button>
                        <button disabled={busy} className="danger" onClick={() => setConfirm(true)}>
                          清空缓存
                        </button>
                      </>
                    )}
                  </div>
                  <label className="autoStart">
                    <span>启动时自动识别并读取本机 Codex 会话</span>
                    <span className="fd-switch">
                      <input
                        type="checkbox"
                        role="switch"
                        checked={autoStart}
                        disabled={busy}
                        onChange={(e) => {
                          localStorage.codexAutoStart = e.target.checked ? 'on' : 'off';
                          setAutoStart(e.target.checked);
                        }}
                      />
                      <span className="fd-switch__track" />
                    </span>
                  </label>
                  <p>只读扫描 Codex 目录下的 sessions 文件夹。关闭自动识别后，下次启动时可手动加载日志。</p>
                </section>
                <Files r={r} status={status} change={(s) => nav('files', s)} />
              </>
            )}
            {section !== 'overview' && data.count > 10 && (
              <div className="pagination">
                <button disabled={!page} onClick={() => setPage(page - 1)}>
                  上一页
                </button>
                {page + 1} / {Math.ceil(data.count / 10)}
                <button disabled={(page + 1) * 10 >= data.count} onClick={() => setPage(page + 1)}>
                  下一页
                </button>
              </div>
            )}
            <footer>仅统计日志中可确认的 Token 用量，不代表订阅额度或实际账单。</footer>
          </>
        )}
        {section !== 'live' && !r && !error && !busy && <p role="status">正在加载账本…</p>}
      </main>
      {settings && <Settings theme={theme} setTheme={setTheme} close={() => setSettings(false)} />}
      {event && <Evidence e={event} close={() => setEvent(undefined)} />}
      {confirm && (
        <Modal title="清空全部统计缓存？" close={() => setConfirm(false)}>
          <p>这会删除当前数据目录下所有来源的统计库并清空当前显示。源日志和配置会保留。</p>
          <div className="tools">
            <button onClick={() => setConfirm(false)}>取消</button>
            <button
              className="danger"
              onClick={() => {
                setConfirm(false);
                update('clear');
              }}
            >
              确认清空
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
