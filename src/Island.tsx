import './fd/icons.js';
import './island.css';
import { type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Icon } from './Charts';
import { activity, elapsed, useLive } from './Live';
import { type LiveView, type Quota, effortLabel, leaf } from './model';
import { level, levels, moment, percentLeft, tightest, windowName } from './quota';
import type { IslandSettings } from './Settings';

/** Size of the window, as in island.rs. */
const WIDTH = 800;
const HEIGHT = 420;

type Place = { docked: boolean; up: boolean; left: number; right: number; settings: IslandSettings };
type Rect = [x: number, y: number, width: number, height: number];
type Notice = { name: string; total?: number; ms: number; at: number };
type Warning = { name: string; left: number; resets: string; at: number };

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

/** A turn of a minute or more is worth a word when it ends. */
function useNotice(seconds: number, view?: LiveView | null) {
  const running = useRef(new Map<string, string>());
  const [notice, setNotice] = useState<Notice>();
  useEffect(() => {
    const next = new Map<string, string>();
    for (const { project, models } of view?.workspaces ?? []) {
      models.forEach((m, i) => {
        const key = JSON.stringify([project, m.model, m.reasoning_effort]);
        // Only what the line was showing. Helpers end along with it.
        if (!i && m.state === 'running') next.set(key, m.since);
        const start = running.current.get(key);
        const ms = start ? Date.parse(m.since) - Date.parse(start) : 0;
        if (seconds && m.state === 'idle' && ms >= 60000) {
          setNotice({ name: leaf(project), total: m.turn?.total, ms, at: Date.now() });
        }
      });
    }
    running.current = next;
  }, [view, seconds]);
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(undefined), notice.at + seconds * 1000 - Date.now());
    return () => clearTimeout(timer);
  }, [notice, seconds]);
  return notice;
}

/** Speak up once when a window drops to yellow or red. */
function useWarning(view?: LiveView | null) {
  const ranks = useRef<Map<number, number>>(undefined);
  const [warning, setWarning] = useState<Warning>();
  useEffect(() => {
    if (!view) return;
    // What was low before the island came up is old news. The color says it.
    const known = ranks.current;
    ranks.current = new Map(known);
    const worse = (view.quota?.windows ?? []).filter(({ minutes, left }) => {
      const rank = left == null ? 0 : levels.indexOf(level(left));
      ranks.current!.set(minutes, rank);
      return known && rank > (known.get(minutes) ?? 0);
    });
    const first = tightest(worse);
    if (first) setWarning({ name: windowName(first.minutes), left: first.left, resets: first.resets, at: Date.now() });
  }, [view]);
  useEffect(() => {
    if (!warning) return;
    const timer = setTimeout(() => setWarning(undefined), warning.at + 8000 - Date.now());
    return () => clearTimeout(timer);
  }, [warning]);
  return warning;
}

/** The tightest window, small, at the end of the line. */
function Gauge({ quota }: { quota?: Quota | null }) {
  const w = tightest(quota?.windows ?? []);
  if (!w) return null;
  return (
    <span className="gauge" data-level={level(w.left)} data-stale={quota!.stale || undefined}
      title={windowName(w.minutes) + '额度剩余'}>
      额度 {percentLeft(w.left)}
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

function Line({ view, error, notice, warning }: {
  view?: LiveView | null; error: string; notice?: Notice; warning?: Warning;
}) {
  if (warning) {
    return (
      <>
        <i className="dot" data-level={level(warning.left)} />
        <span className="name">{warning.name}额度只剩</span>
        <b className="gauge" data-level={level(warning.left)}>{percentLeft(warning.left)}</b>
        <span className="dim">{moment(warning.resets, view?.now ?? warning.resets)} 重置</span>
      </>
    );
  }
  if (notice) {
    return (
      <>
        <Icon id="checkmark" />
        <span className="name">{notice.name}</span>
        <span className="dim">本轮</span>
        <b>{short(notice.total)}</b>
        <span className="dim">用时</span>
        <span>{elapsed(notice.ms)}</span>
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
  const busy = view.workspaces.filter((w) => w.state === 'running');
  if (!busy.length) {
    return (
      <>
        <span className="dim">今日</span>
        <b>{short(view.today.total)}</b>
        <Gauge quota={view.quota} />
      </>
    );
  }
  const [{ project, models: [first] }] = busy;
  return (
    <>
      <i className="dot" data-state="running" />
      <span className="name">{leaf(project)}</span>
      <b>{short(first.turn?.total)}</b>
      <span className="dim">{since(first.since)}</span>
      {busy.length > 1 && <span className="badge">+{busy.length - 1}</span>}
      <Gauge quota={view.quota} />
    </>
  );
}

function Card({ view }: { view?: LiveView | null }) {
  const spaces = view?.workspaces ?? [];
  return (
    <>
      {!spaces.length && (
        <div className="space dim"><span>{view ? '近 30 分钟没有调用' : '还没有读到日志'}</span></div>
      )}
      {spaces.slice(0, 3).map(({ project, state, models }, i) => (
        <section key={project ?? ''} data-state={state}>
          <div className="space">
            <i className="dot" data-state={state} />
            <b>{leaf(project)}</b>
            <span className="dim">{state === 'running' ? since(models[0].since) : activity(models[0], view!.now)}</span>
          </div>
          {!i && <div className="row head"><span /><span>本轮</span><span>缓存</span><span>上下文</span></div>}
          {models.map((m) => (
            <div className="row" key={JSON.stringify([m.model, m.reasoning_effort])} data-state={m.state}>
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
          ))}
        </section>
      ))}
      {spaces.length > 3 && <div className="row dim"><span>还有 {spaces.length - 3} 个空间</span></div>}
      {!!view?.quota?.windows.length && (
        <div className="quota" data-stale={view.quota.stale || undefined}>
          {view.quota.windows.map(({ minutes, left, resets }) => (
            <div className="limit" key={minutes} data-level={left == null ? 'gone' : level(left)}>
              <span>{windowName(minutes)}额度</span>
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
  const notice = useNotice(prefs?.noticeSeconds ?? 5, view);
  const warning = useWarning(view);
  const idle = !notice && !warning && !view?.workspaces.some((w) => w.state === 'running');
  const [over, setOver] = useState(false);
  const [pinned, setPinned] = useState(() => localStorage.islandPinned === 'on');
  const [away, setAway] = useState(false);
  const { shell, strip, card } = useShape(over || pinned, place);
  const held = useRef(false);
  const timer = useRef(0);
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

  /** Passing over it does nothing. Resting on it does. */
  function aim(to: boolean, wait: number) {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOver(to), wait);
  }
  async function press(e: PointerEvent) {
    if (e.button || (e.target as Element).closest('button')) return;
    held.current = true;
    clearTimeout(timer.current);
    const docked = new Channel<boolean>((docked) => setPlace((p) => p && { ...p, docked }));
    const { moved, flips } = await invoke<{ moved: boolean; flips: boolean }>('island_drag', {
      width: strip.current!.offsetWidth, docked,
    }).finally(() => { held.current = false; });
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
      <div id="strip" ref={strip}><Line view={view} error={error} notice={notice} warning={warning} /></div>
      <div id="card" ref={card}>
        <div id="tools">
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
