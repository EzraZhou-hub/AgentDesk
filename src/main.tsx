import './fd/tokens.css';
import './fd/components.css';
import './fd/icons.js';
import './fd/components.js';
import './style.css';
import { type SetStateAction, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Icon, Mark, Models, Spark, Trend } from './Charts';
import { Events, Evidence, Files, Modal, SessionDetails } from './Details';
import { LivePage, several, useLive } from './Live';
import { loaded, open } from './opening';
import { moment } from './quota';
import { keyOf } from './sessions';
import { Settings, type Theme } from './Settings';
import { Sources } from './Sources';
import {
  type Connection,
  type Dimension,
  type Filters,
  type Report,
  type Result,
  type Row,
  type Section,
  type Task,
  type Tool,
  type Totals,
  date,
  dates,
  dayName,
  inOrder,
  labels,
  leaf,
  modelEfforts,
  num,
  selector,
  shortNames,
  toolNames,
  tools,
} from './model';

const names = { live: '实时监测', overview: '用量概览', events: '事件明细', files: '数据源' };
const metrics = [
  ['total', '总用量'],
  ['input', '输入'],
  ['output', '输出'],
  ['cached_input', '缓存输入'],
] as const;
const groups = { project: 'projects', model: 'models', session: 'sessions', tool: 'tools' } as const;
type Grouping = keyof typeof groups;
const icons = { project: 'folder-fill', model: 'sparkles', session: 'doc-text', tool: 'window' };

/** Whether the sources changed, and what went wrong with one of them. */
type Update = [changed: boolean, problem: string | null];

/** The total first, and then what it is made of. */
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
      {metrics.map(([key, title]) => (
        <button
          className={'metric ' + key}
          key={key}
          onClick={open}
          title={title + ' · ' + num(usage[key]) + ' Tokens，查看已纳入事件'}
        >
          <span>{key === 'total' ? 'Token 总用量' : title}</span>
          <strong data-total={key === 'total' ? usage.total : undefined}>{num(usage[key])}</strong>
          <small>{details[key]}</small>
          {/* The others follow the same curve, because nearly all of the total is input. */}
          {key === 'total' && <Spark points={days.map((day) => byDay.get(day)?.total ?? 0)} />}
        </button>
      ))}
    </div>
  );
}

/** What each tool has of the totals. A click leaves only that one. */
function Split({ report, look }: { report: Report; look: (tool: Tool) => void }) {
  const parts = tools.map((tool) => {
    const usage = report.tools.find((group) => group.name === tool)?.usage;
    const { total, input, output } = usage ?? { total: 0, input: 0, output: 0 };
    return { tool, total, input, output, share: (100 * total) / report.confirmed.total };
  });
  return (
    <section className="split" aria-label="两个应用各自的用量">
      <div className="splitBar" aria-hidden="true">
        {parts.map(({ tool, share }) => (
          <i key={tool} style={{ width: share + '%', background: `var(--${tool}-0)` }} />
        ))}
      </div>
      {parts.map(({ tool, total, input, output, share }) => (
        <button key={tool} title={'只看 ' + toolNames[tool]} onClick={() => look(tool)}>
          <Mark tool={tool} />
          <span><b>{toolNames[tool]}</b> <small>{share.toFixed(1)}%</small></span>
          <span>
            <strong>{num(total)}</strong> <small>输入 {num(input)}</small> <small>输出 {num(output)}</small>
          </span>
          <Icon id="chevron-right" />
        </button>
      ))}
    </section>
  );
}

/** Reports only know tools by their codes. */
const titleOf = (dimension: Grouping, name: string | null) =>
  dimension === 'tool' ? toolNames[name as Tool] : name ?? '未知';

function Ranking({ report, both, tool, pick }: {
  report: Report;
  /** Whether there are two tools to compare. */
  both: boolean;
  /** The only one that is shown. Its bars have its color. */
  tool?: Tool;
  pick: (k: Grouping, n: string | null) => void;
}) {
  const [chosen, setDimension] = useState<Grouping>('project');
  const dimension = both || chosen !== 'tool' ? chosen : 'project';
  const [sort, setSort] = useState<keyof Totals>('total');
  const [reverse, setReverse] = useState(false);
  const [limit, setLimit] = useState(5);
  const [query, setQuery] = useState('');
  const items = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return report[groups[dimension]]
      .filter((g) => titleOf(dimension, g.name).toLowerCase().includes(needle))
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
          {(Object.keys(groups) as Grouping[]).filter((d) => both || d !== 'tool').map((d) => (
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
        const title = titleOf(dimension, g.name);
        const of = dimension === 'tool' ? g.name as Tool : tool;
        return (
          <button
            className="rankRow item"
            key={JSON.stringify([dimension, g.name])}
            onClick={() => pick(dimension, g.name)}
            title={dimension === 'model' ? title + ' · ' + modelEfforts(g) : title}
          >
            <span className="rankName">
              <small>{String(i + 1).padStart(2, '0')}</small>
              {dimension === 'tool' ? <Mark tool={g.name as Tool} /> : <Icon id={icons[dimension]} />}
              <span>
                {dimension === 'project' ? leaf(g.name) : title}
                {dimension === 'model' && <small>{modelEfforts(g)}</small>}
              </span>
            </span>
            <span className="share">
              <span>
                <i style={{ width: rate + '%', background: of && `var(--${of}-0)` }} />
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
        <button className="link more" onClick={() => setLimit(limit + 25)}>
          显示更多 · 还有 {items.length - limit} 项
        </button>
      )}
    </section>
  );
}

/** Named after its folder, unless that is where the tool keeps its logs anyway. */
function sourceName({ tool, cache }: Connection) {
  const folder = leaf(cache.bindings[0].resolved);
  return ['sessions', 'projects'].includes(folder) ? toolNames[tool] + ' 会话' : folder;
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
  /** The only one to look at. */
  const [tool, setTool] = useState<Tool>();
  const [version, setVersion] = useState(0);
  const [status, setStatus] = useState('all');
  const [page, setPage] = useState(0);
  const [data, setData] = useState<Result>();
  const [error, setError] = useState('');
  const [pending, setPending] = useState('');
  /** The last result is up, and the scan has not taken long yet. */
  const [brief, setBrief] = useState(false);
  const [autoStart, setAutoStart] = useState(() => localStorage.codexAutoStart !== 'off');
  const [progress, setProgress] = useState<[tool: Tool, done: number, all: number]>();
  const [event, setEvent] = useState<Row>();
  const [session, setSession] = useState<{ task: Task; reason?: string | null; over?: boolean }>();
  const [confirm, setConfirm] = useState(false);
  const live = useLive();
  const days = useMemo(() => dates(end, range), [end, range]);
  const r = data?.report;
  const sources = inOrder(data?.connected ?? []);
  const both = sources.length > 1;
  const source = !r ? '正在加载…' : !sources.length ? '未连接日志'
    : both ? sources.map((s) => toolNames[s.tool]).join('、') : sourceName(sources[0]);
  const outdated = sources.filter((s) => s.cache.warning);
  const busy = !!pending;
  const connected = section === 'live' ? !!live.view && !live.error : sources.length > outdated.length;
  const ranged = section === 'overview' || section === 'events';
  // The automatic update in progress, and what had been used when the last one began.
  const quiet = useRef<Promise<void>>(Promise.resolve());
  const covered = useRef({ used: '', at: 0 });
  // Changes with every call. A turn can take hours, so its end is too late.
  const used = live.view ? `${live.view.today.total} ${live.view.finished}` : '';
  useEffect(() => {
    if (section === 'live' || busy || !used || used === covered.current.used) return;
    const timer = setTimeout(() => {
      covered.current = { used, at: Date.now() };
      quiet.current = quiet.current
        .then(() => invoke<Update>('update_source', { action: 'refresh', progress: new Channel() }))
        .then(([changed, problem]) => {
          if (changed) reload();
          if (problem) setError(problem);
        })
        .catch((e) => setError(String(e)));
    }, Math.max(0, covered.current.at + 15000 - Date.now()));
    return () => clearTimeout(timer);
  }, [section, busy, used]);
  const settled = !!data && !busy && (live.view !== undefined || !!live.error || !sources.length);
  useEffect(() => {
    if (settled) loaded();
  }, [settled]);
  useLayoutEffect(() => {
    document.documentElement.dataset.fdTheme = dark ? 'dark' : 'light';
    localStorage.theme = theme;
  }, [dark, theme]);
  useEffect(() => {
    const sync = () => setSystemDark(system.matches);
    const open = () => setSettings(true);
    // Comes with the reason why its own window does not.
    const show = (e: Event) => setSession((e as CustomEvent).detail);
    system.addEventListener('change', sync);
    window.addEventListener('open-settings', open);
    window.addEventListener('open-session', show);
    return () => {
      system.removeEventListener('change', sync);
      window.removeEventListener('open-settings', open);
      window.removeEventListener('open-session', show);
    };
  }, [system]);
  useEffect(() => {
    // Once it has left the list, the last that was known about it stays up.
    const all = [...live.view?.tasks ?? [], ...live.view?.away?.tasks ?? []];
    const latest = (old: Task) => all.find((t) => keyOf(t) === keyOf(old)) ?? old;
    setSession((old) => old && { ...old, task: latest(old.task) });
  }, [live.view]);
  useEffect(() => {
    void update(autoStart ? 'startup' : 'reset');
  }, []);
  useEffect(() => {
    if (!version) return;
    let active = true;
    const view = {
      tool: tool ?? null,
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
  }, [version, days, end, filters, tool, section, status, page]);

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
  function look(at?: Tool) {
    setTool(at);
    setPage(0);
  }
  function pick(key: Grouping, value: string | null) {
    if (key === 'tool') look(value as Tool);
    else filter({ ...filters, [key]: value });
    if (key === 'session') nav('events');
    else window.scrollTo(0, 0);
  }
  async function jump(task: Task) {
    const reason = await invoke<string | null>('jump', { key: keyOf(task), details: false }).catch(String);
    setSession((old) => old && keyOf(old.task) === keyOf(task) ? { ...old, reason } : old);
  }
  async function update(action: string) {
    if (busy) return;
    const automatic = action === 'startup' || action === 'auto';
    setPending(action);
    setError('');
    setProgress(undefined);
    const channel = new Channel<NonNullable<typeof progress>>();
    channel.onmessage = setProgress;
    await quiet.current;
    let recalled = false;
    let timer: number | undefined;
    try {
      if (action === 'startup') {
        setBrief(true);
        [recalled] = await invoke<Update>('update_source', { action: 'recall', progress: new Channel() });
        if (recalled) {
          reload();
          timer = window.setTimeout(() => setBrief(false), 1000);
        } else setBrief(false);
      }
      const [changed, problem] = await invoke<Update>('update_source', { action, progress: channel });
      if (problem) setError(problem);
      // Whoever looks at the last result already keeps their place.
      if (changed && !recalled) {
        if (automatic || ['reset', 'choose', 'clear'].includes(action)) {
          setRange(7);
          setEnd(date(new Date()));
          filter({});
          look();
          nav((s) => (s === 'live' ? s : 'overview'));
        }
        setPage(0);
        if (action !== 'startup') reload();
      }
    } catch (e) {
      const reason = String(e);
      setError(recalled ? `没有更新成功，显示的是上次的结果。${reason}` : action === 'startup'
        ? `未加载本机会话。可重新识别或手动选择目录。${reason}`
        : reason);
    } finally {
      if (action === 'startup') reload();
      clearTimeout(timer);
      setBrief(false);
      setPending('');
    }
  }
  const conditions = (Object.keys(filters) as (keyof Filters)[]).filter((k) => filters[k] !== undefined);
  const noSelection = conditions.length === 0;
  /** What the numbers are based on. */
  const notice = r && sources.length > 0 && (
    <div className="notice">
      <button onClick={() => nav('events', 'included')}>
        <Icon id="checkmark-circle" />
        已纳入 {num(r.included)} 条
      </button>
      <button data-some={r.review > 0 || undefined} onClick={() => nav('events', 'review')}>
        <Icon id="clock" />
        待核对 {num(r.review)} 条
      </button>
      <button onClick={() => nav('files', 'duplicate')}>
        <Icon id="doc-text" />
        完整副本 {num(r.duplicates)} 份
      </button>
      <small title={r.scanned_at.slice(0, 19).replace('T', ' ')}>
        更新于 {moment(r.scanned_at, new Date().toISOString())}
      </small>
    </div>
  );
  const refresh = (
    <button
      className="icon refresh"
      aria-busy={busy}
      disabled={busy}
      aria-label="刷新"
      title="刷新"
      onClick={() => update(sources.length ? 'refresh' : 'auto')}
    >
      <Icon id="arrow-clockwise" />
    </button>
  );
  return (
    <div className="layout">
      <aside>
        <div className="brand">
          <img src="/agentdesk.png" width="44" height="44" alt="" />
          <span>AgentDesk</span>
        </div>
        <nav aria-label="主导航">
          {(Object.keys(names) as Section[]).map((k) => (
            <button
              key={k}
              title={names[k]}
              aria-label={names[k]}
              aria-current={section === k ? 'page' : undefined}
              onClick={() => nav(k)}
            >
              <img src={`/icons/${k}.png`} width="26" height="26" alt="" />
              <span>{names[k]}</span>
            </button>
          ))}
        </nav>
        <section className="sideSource" aria-label="当前数据源">
          <small>当前数据源</small>
          <button className="sourceInfo" onClick={() => nav('files')} title={source + ' · 查看数据源'} aria-label="查看数据源">
            <Icon id="tray" />
            {both ? (
              <span className="sourceList">
                {sources.map(({ tool, files }) => (
                  <span key={tool}><Mark tool={tool} />{shortNames[tool]} <small>{num(files)} 份</small></span>
                ))}
              </span>
            ) : (
              <span>
                {source}
                {sources.length > 0 && <small>{num(sources[0].files)} 份日志文件</small>}
              </span>
            )}
            <Icon id="chevron-right" />
          </button>
        </section>
        <div className="sideBottom">
          <button title={dark ? '浅色模式' : '深色模式'} onClick={() => setTheme(dark ? 'light' : 'dark')}>
            <Icon id={dark ? 'sun' : 'moon'} />
            <span>{dark ? '浅色模式' : '深色模式'}</span>
          </button>
          <button title="设置" aria-label="设置" onClick={() => setSettings(true)}>
            <Icon id="gear-fill" />
            <span>设置</span>
          </button>
          <div title="仅在本机处理">
            <Icon id="lock" />
            <span>仅在本机处理</span>
          </div>
        </div>
      </aside>
      <main>
        <header className={section === 'live' ? 'liveHeader' : undefined}>
          <div>
            <h1>{names[section]}</h1>
            {data && (
              <div className="sub">
                {both && section !== 'live' ? (
                  <div className="tabs" role="group" aria-label="工具">
                    {[undefined, ...sources.map((s) => s.tool)].map((t) => (
                      <button key={t ?? ''} aria-pressed={t === tool} onClick={() => look(t)}>
                        {t ? toolNames[t] : '全部'}
                      </button>
                    ))}
                  </div>
                ) : <span className="connection" data-connected={connected} title={source}>{source}</span>}
                {ranged && (
                  <span>
                    {dayName(days[0], data.today)}
                    {range > 1 && '至 ' + dayName(end, data.today)}
                  </span>
                )}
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
              <span className="connection" role="status" data-connected={connected}>
                {connected ? '监测中' : live.error ? '正在重试' : '未监测'}
              </span>
            )}
          </div>
        </header>
        {busy && !brief && (
          <div className="banner" role="status">
            {progress
              ? progress[2]
                ? `正在扫描 ${toolNames[progress[0]]} 的日志 ${progress[1]} / ${progress[2]}`
                : '正在查找日志文件…'
              : pending.startsWith('choose')
                ? '请选择日志目录'
                : pending === 'startup' || pending === 'auto'
                  ? '正在识别本机会话…'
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
        {section !== 'live' && outdated.map((s) => (
          <div className="banner warning" role="alert" key={s.tool}>
            读不到 {toolNames[s.tool]} 的日志，当前显示上一次完整结果。{s.cache.warning}
          </div>
        ))}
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
        {section === 'live' && <LivePage live={live} empty={!busy && !!data && !sources.length} connect={update} open={(task, over) => setSession({ task, over })} />}
        {section !== 'live' && data && r && (
          <>
            {section === 'overview' && (
              <>
                {r.confirmed.total > 0 ? (
                  <>
                    <section className="card totals" aria-label="用量合计">
                      <Summary data={data} days={filters.day ? [filters.day] : days}
                        open={() => nav('events', 'included')} />
                      {both && !tool && <Split report={r} look={look} />}
                      {notice}
                    </section>
                    <div className="charts">
                      <Trend
                        days={days}
                        trend={data.trend}
                        both={both}
                        tool={tool}
                        selected={filters.day}
                        dark={dark}
                        choose={(d) => filter({ ...filters, day: filters.day === d ? undefined : d })}
                      />
                      <Models
                        models={r.models}
                        total={r.confirmed.total}
                        both={both}
                        onPick={(n) => pick('model', n)}
                      />
                    </div>
                    <Ranking report={r} both={both && !tool} tool={tool} pick={pick} />
                  </>
                ) : (
                  <>
                    <section className="card empty" data-total={r.confirmed.total}>
                      <img src="/agentdesk.png" width="88" height="88" alt="" />
                      <h2>{!sources.length ? '尚未加载日志' : data.files ? '当前范围没有可确认的用量' : '目录中没有 JSONL 文件'}</h2>
                      <p>{!sources.length ? '自动查找本机的 Claude Code 和 Codex 会话，或选择存放 JSONL 日志的文件夹。'
                        : data.files ? '试试更改统计周期或筛选条件。' : '请选择包含会话日志的文件夹。'}</p>
                      <div className="emptyActions">
                        {!sources.length && (
                          <button className="primary" disabled={busy} onClick={() => update('auto')}>
                            自动识别
                          </button>
                        )}
                        {sources.length > 0 && (range !== 30 || end !== data.today) && !!data.files && (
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
                          <Icon id="folder" />{sources.length ? '更换目录' : '选择日志目录'}
                        </button>
                      </div>
                    </section>
                    {notice}
                  </>
                )}
              </>
            )}
            {section === 'events' && (
              <Events r={r} both={both} status={status} change={(s) => nav('events', s)} open={setEvent} />
            )}
            {section === 'files' && (
              <>
                <Sources connected={sources} quotas={live.view?.quotas} data={data.data} busy={busy} update={update}
                  clear={() => setConfirm(true)} autoStart={autoStart}
                  setAutoStart={(on) => {
                    localStorage.codexAutoStart = on ? 'on' : 'off';
                    setAutoStart(on);
                  }} />
                <Files r={r} status={status} change={(s) => nav('files', s)} />
              </>
            )}
            {section !== 'overview' && data.count > 10 && (
              <div className="pagination">
                <button disabled={!page} onClick={() => setPage(page - 1)}>
                  <Icon id="chevron-left" />上一页
                </button>
                {page + 1} / {Math.ceil(data.count / 10)}
                <button disabled={(page + 1) * 10 >= data.count} onClick={() => setPage(page + 1)}>
                  下一页<Icon id="chevron-right" />
                </button>
              </div>
            )}
            <footer>仅统计日志中可确认的 Token 用量，不代表订阅额度或实际账单。{ranged && `按 UTC${data.zone} 分日。`}</footer>
          </>
        )}
        {section !== 'live' && !r && !error && !busy && <p role="status">正在加载账本…</p>}
      </main>
      {settings && <Settings theme={theme} setTheme={setTheme} close={() => setSettings(false)} />}
      {event && <Evidence e={event} close={() => setEvent(undefined)} />}
      {session && (
        <SessionDetails
          key={keyOf(session.task)}
          task={session.task}
          now={live.view?.now ?? session.task.seen}
          both={!!live.view && several(live.view)}
          closed={live.view?.closed ?? []}
          reason={session.reason}
          over={session.over}
          close={() => setSession(undefined)}
          jump={() => jump(session.task)}
          events={(id) => {
            setSession(undefined);
            look();
            pick('session', id);
          }}
        />
      )}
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

void open();
createRoot(document.getElementById('root')!).render(<App />);
