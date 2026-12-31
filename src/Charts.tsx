import { Fragment, useEffect, useId, useRef, useState } from 'react';
import { type Day, type Group, type Tool, modelEfforts, num, toolNames, tools } from './model';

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

/** Tells the tools apart. These are not the logos of their makers. */
export function Mark({ tool }: { tool: Tool }) {
  return (
    <svg className="mark" data-tool={tool} viewBox="0 0 24 24" role="img" aria-label={toolNames[tool]}>
      <path d={tool === 'claude' ? 'M12 4v16M4 12h16M6.35 6.35l11.3 11.3M6.35 17.65l11.3-11.3' : 'm5 7 5 5-5 5M13 17h6'} />
    </svg>
  );
}

export function Spark({ points, peak }: { points: (number | null)[]; peak?: number }) {
  const id = useId();
  if (points.length < 2 || points.includes(null)) return null;
  const values = points as number[];
  const max = peak ?? Math.max(...values, 1);
  // From edge to edge, so that it lines up with the text above it.
  const step = 100 / (values.length - 1);
  const height = (n: number) => 30 - (27 * n) / max;
  const d = values.map((n, i) => {
    if (!i) return 'M0 ' + height(n);
    const mid = (i - 0.5) * step;
    return `C${mid} ${height(values[i - 1])} ${mid} ${height(n)} ${i * step} ${height(n)}`;
  }).join(' ');
  return (
    <svg className="spark" viewBox="0 0 100 34" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={id} x2="0" y2="1">
          <stop stopColor="currentColor" stopOpacity=".24" />
          <stop offset="1" stopColor="currentColor" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={d + ' V34 H0 Z'} fill={'url(#' + id + ')'} />
      <path d={d} stroke="currentColor" strokeWidth="2" vectorEffect="non-scaling-stroke" strokeLinecap="round" fill="none" />
    </svg>
  );
}

export function scaleLabel(x: number) {
  if (x >= 1e9) return +(x / 1e9).toFixed(2) + 'B';
  if (x >= 1e6) return +(x / 1e6).toFixed(2) + 'M';
  return x >= 1000 ? +(x / 1000).toFixed(1) + 'k' : x;
}

/** One line or one part of the bars, with its color and the darker one of its numbers. */
type Layer = { name: string; color: string; label: string; values: number[] };

export function Trend({
  days, trend, both, tool, selected, choose, dark,
}: {
  days: string[];
  trend: Day[];
  /** Whether two tools are connected, and the one that is shown if it is not both. */
  both: boolean;
  tool?: Tool;
  selected?: string;
  choose: (d: string) => void;
  dark: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [mode, setMode] = useState<'bar' | 'line'>('line');
  const line = mode === 'line' && days.length > 1;
  const byDay = new Map(trend.map((x) => [x.day, x]));
  const entries = days.map((d) => byDay.get(d));
  const totals = entries.map((x) => x?.usage.total ?? 0);
  const apart = both && !tool;
  // As everywhere, a tool keeps its color. With only one connected there is nothing to tell apart.
  const label = (of: Tool) => `--${of}-${dark ? 0 : 1}`;
  const [first, second, tag] = both && tool ? [`--${tool}-0`, `--${tool}-2`, label(tool)]
    : ['--chart', '--chart-alt', '--fd-tint-text'];
  const layers: Layer[] = apart
    ? tools.map((of) => ({
      name: toolNames[of], color: `--${of}-0`, label: label(of), values: entries.map((x) => x?.split[of]?.total ?? 0),
    }))
    : line ? [{ name: '总用量', color: first, label: tag, values: totals }]
    : (['input', 'output'] as const).map((k, i) => ({
      name: i ? '输出' : '输入', color: i ? second : first, label: tag, values: entries.map((x) => x?.usage[k] ?? 0),
    }));

  useEffect(() => {
    const node = host.current!;
    const chart = window.echarts.init(node);
    const style = getComputedStyle(node);
    const color = (token: string) => style.getPropertyValue(token).trim();
    const text = color('--fd-text-2');
    const paper = color('--fd-surface');
    const dense = days.length > 10;
    // Each line has a number at its highest day, where nothing of it is above, or at the day that was chosen.
    // Close to the other line there is no room above, only below, and nowhere if the axis is close as well.
    const marked = (layer: Layer) => selected ? days.indexOf(selected) : layer.values.indexOf(Math.max(...layer.values));
    const close = Math.max(...layers.flatMap((l) => l.values)) / 5;
    const side = (layer: Layer) => {
      const at = marked(layer);
      const value = layer.values[at];
      // Two highest days can be next to each other. The higher number stays.
      const covered = layers.some((other) => {
        const there = marked(other);
        const more = other.values[there] - value;
        return there !== at && Math.abs(there - at) < days.length / 5
          && more < close && (more > 0 || (!more && there < at));
      });
      if (!value || covered) return undefined;
      const above = layers.map((l) => l.values[at] - value).filter((gap) => gap > 0);
      if (above.every((gap) => gap > close)) return 'top';
      return !dense && value > close ? 'bottom' : undefined;
    };
    const series = layers.map((layer, i) => {
      const ink = color(layer.color);
      const highlight = marked(layer);
      return line ? {
        type: 'line',
        silent: true,
        smooth: 0.24,
        smoothMonotone: 'x',
        showAllSymbol: true,
        symbol: 'circle',
        lineStyle: { width: 3, color: ink },
        areaStyle: apart ? undefined : {
          // Production CSS can shorten a hex color to three digits.
          opacity: 0.34,
          color: {
            type: 'linear', x: 0, y: 0, x2: 0, y2: 1,
            colorStops: [{ offset: 0, color: ink }, { offset: 1, color: 'transparent' }],
          },
        },
        data: layer.values.map((value, j) => ({
          value,
          symbolSize: j === highlight ? 10 : dense ? 0 : 6,
          itemStyle: { color: j === highlight ? ink : paper, borderColor: j === highlight ? paper : ink, borderWidth: 2 },
          label: {
            show: j === highlight && !!side(layer),
            formatter: num(value),
            position: side(layer), distance: 9, color: color(layer.label), fontSize: 13, fontWeight: 600,
            // The color of the card around it keeps it readable where a line runs behind it.
            textBorderColor: paper, textBorderWidth: 4,
            align: (j + .5) / days.length < .2 ? 'left' : (j + .5) / days.length > .8 ? 'right' : 'center',
          },
        })),
      } : {
        type: 'bar',
        stack: 'sum',
        barWidth: '50%',
        barMaxWidth: 44,
        silent: true,
        itemStyle: { color: ink },
        data: layer.values.map((value, j) => ({
          value,
          itemStyle: {
            borderRadius: layers.slice(i + 1).some((l) => l.values[j]) ? 0 : [5, 5, 0, 0],
            opacity: !selected || selected === days[j] ? 1 : 0.32,
          },
        })),
      };
    });
    chart.setOption({
      animation: false,
      textStyle: { fontFamily: style.fontFamily },
      grid: { left: 48, right: 8, bottom: 32, top: line ? 38 : 16 },
      xAxis: {
        type: 'category', boundaryGap: true,
        data: days.map((d) => d.slice(5).replace('-', '/')),
        axisTick: { show: false }, axisLine: { show: false },
        axisLabel: { color: text, fontSize: 13, margin: 14, interval: dense ? 4 : 0, hideOverlap: true },
      },
      yAxis: {
        type: 'value', splitNumber: 4, minInterval: 1,
        axisLabel: { color: text, fontSize: 13, formatter: scaleLabel },
        splitLine: { lineStyle: { color: color('--line'), opacity: 0.6 } },
      },
      series,
    });
    const observer = new ResizeObserver(() => chart.resize());
    observer.observe(node);
    return () => {
      observer.disconnect();
      chart.dispose();
    };
  }, [days, trend, both, tool, selected, dark, line]);
  return (
    <section className="card trend">
      <div className="between">
        <h2>每日用量</h2>
        <div className="legend">
          {layers.map(({ name, color }) => <span key={name}><i style={{ background: `var(${color})` }} />{name}</span>)}
        </div>
        {days.length > 1 && (
          <div className="tabs chartMode" role="group" aria-label="图表类型">
            {(['line', 'bar'] as const).map((type) => {
              const label = (apart ? '分应用' : type === 'line' ? '总用量' : '输入输出')
                + (type === 'line' ? '折线图' : '堆叠柱状图');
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
          {days.map((d, i) => {
            const usage = entries[i]?.usage;
            const parts = apart ? layers.map(({ name, color, values }) => ({ name, color, value: num(values[i]) })) : [];
            return (
              <button
                key={d}
                disabled={!usage}
                aria-label={`${d} 用量 ${num(usage?.total)}` + parts.map((p) => `，${p.name} ${p.value}`).join('')
                  + `，输入 ${num(usage?.input)}，输出 ${num(usage?.output)}`}
                aria-pressed={selected === d}
                onClick={() => choose(d)}
              >
                <span style={{ left: ((i + 0.5) / days.length) * 100 + '%' }}>
                  {d} · {num(usage?.total)}
                  {parts.map(({ name, color, value }) => (
                    <Fragment key={name}><br /><i style={{ background: `var(${color})` }} />{name} {value}</Fragment>
                  ))}
                  <br />输入 {num(usage?.input)}
                  <br />输出 {num(usage?.output)}
                </span>
              </button>
            );
          })}
        </div>
      </div>
    </section>
  );
}

/** The largest models with their colors. With two tools these say whose it is, and each tool has three of them. */
function largest(models: Group[], both: boolean) {
  const taken = { claude: 0, codex: 0 };
  const colored = models.map((group, i) => {
    const [tool, other] = group.tools ?? [];
    const place = !both ? i : tool && !other ? taken[tool]++ : 3;
    return { group, color: !both ? `var(--series-${i})` : place < 3 ? `var(--${tool}-${place})` : '' };
  });
  return colored.filter(({ color }) => color).slice(0, 4);
}

export function Models({ models, total, both, onPick }: {
  models: Group[];
  total: number;
  /** Whether two tools are connected, also while only one of them is shown. */
  both: boolean;
  onPick: (s: string | null) => void;
}) {
  const [active, setActive] = useState<number>();
  const items = largest(models, both);
  const others = models.length - items.length;
  const shares = items.map(({ group }) => (100 * group.usage.total) / total);
  if (others) shares.push(Math.max(0, 100 - shares.reduce((a, b) => a + b, 0)));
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
                  stroke={items[i]?.color ?? 'var(--series-4)'}
                  strokeDasharray={(share - gap) + ' 100'} strokeDashoffset={-start}
                  opacity={active == null || active === i ? 1 : 0.28} />
              );
            })}
          </svg>
          <b>{models.length}</b>
          <small>模型</small>
        </div>
        <div className="modelList">
          {items.map(({ group: g, color }, i) => (
            <button
              key={i}
              onClick={() => onPick(g.name)}
              onFocus={() => setActive(i)}
              onBlur={() => setActive(undefined)}
              onMouseEnter={() => setActive(i)}
              onMouseLeave={() => setActive(undefined)}
              title={(g.name ?? '未知') + ' · ' + modelEfforts(g) + ' · ' + num(g.usage.total)}
            >
              <i style={{ background: color }} />
              <span>{g.name ?? '未知'}<small>{modelEfforts(g)}</small></span>
              <b>{shares[i].toFixed(1)}%<small>{num(g.usage.total)}</small></b>
            </button>
          ))}
          {others > 0 && (
            <div>
              <i style={{ background: 'var(--series-4)' }} />
              其余 {others} 个<b>{shares[items.length].toFixed(1)}%</b>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
