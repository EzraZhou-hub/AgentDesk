import { useEffect, useId, useRef, useState } from 'react';
import { type Day, type Group, modelEfforts, num } from './model';

interface Chart {
  setOption: (option: object) => void;
  resize: () => void;
  dispose: () => void;
}
declare global {
  interface Window {
    echarts: { init: (el: HTMLElement) => Chart };
  }
}

export function Icon({ id }: { id: string }) {
  return (
    <svg aria-hidden="true" className="fd-icon">
      <use href={'#fd-i-' + id} />
    </svg>
  );
}

export function Spark({ points }: { points: (number | null)[] }) {
  const id = useId();
  if (points.length < 2 || points.includes(null)) return null;
  const values = points as number[];
  const max = Math.max(...values, 1);
  const step = 88 / (values.length - 1);
  const d = values.map((n, i) => {
    const y = 28 - (25 * n) / max;
    if (!i) return 'M2 ' + y;
    const mid = 2 + (i - 0.5) * step;
    return 'C' + mid + ' ' + (28 - (25 * values[i - 1]) / max) + ' ' + mid + ' ' + y + ' ' + (2 + i * step) + ' ' + y;
  }).join(' ');
  return (
    <svg className="spark" viewBox="0 0 92 34" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={id} x2="0" y2="1">
          <stop stopColor="currentColor" stopOpacity=".24" />
          <stop offset="1" stopColor="currentColor" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={d + ' V34 H2 Z'} fill={'url(#' + id + ')'} />
      <path d={d} stroke="currentColor" strokeWidth="2" strokeLinecap="round" fill="none" />
    </svg>
  );
}

export function scaleLabel(x: number) {
  if (x >= 1e9) return +(x / 1e9).toFixed(2) + 'B';
  if (x >= 1e6) return +(x / 1e6).toFixed(2) + 'M';
  return x >= 1000 ? +(x / 1000).toFixed(1) + 'k' : x;
}

export function Trend({
  days, trend, selected, choose, dark,
}: {
  days: string[];
  trend: Day[];
  selected?: string;
  choose: (d: string) => void;
  dark: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [mode, setMode] = useState<'bar' | 'line'>('line');
  const line = mode === 'line' && days.length > 1;
  const byDay = new Map(trend.map((x) => [x.day, x.usage]));
  const bars = days.map((d) => byDay.get(d));
  const peak = Math.max(...bars.map((b) => b?.total ?? 0));
  const highlight = selected ? days.indexOf(selected) : bars.findIndex((b) => b?.total === peak);

  useEffect(() => {
    const node = host.current!;
    const chart = window.echarts.init(node);
    const style = getComputedStyle(node);
    const color = (token: string) => style.getPropertyValue(token).trim();
    const ink = color('--chart');
    const text = color('--fd-text-2');
    const paper = color('--fd-surface');
    const series = line ? [{
      type: 'line',
      silent: true,
      smooth: 0.24,
      smoothMonotone: 'x',
      showAllSymbol: true,
      symbol: 'circle',
      lineStyle: { width: 3, color: ink },
      areaStyle: {
        color: {
          type: 'linear', x: 0, y: 0, x2: 0, y2: 1,
          colorStops: [{ offset: 0, color: ink + '55' }, { offset: 1, color: ink + '03' }],
        },
      },
      data: bars.map((b, j) => ({
        value: b?.total ?? 0,
        symbolSize: j === highlight ? 10 : days.length > 10 ? 0 : 6,
        itemStyle: { color: j === highlight ? ink : paper, borderColor: j === highlight ? paper : ink, borderWidth: 2 },
        label: {
          show: j === highlight,
          formatter: num(b?.total),
          position: 'top', distance: 8, color: paper, backgroundColor: color('--fd-tint'),
          padding: [5, 8], borderRadius: 6, fontSize: 13, fontWeight: 600,
          align: (j + .5) / days.length < .2 ? 'left' : (j + .5) / days.length > .8 ? 'right' : 'center',
        },
      })),
    }] : (['input', 'output'] as const).map((k, i) => ({
      type: 'bar',
      stack: 'sum',
      barWidth: '50%',
      barMaxWidth: 44,
      silent: true,
      itemStyle: { color: i ? color('--chart-alt') : ink },
      data: bars.map((b, j) => ({
        value: b?.[k] ?? 0,
        itemStyle: {
          borderRadius: i || !b?.output ? [5, 5, 0, 0] : 0,
          opacity: !selected || selected === days[j] ? 1 : 0.32,
        },
      })),
    }));
    chart.setOption({
      animation: false,
      textStyle: { fontFamily: style.fontFamily },
      grid: { left: 48, right: 8, bottom: 32, top: line ? 38 : 16 },
      xAxis: {
        type: 'category', boundaryGap: true,
        data: days.map((d) => d.slice(5).replace('-', '/')),
        axisTick: { show: false }, axisLine: { show: false },
        axisLabel: { color: text, fontSize: 12, margin: 14, interval: days.length > 10 ? 4 : 0, hideOverlap: true },
      },
      yAxis: {
        type: 'value', splitNumber: 4, minInterval: 1,
        axisLabel: { color: text, fontSize: 12, formatter: scaleLabel },
        splitLine: { lineStyle: { color: color('--line'), type: 'dashed' } },
      },
      series,
    });
    const observer = new ResizeObserver(() => chart.resize());
    observer.observe(node);
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [days, trend, selected, dark, line]);
  return (
    <section className="card trend">
      <div className="between">
        <h2>每日用量</h2>
        <div className="legend">
          <i />{line ? '总用量' : '输入'}
          {!line && <><i />输出</>}
        </div>
        {days.length > 1 && (
          <div className="tabs chartMode" role="group" aria-label="图表类型">
            {(['line', 'bar'] as const).map((type) => {
              const label = type === 'line' ? '总用量折线图' : '输入输出堆叠柱状图';
              return (
                <button key={type} aria-label={label} title={label}
                  aria-pressed={mode === type} onClick={() => setMode(type)}>
                  <Icon id={'chart-' + type} />
                </button>
              );
            })}
          </div>
        )}
      </div>
      <div className="plot">
        <div ref={host} className="canvas" aria-hidden="true" />
        <div className="hit">
          {days.map((d, i) => (
            <button
              key={d}
              disabled={!bars[i]}
              aria-label={d + ' 用量 ' + num(bars[i]?.total) + '，输入 ' + num(bars[i]?.input) + '，输出 ' + num(bars[i]?.output)}
              aria-pressed={selected === d}
              onClick={() => choose(d)}
            >
              <span style={{ left: ((i + 0.5) / days.length) * 100 + '%' }}>
                {d} · {num(bars[i]?.total)}
                <br />输入 {num(bars[i]?.input)}
                <br />输出 {num(bars[i]?.output)}
              </span>
            </button>
          ))}
        </div>
      </div>
    </section>
  );
}

export function Models({ models, total, onPick }: {
  models: Group[];
  total: number;
  onPick: (s: string | null) => void;
}) {
  const [active, setActive] = useState<number>();
  const items = models.slice(0, 4);
  const shares = items.map((g) => (100 * g.usage.total) / total);
  if (models.length > 4) shares.push(Math.max(0, 100 - shares.reduce((a, b) => a + b, 0)));
  let offset = 0;
  return (
    <section className="card models">
      <div className="between">
        <h2>模型分布</h2>
        <small>按总用量</small>
      </div>
      <div className="modelBody">
        <div className="donut">
          <svg viewBox="0 0 100 100" aria-hidden="true">
            {shares.map((share, i) => {
              const start = offset;
              offset += share;
              const gap = share < 100 ? Math.min(0.65, share / 3) : 0;
              return (
                <circle key={i} cx="50" cy="50" r="41" pathLength="100"
                  stroke={'var(--series-' + i + ')'}
                  strokeDasharray={(share - gap) + ' 100'} strokeDashoffset={-start}
                  opacity={active == null || active === i ? 1 : 0.28} />
              );
            })}
          </svg>
          <b>{models.length}</b>
          <small>模型</small>
        </div>
        <div className="modelList">
          {items.map((g, i) => (
            <button
              key={i}
              onClick={() => onPick(g.name)}
              onFocus={() => setActive(i)}
              onBlur={() => setActive(undefined)}
              onMouseEnter={() => setActive(i)}
              onMouseLeave={() => setActive(undefined)}
              title={(g.name ?? '未知') + ' · ' + modelEfforts(g) + ' · ' + num(g.usage.total)}
            >
              <i style={{ background: 'var(--series-' + i + ')' }} />
              <span>{g.name ?? '未知'}<small>{modelEfforts(g)}</small></span>
              <b>{shares[i].toFixed(1)}%<small>{num(g.usage.total)}</small></b>
            </button>
          ))}
          {models.length > 4 && (
            <div>
              <i style={{ background: 'var(--series-4)' }} />
              其余 {models.length - 4} 个<b>{shares[4].toFixed(1)}%</b>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
