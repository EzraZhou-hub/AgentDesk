import './fd/icons.js';
import './island.css';
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Icon } from './Charts';
import { several, useLive } from './Live';
import {
  type Alert, type LiveView, type Quota, type QuotaWindow, type Task, type Tool, effortLabel, leaf,
} from './model';
import { level, moment, percentLeft, tightest, windowName } from './quota';
import { brief, elapsed, keyOf, label, waits } from './sessions';
import type { IslandSettings, NotifySettings } from './Settings';

/** Size of the window, as in island.rs. */
const WIDTH = 800;
const HEIGHT = 460;
/** Sessions that the card has room for. */
const ROOM = 5;

type Place = { docked: boolean; up: boolean; left: number; right: number; settings: IslandSettings };
type Rect = [x: number, y: number, width: number, height: number];

const digits = new Intl.NumberFormat('en', {
  notation: 'compact', minimumSignificantDigits: 3, maximumSignificantDigits: 3,
});
/** Always three digits, so that the line keeps its width. */
function short(n?: number | null) {
  if (n == null) return '—';
  return n < 1000 ? String(n) : digits.format(n).replace('K', 'k');
}
const percent = (part?: number | null, all = 1) =>
  part == null || !all ? '—' : Math.round((100 * part) / all) + '%';
const since = (time: string) => elapsed(Date.now() - Date.parse(time));
/** There is little room, and nobody takes this one for anything else. */
const shortNames: Record<Tool, string> = { codex: 'Codex', claude: 'Claude' };
/** One state of one session, which the user has seen or not. */
const mark = (task: Task) => [keyOf(task), task.state, task.since].join('|');

/** The latest news of a kind, for as long as it gets the line. */
function useNews<T>(view: LiveView | null | undefined, kind: (alert: Alert) => T | false | undefined, seconds: number) {
  const last = useRef<string>(undefined);
  const [news, setNews] = useState<{ about: T; until: number }>();
  useEffect(() => {
    if (!view) return;
    // What came before the page did is old.
    const since = Date.parse(last.current ?? view.now);
    last.current = view.now;
    for (const alert of view.alerts) {
      const about = Date.parse(alert.at) > since && kind(alert);
      if (about && seconds) setNews({ about, until: Date.now() + seconds * 1000 });
    }
  }, [view]);
  useEffect(() => {
    if (!news) return;
    const timer = setTimeout(() => setNews(undefined), news.until - Date.now());
    return () => clearTimeout(timer);
  }, [news]);
  return news?.about;
}

/** The tightest window, small, at the end of the line. Named if nothing before it says whose it is. */
function Gauge({ quota, named }: { quota?: Quota | null; named?: boolean }) {
  const w = tightest(quota?.windows ?? []);
  if (!w) return null;
  return (
    <span className="gauge" data-level={level(w.left)} data-stale={quota!.stale || undefined}
      title={windowName(w.minutes) + '额度剩余'}>
      {named && 'Codex '}额度 {percentLeft(w.left)}
    </span>
  );
}

/** Fit the island around its line or its card. */
function useShape(open: boolean, place?: Place) {
  const shell = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const cut = useRef<{ goal: string; now: Rect; done: Promise<unknown>; timer: number }>(undefined);
  useLayoutEffect(() => {
    if (!place) return;
    const { offsetWidth: w, offsetHeight: h } = (open ? card : strip).current!;
    const gap = open ? 8 : 0;
    // Next to a side of the screen it moves over instead of hanging out.
    const shift = Math.min(Math.max(0, w / 2 + gap - place.left), place.right - gap - w / 2);
    const goal: Rect = [WIDTH / 2 + shift - w / 2, place.up ? HEIGHT - h : 0, w, h];
    const old = cut.current;
    // Clicks only reach this part of the window, and nothing is drawn outside
    // it. So it grows before the island does, and shrinks after it.
    if (old?.goal !== goal + '@' + devicePixelRatio) {
      const [a, b] = [old?.now ?? goal, goal];
      const [x, y] = [Math.min(a[0], b[0]), Math.min(a[1], b[1])];
      const now: Rect = [x, y, Math.max(a[0] + a[2], b[0] + b[2]) - x, Math.max(a[1] + a[3], b[1] + b[3]) - y];
      const set = (rect: Rect) => invoke('island_shape', { rect }).catch(() => {});
      const next = { goal: goal + '@' + devicePixelRatio, now, done: set(now), timer: 0 };
      next.timer = window.setTimeout(() => {
        next.now = goal;
        void set(goal);
      }, 340);
      clearTimeout(old?.timer);
      cut.current = next;
    }
    void cut.current!.done.then(() => {
      const { classList, style } = shell.current!;
      classList.toggle('open', open);
      classList.toggle('up', place.up);
      classList.toggle('float', !place.docked);
      style.width = w + 'px';
      style.height = h + 'px';
      style.transform = `translateX(calc(-50% + ${shift}px))`;
    });
  });
  return { shell, strip, card };
}

function Line({ view, error, warning, about, more }: {
  view?: LiveView | null; error: string; warning?: QuotaWindow; about?: Task; more: number;
}) {
  const both = !!view && several(view);
  /** Where it is, and in which tool if there are two. */
  const name = ({ project, tool }: Task) => (
    <>
      <span className="name">{leaf(project)}</span>
      {both && <span className="dim">{shortNames[tool]}</span>}
    </>
  );
  if (warning) {
    const left = warning.left ?? 0;
    return (
      <>
        <i className="dot" data-level={level(left)} />
        <span className="name">{both && 'Codex '}{windowName(warning.minutes)}额度只剩</span>
        <b className="gauge" data-level={level(left)}>{percentLeft(left)}</b>
        <span className="dim">{moment(warning.resets, view?.now ?? warning.resets)} 重置</span>
      </>
    );
  }
  if (about?.state === 'finished') {
    return (
      <>
        <Icon id="checkmark" />
        {name(about)}
        <span className="dim">本轮</span>
        <b>{short(about.models[0].turn?.total)}</b>
        <span className="dim">用时</span>
        <span>{elapsed(Date.parse(about.since) - Date.parse(about.started ?? about.since))}</span>
      </>
    );
  }
  if (about) {
    return (
      <>
        <i className="dot" data-state={about.state} />
        {name(about)}
        <span className="doing" data-state={about.state}>{brief(about, view?.now ?? about.since)}</span>
        {more > 0 && <span className="badge">+{more}</span>}
      </>
    );
  }
  if (error || !view) {
    return (
      <>
        <i className="dot" />
        <span className="dim">{error ? '读不到日志，正在重试' : '等待日志'}</span>
      </>
    );
  }
  const busy = view.tasks.filter((t) => t.state === 'running');
  if (!busy.length) {
    return (
      <>
        <span className="dim">今日</span>
        <b>{short(view.today.total)}</b>
        <Gauge quota={view.quota} named={both} />
      </>
    );
  }
  const [task] = busy;
  const [first] = task.models;
  return (
    <>
      <i className="dot" data-state="running" />
      {name(task)}
      <b>{short(first.turn?.total)}</b>
      <span className="dim">{since(first.since)}</span>
      {busy.length > 1 && <span className="badge">+{busy.length - 1}</span>}
      {task.tool === 'codex' && <Gauge quota={view.quota} />}
    </>
  );
}

function Card({ view }: { view?: LiveView | null }) {
  const tasks = view?.tasks ?? [];
  const both = !!view && several(view);
  const waiting = tasks.filter(waits).length;
  const running = tasks.filter((t) => t.state === 'running').length;
  return (
    <>
      <div className="summary">
        {[waiting && waiting + ' 个等你处理', running && running + ' 个正在调用'].filter(Boolean).join(' · ')
          || (!view ? '还没有读到日志' : tasks.length ? '没有进行中的调用' : '近 30 分钟没有调用')}
      </div>
      {!!tasks.length && <div className="row head"><span /><span>本轮</span><span>缓存</span><span>上下文</span></div>}
      {/* What helpers use is in the main window. */}
      {tasks.slice(0, ROOM).map((task) => {
        const [m] = task.models;
        return (
          <section key={keyOf(task)} data-key={keyOf(task)} data-state={task.state}>
            <div className="space">
              <i className="dot" data-state={task.state} />
              <b>{leaf(task.project)}</b>
              <span className="dim">{both && shortNames[task.tool] + ' · '}{label(task, view!.now)}</span>
              <span className="doing" data-state={task.state}>{brief(task, view!.now)}</span>
            </div>
            <div className="row">
              <span>
                {m.model ?? '未知模型'}{' '}
                {m.reasoning_effort && <span className="dim">{effortLabel(m.reasoning_effort)}</span>}
              </span>
              <b>{short(m.turn?.total)}</b>
              <span className="dim">{percent(m.turn?.cached_input, m.turn?.input)}</span>
              <span className="context dim">
                <span><i style={{ width: Math.min(100, 100 * (m.context ?? 0)) + '%' }} /></span>
                {percent(m.context)}
              </span>
            </div>
          </section>
        );
      })}
      {tasks.length > ROOM && <div className="row dim"><span>还有 {tasks.length - ROOM} 个会话</span></div>}
      {!!view?.quota?.windows.length && (
        <div className="quota" data-stale={view.quota.stale || undefined}>
          {view.quota.windows.map(({ minutes, left, resets }) => (
            <div className="limit" key={minutes} data-level={left == null ? 'gone' : level(left)}>
              <span>{both && 'Codex '}{windowName(minutes)}额度</span>
              <span className="meter"><i style={{ width: (left ?? 0) + '%' }} /></span>
              <b>{left == null ? '已重置' : '剩 ' + percentLeft(left)}</b>
              <span className="dim">{left == null ? '待更新' : moment(resets, view.now)}</span>
            </div>
          ))}
          {view.quota.stale && <div className="dim note">可能过时，更新于 {moment(view.quota.seen, view.now)}</div>}
        </div>
      )}
      {view && (
        <footer>
          <span>今日 <b>{short(view.today.total)}</b></span>
          <span>近 5 分钟 <b>{short(view.recent.total)}</b></span>
        </footer>
      )}
    </>
  );
}

function Island() {
  const live = useLive();
  const { view, error } = live;
  const [place, setPlace] = useState<Place>();
  const prefs = place?.settings;
  const [notify, setNotify] = useState<NotifySettings>();
  const quiet = !!notify && notify.quiet !== 'off';
  const [seen, setSeen] = useState<string[]>(() => (localStorage.islandSeen ?? '').split('\n'));
  // Who needs the user keeps the line. What has only happened gets it for a moment.
  const waiting = view?.tasks.filter((t) => waits(t) && !seen.includes(mark(t))) ?? [];
  const ended = (t?: Task) => (t?.state === 'finished' || t?.state === 'stalled') && t;
  const notice = useNews(view, ({ task }) => ended(task), prefs?.noticeSeconds ?? 5);
  const warning = useNews(view, ({ quota }) => quota, 8);
  const about = warning ? undefined : waiting[0] ?? (notice || undefined);
  const [over, setOver] = useState(false);
  const [pinned, setPinned] = useState(() => localStorage.islandPinned === 'on');
  const open = over || pinned;
  const idle = !over && !about && !warning && !view?.tasks.some((t) => t.state === 'running');
  const [away, setAway] = useState(false);
  const { shell, strip, card } = useShape(open, place);
  const held = useRef(false);
  const timer = useRef(0);
  /** What the line was about when the card took its place. */
  const aimed = useRef<{ at: number; key?: string }>({ at: 0 });
  useEffect(() => {
    function syncPin(e: StorageEvent) {
      if (e.key === 'islandPinned') setPinned(e.newValue === 'on');
    }
    window.addEventListener('storage', syncPin);
    return () => window.removeEventListener('storage', syncPin);
  }, []);
  useEffect(() => {
    if (!held.current) void invoke<Place>('island_place', { idle }).then(setPlace);
  }, [live, idle]);
  useEffect(() => {
    const read = () => void invoke<NotifySettings>('notify_settings').then(setNotify).catch(() => {});
    read();
    window.addEventListener('notify-changed', read);
    return () => window.removeEventListener('notify-changed', read);
  }, []);
  useEffect(() => {
    // There is nothing to do about a failure but to know of it.
    if (open) see((t) => t.state === 'failed');
  }, [open, view]);

  /** These no longer need the line. */
  function see(which: (task: Task) => boolean) {
    const tasks = view?.tasks.filter((t) => which(t) || seen.includes(mark(t))) ?? [];
    const next = tasks.map(mark);
    if (next.every((m) => seen.includes(m))) return;
    localStorage.islandSeen = next.join('\n');
    setSeen(next);
  }
  /** To the window of a session, or else to what is known about it. */
  function go(key: string) {
    see((t) => keyOf(t) === key);
    setOver(false);
    invoke('jump', { key, details: true }).catch(() => invoke('island_open'));
  }
  /** Passing over it does nothing. Resting on it does. */
  function aim(to: boolean, wait: number) {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      if (to && !open) aimed.current = { at: Date.now(), key: strip.current!.dataset.key };
      setOver(to);
    }, wait);
  }
  async function press(e: PointerEvent) {
    const target = e.target as Element;
    if (e.button || target.closest('button')) return;
    // The card opens under a pointer that was about to click on the line.
    const { top, bottom } = strip.current!.getBoundingClientRect();
    const early = Date.now() - aimed.current.at < 1000 && e.clientY >= top && e.clientY < bottom;
    const key = early ? aimed.current.key : target.closest<HTMLElement>('[data-key]')?.dataset.key;
    held.current = true;
    clearTimeout(timer.current);
    const docked = new Channel<boolean>((docked) => setPlace((p) => p && { ...p, docked }));
    const { moved, flips } = await invoke<{ moved: boolean; flips: boolean }>('island_drag', {
      width: strip.current!.offsetWidth, docked,
    }).finally(() => { held.current = false; });
    if (!moved && key) return go(key);
    if (!moved) void invoke('island_open');
    if (flips) {
      // The window moves at once and the page a moment later. Nobody has to see that.
      setAway(true);
      await new Promise((painted) => requestAnimationFrame(() => requestAnimationFrame(painted)));
      setTimeout(() => setAway(false), 60);
    }
    setPlace(await invoke<Place>('island_place', { idle }));
    // Nobody listened for the pointer leaving while the button was down.
    setOver(shell.current!.matches(':hover'));
  }
  function pin() {
    localStorage.islandPinned = pinned ? 'off' : 'on';
    setPinned(!pinned);
  }
  return (
    <div
      id="island"
      data-size={prefs?.size}
      style={{ backgroundColor: 'rgb(0 0 0 / ' + (prefs?.opacity ?? 100) + '%)' }}
      ref={shell}
      data-away={away || undefined}
      onPointerEnter={() => aim(true, 200)}
      onPointerLeave={() => { if (!held.current) aim(false, 250); }}
      onPointerDown={press}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div id="strip" ref={strip} data-key={about && keyOf(about)}>
        <Line view={view} error={error} warning={warning} about={about} more={waiting.length - 1} />
      </div>
      <div id="card" ref={card}>
        <div id="tools">
          {notify?.enabled && (
            <button aria-label="免打扰" aria-pressed={quiet}
              title={!quiet ? '免打扰 1 小时，期间不弹通知'
                : '关闭免打扰' + (notify.until ? `，${moment(notify.until, new Date().toISOString())} 自动关闭` : '')}
              onClick={() => invoke('notify_settings', { edit: { quiet: quiet ? 'off' : 'hour' } }).catch(() => {})}>
              <Icon id="moon" />
            </button>
          )}
          <button aria-label="固定展开" aria-pressed={pinned} title={pinned ? '取消固定' : '固定展开'} onClick={pin}>
            <Icon id="pin" />
          </button>
          <button aria-label="隐藏灵动岛" title="隐藏灵动岛，可从托盘菜单恢复" onClick={() => invoke('island_hide')}>
            <Icon id="xmark" />
          </button>
        </div>
        <Card view={view} />
      </div>
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<Island />);
