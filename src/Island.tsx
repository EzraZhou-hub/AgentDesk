import './fd/icons.js';
import './island.css';
import { type PointerEvent, type ReactNode, useEffect, useLayoutEffect, useReducer, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Icon } from './Charts';
import { Bar, Remains, followed, several, useLive } from './Live';
import { pass, stuck, useHandover } from './handover';
import { type Alert, type Away, type LiveView, type Step, type Task, type Tool, effortLabel, leaf, shortNames } from './model';
import { details, historical, level, moment, percentLeft, quotaOf, resetAt, windowName } from './quota';
import { brief, doing, elapsed, gone, halt, keyOf, label, outcome, progress, waits } from './sessions';
import type { IslandSettings, NotifySettings } from './Settings';

/** Size of the window, as in island.rs. */
const WIDTH = 800;
const HEIGHT = 600;
/** Sessions that the card has room for. */
const ROOM = 5;
/** Seconds that a summary stays up when nobody points at it. */
const STAY = 12;

type Place = {
  docked: boolean; up: boolean; left: number; right: number; room: number; visible: boolean; settings: IslandSettings;
};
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

/** Fit the island around its line or its card. */
function useShape(open: boolean, place?: Place) {
  const shell = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const cut = useRef<{ goal: string; now: Rect; done: Promise<unknown>; timer: number }>(undefined);
  // Parts of them can change by themselves.
  const [, measure] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const watch = new ResizeObserver(measure);
    watch.observe(strip.current!);
    watch.observe(card.current!);
    return () => watch.disconnect();
  }, []);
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
  view?: LiveView | null; error: string; warning?: Alert['quota']; about?: Task; more: number;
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
    const at = view && resetAt(warning, view.now, true);
    return (
      <>
        <i className="dot" data-level={level(left)} />
        <span>{both && shortNames[warning.tool] + ' '}{windowName(warning.minutes)}额度只剩</span>
        <b data-level={level(left)}>{percentLeft(left)}</b>
        {at && <span className="dim">{at} 重置</span>}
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
      </>
    );
  }
  const [task] = busy;
  const [first] = task.models;
  const at = progress(task);
  return (
    <>
      <i className="dot" data-state="running" />
      {name(task)}
      {at && <span>{at.count}</span>}
      <b>{short(first.turn?.total)}</b>
      <span className="dim">{since(first.since)}</span>
      {busy.length > 1 && <span className="badge">+{busy.length - 1}</span>}
      {at && <span className="edge" style={{ width: 100 * at.share + '%' }} />}
    </>
  );
}

/** The head of what takes the place of the sessions. */
function Title({ back, title, children }: { back: () => void; title: string; children: ReactNode }) {
  return (
    <div className="title">
      <button aria-label="返回会话列表" title="返回会话列表" onClick={back}><Icon id="chevron-left" /></button>
      <b>{title}</b>
      <span className="dim">{children}</span>
    </div>
  );
}

const named = (steps: Step[]) => steps.map((step) => step.text).filter(Boolean).join('、');

/** What another app has to know to go on with a session. */
function Handover({ task, closed, back }: { task: Task; closed: Tool[]; back: () => void }) {
  const { parcel, note, to, ready, warning, hint, fill, copy } = useHandover(task, closed);
  const { goal, steps, said, files } = parcel ?? { goal: null, steps: [], said: null, files: [] };
  const rows = [
    ['目标', goal],
    ['已做', named(steps.filter((step) => step.stage === 'done'))],
    ['还剩', named(steps.filter((step) => step.stage !== 'done'))],
    // Without a list its last words tell the most.
    ['最后说', !steps.length && said],
    ['改过', files.slice(0, 2).map(leaf).join('、') + (files.length > 2 ? ` 等 ${files.length} 个文件` : '')],
  ].filter(([, words]) => words);
  return (
    <div className="over">
      <Title back={back} title={`把 ${leaf(task.project)} 交给 ${to}`}>来自 {shortNames[task.tool]}</Title>
      {(!note || parcel) && (
        <dl>
          {rows.map(([title, words]) => <div key={title as string}><dt>{title}</dt><dd>{words}</dd></div>)}
          {!rows.length && <div className="dim">{parcel ? '日志里没有找到你说过的话。' : '正在整理…'}</div>}
        </dl>
      )}
      <div className="send">
        {parcel?.app !== false && (
          <button className="primary" aria-describedby="hint" disabled={!ready} onClick={fill}>填到 {to}</button>
        )}
        <button disabled={!ready} onClick={copy}>复制</button>
      </div>
      {(note || warning) && (
        <p role="status" data-failed={note?.failed} data-warning={!note || undefined}>{note?.words ?? warning}</p>
      )}
      {hint && <p id="hint" role="status">{hint}</p>}
    </div>
  );
}

/** What happened while nobody was there. */
function Summary({ view, away, back, hand }: {
  view: LiveView; away: Away; back: () => void; hand: (task: Task) => void;
}) {
  return (
    <div className="past">
      <Title back={back} title={gone(away)}>用了 <b>{short(away.used.total)}</b></Title>
      {away.tasks.slice(0, ROOM).map((task) => {
        const { done, words, more } = outcome(task, view.now);
        return (
          <section key={keyOf(task)} data-key={keyOf(task)}>
            <div className="space">
              <span className="lead">{done ? <Icon id="checkmark" /> : <i className="dot" data-state={task.state} />}</span>
              <b>{leaf(task.project)}</b>
              <span className="dim">{[several(view) && shortNames[task.tool], task.name].filter(Boolean).join(' · ')}</span>
              <span className={done ? undefined : 'doing'} data-state={done ? undefined : task.state}>{words}</span>
            </div>
            <div className="space dim">
              <span>{more}</span>
              {several(view) && stuck(task) && <button onClick={() => hand(task)} {...pass(task, view.closed)} />}
              <span>{short(task.used.total)}</span>
            </div>
          </section>
        );
      })}
      {away.tasks.length > ROOM && <div className="dim">还有 {away.tasks.length - ROOM} 个会话</div>}
    </div>
  );
}

function Card({ view, look, hand }: { view?: LiveView | null; look: () => void; hand: (task: Task) => void }) {
  const tasks = view?.tasks ?? [];
  const both = !!view && several(view);
  return (
    <>
      <div className="summary">{view ? doing(tasks) : '还没有读到日志'}</div>
      {!!tasks.length && <div className="row head"><span /><span>本轮</span><span>缓存</span><span>上下文</span></div>}
      {/* What helpers use is in the main window. */}
      {tasks.slice(0, ROOM).map((task) => {
        const [m] = task.models;
        const at = progress(task);
        const left = at && !at.over ? at : undefined;
        const passes = both && stuck(task);
        return (
          <section key={keyOf(task)} data-key={keyOf(task)} data-state={task.state}>
            <div className="space">
              <i className="dot" data-state={task.state} />
              <b>{leaf(task.project)}</b>
              <span className="dim">{both && shortNames[task.tool] + ' · '}{label(task, view!.now)}</span>
              <span className="doing" data-state={task.state}>{brief(task, view!.now)}</span>
            </div>
            {(left || passes) && (
              <div className="progress">
                {left && <Bar steps={task.steps} />}
                <div className="space">
                  <span>{[left?.words, left?.text, halt(task, view!.now)].filter(Boolean).join(' · ') || '本轮没有做完'}</span>
                  {passes && <button onClick={() => hand(task)} {...pass(task, view.closed)} />}
                </div>
              </div>
            )}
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
      {view?.away && (
        <button className="way" onClick={look}>
          <span>{gone(view.away)}，用了 {short(view.away.used.total)}</span><Icon id="chevron-right" />
        </button>
      )}
      {view && (
        <footer>
          <span>今日 <b>{short(view.today.total)}</b></span>
          <span>近 5 分钟 <b>{short(view.recent.total)}</b></span>
        </footer>
      )}
      {view && (
        <div className="quotas">
          {followed(view).map((tool) => {
            const quota = quotaOf(view, tool);
            return quota && (
              <div className="quota" key={tool} data-tool={tool} title={details(quota, view.now).join('\n')}>
                <span>{both && shortNames[tool] + ' '}额度剩余</span>
                <Remains quota={quota} now={view.now} />
              </div>
            );
          })}
        </div>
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
  const recent = useNews(view, ({ quota }) => quota, 8);
  const current = recent && view && quotaOf(view, recent.tool);
  const warning = current && !historical(current) &&
    current.windows.some((w) => w.minutes === recent?.minutes && w.left === recent.left) ? recent : undefined;
  const about = warning ? undefined : waiting[0] ?? (notice || undefined);
  const [over, setOver] = useState(false);
  const [pinned, setPinned] = useState(() => localStorage.islandPinned === 'on');
  // Whoever has been away gets the summary once, without asking for it.
  const past = view?.away;
  const [told, setTold] = useState<string>(localStorage.islandAway);
  const back = !!past && past.to !== told && !!notify;
  const pop = back && !quiet;
  /** What the card shows in place of the sessions: a session to hand over, or the summary. */
  const [panel, setPanel] = useState<'away' | Task>();
  // There is nothing to sum up any more after a while. A session is as it was last seen.
  const latest = (old: Task) => [...view?.tasks ?? [], ...past?.tasks ?? []].find((t) => keyOf(t) === keyOf(old)) ?? old;
  const shown = panel === 'away' ? past && panel : panel && latest(panel);
  const open = over || pinned || pop;
  const idle = !over && !about && !warning && !pop && !view?.tasks.some((t) => t.state === 'running');
  const [away, setAway] = useState(false);
  const { shell, strip, card } = useShape(open, place);
  const held = useRef(false);
  const timer = useRef(0);
  /** Where the card was before a click changed it, which can leave the pointer outside. */
  const before = useRef<DOMRect>(undefined);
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
    if (over || pinned) see((t) => t.state === 'failed');
  }, [over, pinned, view]);
  useEffect(() => {
    if (pop) setPanel('away');
    else if (back) tell();
  }, [pop, back, past?.to]);
  useEffect(() => {
    // The time only runs while somebody could see it.
    if (!pop || over || !place?.visible) return;
    const timer = setTimeout(tell, STAY * 1000);
    return () => clearTimeout(timer);
  }, [pop, over, place?.visible, past?.to]);
  useEffect(() => {
    if (open) return;
    // The next time it opens as usual. Until then it still has to fade out.
    const timer = setTimeout(() => setPanel(undefined), 340);
    return () => clearTimeout(timer);
  }, [open]);
  useEffect(() => {
    const timer = setTimeout(() => {
      if (shell.current!.matches(':hover')) before.current = undefined;
    }, 500);
    return () => clearTimeout(timer);
  }, [panel]);

  /** The summary does not come up again by itself. */
  function tell() {
    if (!back) return;
    localStorage.islandAway = past.to;
    setTold(past.to);
    if (pinned) setPanel(undefined);
  }

  /** Asked for with a click. */
  function show(next?: 'away' | Task) {
    tell();
    before.current = shell.current!.getBoundingClientRect();
    setOver(true);
    setPanel(next);
  }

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
    tell();
    setOver(false);
    invoke('jump', { key, details: true }).catch(() => invoke('island_open'));
  }
  /** Passing over it does nothing. Resting on it does. */
  function aim(to: boolean, wait: number) {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      if (to && !open) aimed.current = { at: Date.now(), key: strip.current!.dataset.key };
      if (!to) tell();
      setOver(to);
    }, wait);
  }
  function leave({ clientX: x, clientY: y }: PointerEvent) {
    const { left = 0, right = 0, top = 0, bottom = 0 } = before.current ?? {};
    // Whoever has not moved away still needs a moment to get back to it.
    const shrunk = x >= left && x < right && y >= top && y < bottom;
    if (!held.current) aim(false, shrunk ? 6000 : 250);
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
      onPointerEnter={() => { before.current = undefined; aim(true, 200); }}
      onPointerLeave={leave}
      onPointerDown={press}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div id="strip" ref={strip} data-key={about && keyOf(about)}>
        <Line view={view} error={error} warning={warning} about={about} more={waiting.length - 1} />
      </div>
      <div id="card" ref={card} style={{ maxHeight: Math.min(HEIGHT, place?.room ?? HEIGHT) - 8 }}>
        {!shown && <div id="tools">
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
        </div>}
        {shown === 'away' ? <Summary view={view!} away={past!} back={() => show()} hand={show} />
          : shown ? <Handover key={keyOf(shown)} task={shown} closed={view?.closed ?? []} back={() => show()} />
          : <Card view={view} look={() => show('away')} hand={show} />}
      </div>
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<Island />);
