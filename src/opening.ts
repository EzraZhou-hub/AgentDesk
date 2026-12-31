/** The animation of a start. It covers the time until the first page is complete. */
import { invoke } from '@tauri-apps/api/core';

/** In milliseconds: how long the robot stays at least, so that its pulse is seen once, and at most. */
const least = 720;
const most = 2500;
const out = 'cubic-bezier(.23, 1, .32, 1)';
const push = 'cubic-bezier(.32, .72, 0, 1)';
const pop = 'linear(0, .02, .073, .15, .242, .342, .444, .544, .639, .726, .804, .872, .929, .975, 1.012, 1.04, 1.052, 1.05, 1.035, 1.018, 1.006, 1)';
/** The line on the forehead in agentdesk.png. */
const line = 'M91 76.5H107L111.5 71L119 90.5L132 57.5L140 78L144 76.5H161';

/** Tell it that everything on the first page is there. */
export let loaded: () => void;
const complete = new Promise<void>((resolve) => { loaded = resolve; });
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Play it if the app was just started and is to be seen. */
export async function open() {
  const root = document.documentElement;
  const dark = localStorage.theme === 'dark'
    || (localStorage.theme !== 'light' && matchMedia('(prefers-color-scheme: dark)').matches);
  root.dataset.fdTheme = dark ? 'dark' : 'light';
  const robot = document.createElement('div');
  robot.className = 'robot';
  robot.setAttribute('aria-hidden', 'true');
  robot.innerHTML = `<div><img src="/agentdesk.png" alt=""><svg viewBox="0 0 256 256">
    <path d="${line}" pathLength="1" stroke="#5ad7ff" stroke-width="13" style="filter: blur(5px)" />
    <path d="${line}" pathLength="1" stroke="#e9fbff" stroke-width="5" /></svg></div>`;
  const running: Animation[] = [];
  function run(element: Element, frames: PropertyIndexedKeyframes, duration: number, delay = 0, easing = 'linear') {
    const animation = element.animate(frames, { duration, delay, easing, fill: 'forwards' });
    running.push(animation);
    return animation.finished;
  }
  try {
    await robot.querySelector('img')!.decode().catch(() => {});
    if (!await invoke<boolean>('opening', { dark })) return;
    document.body.append(robot);
    const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const [body, pulse] = [robot.firstElementChild!, robot.querySelector('svg')!];
    run(robot, { opacity: [0, 1] }, 160, 40);
    if (!calm) run(body, { transform: ['scale(.8)', 'scale(1)'] }, 420, 40, pop);
    let waiting = true;
    async function beat() {
      for (await sleep(260); waiting; await sleep(900)) {
        run(pulse, { opacity: [0, 1, 1, 0], offset: [0, .12, .8, 1] }, 460);
        for (const path of pulse.children) {
          run(path, { strokeDasharray: ['.01 2', '.45 2', '.01 2'], strokeDashoffset: ['0', '-.3', '-1'] },
            460, 0, 'cubic-bezier(.45, 0, .55, 1)');
        }
      }
    }
    if (!calm) void beat();
    await Promise.race([Promise.all([complete, sleep(least)]), sleep(most)]);
    waiting = false;
    root.dataset.opening = 'done';

    const layout = document.querySelector('.layout')!;
    const [logo, name] = document.querySelectorAll('.brand > *');
    if (calm) {
      run(logo, { opacity: [0, 1] }, 200);
      run(name, { opacity: [0, 1] }, 200);
      run(robot, { opacity: [1, 0] }, 200);
      await run(layout, { opacity: [0, 1] }, 200);
      return;
    }
    // It lands on the logo of the side bar and becomes it.
    const from = robot.getBoundingClientRect();
    const to = logo.getBoundingClientRect();
    const flight = `translate(${to.x - from.x}px, ${to.y - from.y}px) scale(${to.width / from.width})`;
    run(layout, { opacity: [0, 1] }, 260, 60);
    run(layout, { transform: ['translateY(10px)', 'none'] }, 380, 40, out);
    // The name would be in the way before.
    run(name, { opacity: [0, 1] }, 150, 330);
    await run(robot, { transform: ['none', flight] }, 480, 0, push);
  } catch {
    // The page matters more than the way it appears.
  } finally {
    delete root.dataset.opening;
    robot.remove();
    running.forEach((animation) => animation.cancel());
  }
}
