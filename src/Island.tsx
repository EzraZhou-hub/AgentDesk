import './fd/icons.js';
import './island.css';
import { type CSSProperties, type PointerEvent, type ReactNode, useEffect, useLayoutEffect, useReducer, useRef, useState } from 'react';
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
/** Others that the line has room for. */
const OTHERS = 3;
/** Seconds that a summary stays up when nobody points at it. */
const STAY = 12;
/** Milliseconds that the pointer has to rest on the line before the card opens. */
const REST = 450;

type Place = {
  docked: boolean; up: boolean; left: number; right: number; room: number; visible: boolean; settings: IslandSettings;
};
type Rect = [x: number, y: number, width: number, height: number];
/** From the least to the most: a line, a few words that it says by itself, everything. */
type Look = 'strip' | 'notice' | 'card';
/** How long each of them takes to get into shape, in milliseconds, as in island.css. */
const TIME = { strip: 400, notice: 670, card: 480 };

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
/** How long its last turn was. */
const took = (task: Task) => elapsed(Date.parse(task.since) - Date.parse(task.started ?? task.since));
/** One state of one session, which the user has seen or not. */
const mark = (task: Task) => [keyOf(task), task.state, task.since].join('|');
/** The session that a part of the island leads to. */
const keyAt = (part: Element | null) => part?.closest<HTMLElement>('[data-key]')?.dataset.key;

/** Hear of everything that happens from now on, once. */
function useAlerts(view: LiveView | null | undefined, hear: (alerts: Alert[]) => void) {
  const last = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (!view) return;
    // What came before the page did is old.
    const since = Date.parse(last.current ?? view.now);
    last.current = view.now;
    const alerts = view.alerts.filter((alert) => Date.parse(alert.at) > since);
    if (alerts.length) hear(alerts);
  }, [view]);
}

/** Something that is over after some seconds. They do not run out while somebody is pointing at it. */
function useMoment<T>(kept?: T) {
  const [now, setNow] = useState<{ what: T; until: number }>();
  const stays = now && now.what === kept;
  useEffect(() => {
    if (!now || stays) return;
    const timer = setTimeout(() => setNow(undefined), Math.max(600, now.until - Date.now()));
    return () => clearTimeout(timer);
  }, [now, stays]);
  const set = (what?: T, seconds = 0) =>
    setNow(what === undefined ? undefined : { what, until: Date.now() + seconds * 1000 });
  return [now?.what, set] as const;
}

/** Fit the island around what it shows. */
function useShape(look: Look, near: boolean, place?: Place) {
  const shell = useRef<HTMLDivElement>(null);
  const rim = useRef<HTMLDivElement>(null);
  const fill = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const notice = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const cut = useRef<{ goal: string; now: Rect; done: Promise<unknown>; timer: number }>(undefined);
  // Parts of them can change by themselves.
  const [, measure] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const watch = new ResizeObserver(measure);
    for (const part of [strip, notice, card]) watch.observe(part.current!);
    return () => watch.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (!place) return;
    const parts = { strip: strip.current!, notice: notice.current!, card: card.current! };
    /** Between two pixels of the screen, edges and words would be blurred. */
    const whole = (n: number, round = Math.round) => round(n * devicePixelRatio) / devicePixelRatio;
    const px = (...lengths: number[]) => lengths.map((n) => n + 'px').join(' ');
    const fit = (name: Look, wider = 0, higher = 0): Rect => {
      const { offsetWidth, offsetHeight } = parts[name];
      // Both halves are whole, so that the middle is the same for all of them.
      const [w, h] = [2 * whole(offsetWidth / 2, Math.ceil) + wider, whole(offsetHeight, Math.ceil) + higher];
      const gap = name === 'strip' ? 0 : 8;
      // Next to a side of the screen it moves over instead of hanging out.
      const x = Math.min(Math.max(WIDTH / 2 - w / 2, WIDTH / 2 - place.left + gap), WIDTH / 2 + place.right - gap - w);
      return [whole(x), place.up ? HEIGHT - h : 0, w, h];
    };
    // Each of them has a place of its own and keeps it. Only the edges around them move.
    for (const name of ['strip', 'notice', 'card'] as const) parts[name].style.left = px(fit(name)[0]);
    // The line swells a little under the pointer, long before the card opens.
    const goal = near && look === 'strip' ? fit(look, 2 * whole(5), 2 * whole(2)) : fit(look);
    const [x, y, w, h] = goal;
    const old = cut.current;
    // Clicks only reach this part of the window, and nothing is drawn outside
    // it. So it grows before the island does, and shrinks after it.
    if (old?.goal !== goal + '@' + devicePixelRatio) {
      const [a, b] = [old?.now ?? goal, goal];
      // The one that bounces goes a little too far at first.
      const more = look === 'notice' ? 24 : 0;
      const [left, top] = [Math.min(a[0], b[0] - more), Math.min(a[1], b[1] - more)];
      const now: Rect = [left, top,
        Math.max(a[0] + a[2], b[0] + b[2] + more) - left, Math.max(a[1] + a[3], b[1] + b[3] + more) - top];
      const set = (rect: Rect) => invoke('island_shape', { rect }).catch(() => {});
      const next = { goal: goal + '@' + devicePixelRatio, now, done: set(now), timer: 0 };
      next.timer = window.setTimeout(() => {
        next.now = goal;
        void set(goal);
      }, TIME[look] + 40);
      clearTimeout(old?.timer);
      cut.current = next;
    }
    void cut.current!.done.then(() => {
      const { classList, style } = shell.current!;
      classList.toggle('open', look === 'card');
      classList.toggle('notice', look === 'notice');
      classList.toggle('near', near);
      classList.toggle('up', place.up);
      style.setProperty('--swell', px(whole(2)));
      // The edge of the screen is its upper edge while it is held there.
      const free = place.docked ? 0 : 1;
      const round = look === 'notice' ? 26 : 20;
      const corners = (by = 0) => px(...[free * round, free * round, round, round].map((r) => Math.max(0, r - by)));
      const outline = (by = 0) =>
        `inset(${px(y + free * by, WIDTH - x - w + by, HEIGHT - y - h + by, x + by)} round ${corners(by)})`;
      Object.assign(style, { left: px(x), top: px(y), width: px(w), height: px(h), borderRadius: corners(), visibility: 'visible' });
      rim.current!.style.clipPath = outline();
      for (const part of [fill, stage]) part.current!.style.clipPath = outline(whole(1, Math.floor));
    });
  });
  return { shell, rim, fill, stage, strip, notice, card };
}

function Line({ view, error, warning, task }: {
  view?: LiveView | null; error: string; warning?: Alert['quota']; task?: Task;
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
  if (!task && (error || !view)) {
    return (
      <>
        <i className="dot" />
        <span className="dim">{error ? '读不到日志，正在重试' : '等待日志'}</span>
      </>
    );
  }
  if (!task) {
    return (
      <>
        <img src="/agentdesk.png" width="16" height="16" alt="" draggable={false} />
        <span className="dim">今日</span>
        <b>{short(view!.today.total)}</b>
      </>
    );
  }
  const [first] = task.models;
  if (task.state === 'finished') {
    return (
      <>
        <Icon id="checkmark" />
        {name(task)}
        <span className="dim">本轮</span>
        <b>{short(first.turn?.total)}</b>
        <span className="dim">用时</span>
        <span>{took(task)}</span>
      </>
    );
  }
  if (task.state !== 'running') {
    return (
      <>
        <i className="dot" data-state={task.state} />
        {name(task)}
        <span className="doing" data-state={task.state}>{brief(task, view!.now)}</span>
      </>
    );
  }
  const at = progress(task);
  return (
    <>
      {/* It beats once with every answer. */}
      <i key={first.turn?.total} className="dot beat" data-state="running" />
      {name(task)}
      {at && <span>{at.count}</span>}
      <b>{short(first.turn?.total)}</b>
      <span className="dim">{since(first.since)}</span>
    </>
  );
}

/** Another session at the end of the line: how far it is, around its letter, or what has become of it. */
function Other({ task }: { task: Task }) {
  const at = progress(task);
  return (
    <span className="other" data-key={keyOf(task)} data-state={task.state}>
      {task.state === 'finished' ? <Icon id="checkmark-circle-fill" /> : task.state !== 'running' ? '!' : (
        <>
          <svg viewBox="0 0 20 20" aria-hidden="true">
            <circle cx="10" cy="10" r="8.5" />
            {at && <circle cx="10" cy="10" r="8.5" pathLength="100" strokeDasharray={100 * at.share + ' 100'} />}
          </svg>
          {[...leaf(task.project)][0].toUpperCase()}
        </>
      )}
    </span>
  );
}

/** What it says by itself, and the way there. */
function Notice({ task, view, go }: { task: Task; view: LiveView; go: () => void }) {
  const at = progress(task);
  const done = task.state === 'finished';
  const busy = view.tasks.filter((t) => t.state === 'running').length;
  const more = done ? [short(task.models[0].turn?.total), '用时 ' + took(task)]
    : [at?.words, halt(task, view.now), busy > 0 && `另有 ${busy} 个在跑`];
  return (
    <>
      <span className="sign" key={mark(task)}>
        {done ? <Icon id="checkmark-circle-fill" /> : <i className="dot beat" data-state={task.state} />}
      </span>
      <div>
        <div className="space">
          <b>{leaf(task.project)}</b>
          {done ? <span>{at?.over ? '做完了' : '这一轮结束了'}</span>
            : <span className="doing" data-state={task.state}>{brief(task, view.now)}</span>}
        </div>
        <div className="dim">{[several(view) && shortNames[task.tool], task.name, ...more].filter(Boolean).join(' · ')}</div>
      </div>
      <button onClick={go}>{waits(task) && task.state !== 'failed' ? '去处理' : '去看看'}</button>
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
  const { goal, added, steps, said, files } = parcel ?? { goal: null, added: null, steps: [], said: null, files: [] };
  const rows = [
    ['目标', goal],
    ['补充', added],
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
      <div className="summary">
        <img src="/agentdesk.png" width="20" height="20" alt="" draggable={false} />
        {view ? doing(tasks) : '还没有读到日志'}
      </div>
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
  /** What came to an end, or to a halt, since the page is there. */
  const [ended, setEnded] = useState<string[]>([]);
  // Who needs the user has the line, then who is at work, then who is done, until somebody has seen it.
  const fresh = (task: Task) => !seen.includes(mark(task));
  const wanted = (which: (task: Task) => boolean) => view?.tasks.filter(which) ?? [];
  const listed = [
    ...wanted((t) => waits(t) && fresh(t)),
    ...wanted((t) => t.state === 'running'),
    ...wanted((t) => ended.includes(mark(t)) && fresh(t)),
  ];
  const lead = listed.at(0);
  const [low, warn] = useMoment<NonNullable<Alert['quota']>>();
  const current = low && view && quotaOf(view, low.tool);
  const warning = current && !historical(current) &&
    current.windows.some((w) => w.minutes === low.minutes && w.left === low.left) ? low : undefined;
  /** The session that the line is about. */
  const about = !warning && lead && (!error || waits(lead)) ? lead : undefined;
  const subject = warning ? 'quota' : about ? keyOf(about) + about.state : error || !view ? 'error' : 'idle';
  const others = about ? listed.slice(1) : [];
  const at = about?.state === 'running' ? progress(about) : undefined;
  /** The pointer is on it, whether the card opens or not. */
  const [near, setNear] = useState(false);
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
  const idle = !over && !lead && !warning && !pop;
  /** What it says by itself. It goes on for whoever points at it. */
  const [kept, keep] = useState<string>();
  const [news, setNews] = useMoment<string>(kept);
  const notice = open ? undefined : listed.find((t) => mark(t) === news);
  /** That is still there while it fades out. */
  const last = useRef<Task>(undefined);
  if (notice) last.current = notice;
  const look: Look = open ? 'card' : notice ? 'notice' : 'strip';
  /** What it shows, and since when, for whatever was set off before. */
  const shows = useRef({ look, news, since: 0 });
  if (shows.current.look !== look || shows.current.news !== news) shows.current = { look, news, since: Date.now() };
  const [away, setAway] = useState(false);
  const { shell, rim, fill, stage, strip, notice: bubble, card } = useShape(look, near, place);
  const held = useRef(false);
  const timer = useRef(0);
  /** Where the pointer was last. */
  const spot = useRef<[x: number, y: number]>([0, 0]);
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
  useAlerts(view, (alerts) => {
    const quota = alerts.flatMap((alert) => alert.quota ?? []).at(-1);
    if (quota) warn(quota, 8);
    const news = alerts.flatMap((alert) => alert.task ?? []);
    setEnded((old) => [...old, ...news.filter((t) => !waits(t)).map(mark)].slice(-50));
    // What is over does not take the place of what waits for the user.
    const next = news.filter(waits).at(-1) ?? (notice && waits(notice) ? undefined : news.at(-1));
    if (next && !open && !quiet && prefs?.noticeSeconds) setNews(mark(next), prefs.noticeSeconds);
  });
  useEffect(() => {
    if (open) setNews();
  }, [open]);
  useEffect(() => {
    // There is nothing to do about what is over but to know of it.
    if (over || pinned) see((t) => t.state === 'failed' || !waits(t) && t.state !== 'running');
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
    clearTimeout(timer.current);
    see((t) => keyOf(t) === key);
    tell();
    setOver(false);
    invoke('jump', { key, details: true }).catch(() => invoke('island_open'));
  }
  /** Passing over it does nothing. Resting on it does. */
  function aim(to: boolean, wait: number) {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      const { look } = shows.current;
      // What it says by itself stays under the pointer. After that the next movement counts.
      if (to && look === 'notice') {
        timer.current = 0;
        return;
      }
      if (to && look === 'strip') aimed.current = { at: Date.now(), key: keyAt(document.elementFromPoint(...spot.current)) };
      if (!to) tell();
      setOver(to);
    }, wait);
  }
  /** A click right after it has come up was meant for what was there before. */
  const hasty = () => shows.current.look === 'notice' && Date.now() - shows.current.since < 500;
  function enter({ clientX, clientY }: PointerEvent) {
    before.current = undefined;
    spot.current = [clientX, clientY];
    setNear(true);
    aim(true, open ? 100 : REST);
  }
  function move({ clientX, clientY }: PointerEvent) {
    const [x, y] = spot.current;
    // It can also come up under a pointer that somebody has left there.
    if (x === clientX && y === clientY) return;
    spot.current = [clientX, clientY];
    if (notice) keep(news);
    else if (!timer.current) aim(true, REST);
  }
  function leave({ clientX: x, clientY: y }: PointerEvent) {
    setNear(false);
    keep(undefined);
    const { left = 0, right = 0, top = 0, bottom = 0 } = before.current ?? {};
    // Whoever has not moved away still needs a moment to get back to it.
    const shrunk = x >= left && x < right && y >= top && y < bottom;
    if (!held.current) aim(false, shrunk ? 6000 : 250);
  }
  async function press(e: PointerEvent) {
    const target = e.target as Element;
    if (e.button || target.closest('button') || hasty()) return;
    // The card opens under a pointer that was about to click on the line.
    const { top, bottom } = strip.current!.getBoundingClientRect();
    const early = Date.now() - aimed.current.at < 1000 && e.clientY >= top && e.clientY < bottom;
    const key = early ? aimed.current.key : keyAt(target);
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
    const on = shell.current!.matches(':hover');
    setNear(on);
    if (!on || shows.current.look === 'card') setOver(on);
    else if (moved) aim(true, REST);
  }
  function pin() {
    localStorage.islandPinned = pinned ? 'off' : 'on';
    setPinned(!pinned);
  }
  const solid = (prefs?.opacity ?? 100) / 100;
  return (
    <div
      id="island"
      data-size={prefs?.size}
      ref={shell}
      data-away={away || undefined}
      onPointerEnter={enter}
      onPointerMove={move}
      onPointerLeave={leave}
      onPointerDown={press}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div id="rim" ref={rim} style={{ opacity: solid, '--light': 16 / solid + '%' } as CSSProperties}>
        <div id="fill" ref={fill} />
      </div>
      <div id="stage" ref={stage}>
        <div id="strip" ref={strip} data-idle={subject === 'idle' || undefined}
          data-key={about && about.state !== 'running' ? keyOf(about) : undefined}>
          {/* It comes in anew when it is about something else. */}
          <div className="words" key={subject}>
            <Line view={view} error={error} warning={warning} task={about} />
          </div>
          {others.length > 0 && (
            <div className="others">
              {others.slice(0, OTHERS).map((t) => <Other key={keyOf(t) + t.state} task={t} />)}
              {others.length > OTHERS && <span className="badge">+{others.length - OTHERS}</span>}
            </div>
          )}
          {at && <span className="edge" style={{ width: 100 * at.share + '%' }} />}
        </div>
        <div id="notice" ref={bubble} data-key={notice && keyOf(notice)}>
          {last.current && view && (
            <Notice task={last.current} view={view} go={() => { if (!hasty()) go(keyOf(last.current!)); }} />
          )}
        </div>
        <div id="card" ref={card} style={{ maxHeight: Math.min(HEIGHT, place?.room ?? HEIGHT) - 8 }}>
          {!shown && <div id="tools">
            {notify?.enabled && (
              <button aria-label="免打扰" aria-pressed={quiet}
                title={!quiet ? '免打扰 1 小时，期间不弹通知，灵动岛也不放大'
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
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<Island />);
