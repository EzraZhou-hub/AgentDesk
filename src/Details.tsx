import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { Icon } from './Charts';
import {
  type Report, type Row, type Counts, type Task, effortLabel, leaf, num, path, rules, statuses, toolNames,
} from './model';
import { clientName, evidence, label, reachable, status, wayBack } from './sessions';

export function Modal({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    el.showModal();
    return () => el.close();
  }, []);
  return (
    <dialog
      aria-labelledby="detail-title"
      ref={ref}
      onCancel={close}
      onClick={(e) => {
        if (e.target === ref.current) close();
      }}
    >
      <div className="dialogBody">
        <div className="between">
          <h2 id="detail-title">{title}</h2>
          <button aria-label="关闭" className="icon" onClick={close}>
            <Icon id="xmark" />
          </button>
        </div>
        {children}
      </div>
    </dialog>
  );
}

const metrics: [keyof Counts, string][] = [
  ['input_tokens', '输入'],
  ['output_tokens', '输出'],
  ['cached_input_tokens', '缓存输入'],
  ['reasoning_output_tokens', '推理输出'],
  ['total_tokens', '原始总量'],
];
const place = (file: string | null, line: number) =>
  (file ? path(file) + ' · ' : '') + '第 ' + line + ' 行';
/** The counts behind an event: one column each, and one row for each of the metrics. */
function counts(e: Row): { titles: string[]; rows: (string | number | null | undefined)[][] } {
  // Every answer of Claude Code says what it used. There is nothing to subtract.
  if (e.tool === 'claude') {
    const { input_tokens, output_tokens, cached_input_tokens, reasoning_output_tokens } = e.last ?? {};
    return {
      titles: ['本次回答'],
      rows: [
        ['输入', input_tokens], ['输出', output_tokens], ['缓存输入', cached_input_tokens],
        ['缓存写入', e.written], ['推理输出', reasoning_output_tokens],
      ],
    };
  }
  return {
    titles: ['基线', '累计', '差值', '单次'],
    rows: metrics.map(([key, label]) => [label, ...[e.baseline, e.cumulative, e.delta, e.last].map((c) => c?.[key])]),
  };
}
export function Evidence({ e, close }: { e: Row; close: () => void }) {
  const { titles, rows } = counts(e);
  return (
    <Modal title="事件核对" close={close}>
      <p className="reason">
        <span className={e.status}>{statuses[e.status]}</span> {rules[e.rule] ?? e.rule} · 计入{' '}
        {num(e.counted_total)} tokens
      </p>
      <dl>
        {[
          ['时间', e.timestamp?.replace('T', ' ')],
          ['工具', toolNames[e.tool]],
          ['项目', e.project],
          ['模型', e.model],
          ['思考强度', effortLabel(e.reasoning_effort, true)],
          ['会话', e.session],
          ['来源', place(e.file, e.line)],
          e.tool === 'codex' && [
            '基线',
            e.baseline_line
              ? place(e.baseline_file, e.baseline_line)
              : e.baseline
                ? '样例声明'
                : '未知',
          ],
        ].map((row) => row && (
          <div key={row[0]}>
            <dt>{row[0]}</dt>
            <dd>{row[1] ?? '未知'}</dd>
          </div>
        ))}
      </dl>
      <div className="tableWrap">
        <table>
          <thead>
            <tr>
              {['计数', ...titles].map((v) => (
                <th key={v}>{v}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(([label, ...values]) => (
              <tr key={label}>
                <td>{label}</td>
                {values.map((n, i) => <td key={i}>{num(n as number | null)}</td>)}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p>
        {e.tool === 'claude' ? '输入已包含缓存输入和缓存写入，输出已包含推理输出。'
          : `累计输入与输出之和为 ${num(e.derived_total)}。缓存输入与推理输出已包含在对应分项中。`}
        横线表示未知或不适用。
      </p>
      <small>规则 · {e.rule}</small>
    </Modal>
  );
}

/** What is known about a session and what that is based on. */
export function SessionDetails({ task, now, reason, close, jump, events }: {
  task: Task;
  now: string;
  /** Why its window could not be brought up. */
  reason?: string | null;
  close: () => void;
  jump: () => void;
  events: (id: string) => void;
}) {
  const time = (t: string | null) => t?.slice(0, 19).replace('T', ' ');
  return (
    <Modal title={[leaf(task.project), label(task, now)].filter(Boolean).join(' · ')} close={close}>
      <div data-state={task.state}>
        <span className="state">{status(task, now)}</span>
        <p>{evidence(task, now)}</p>
      </div>
      <dl>
        {[
          ['项目', task.project && path(task.project)],
          ['客户端', clientName(task)],
          ['会话标识', task.id],
          ['开始', time(task.opened)],
          ['最后记录', time(task.seen)],
          ['日志文件', task.log && path(task.log)],
        ].map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v ?? '未知'}</dd>
          </div>
        ))}
      </dl>
      {reason && <p role="status">没有跳转：{reason}</p>}
      {task.id && (
        <div className="tools">
          {reachable(task) && <button onClick={jump}>{wayBack(task)}</button>}
          <button onClick={() => events(task.id!)}>查看用量事件</button>
        </div>
      )}
    </Modal>
  );
}

export function Events({
  r,
  both,
  status,
  change,
  open,
}: {
  r: Report;
  /** Whether they can be of either tool. */
  both: boolean;
  status: string;
  change: (s: string) => void;
  open: (e: Row) => void;
}) {
  const counts = {
    all: r.included + r.review + r.excluded,
    included: r.included,
    review: r.review,
    excluded: r.excluded,
    undated: r.undated,
  };
  return (
    <section className="card events">
      <div className="tabs">
        {(Object.keys(statuses) as (keyof typeof statuses)[]).map((k) => (
          <button key={k} onClick={() => change(k)} aria-pressed={k === status}>
            {statuses[k]} {counts[k]}
          </button>
        ))}
      </div>
      {r.events.length === 0 ? (
        <p className="empty">当前条件下没有事件</p>
      ) : (
        <>
          <div className="eventRow tableHead">
            <span>本地时间</span>
            <span>会话 / 项目</span>
            <span>模型 / 思考强度</span>
            <span>状态</span>
            <span>计入用量</span>
          </div>
          {r.events.map((e) => (
            <button className="eventRow item" key={e.file + ':' + e.line} onClick={() => open(e)}>
              <span>{e.timestamp?.slice(5, 16).replace('T', ' ') ?? '无日期'}</span>
              <span title={e.session ?? ''}>
                {e.session ?? '未知'}
                <small>{both && toolNames[e.tool] + ' · '}{leaf(e.project)}</small>
              </span>
              <span title={e.model ?? '未知'}>
                {e.model ?? '未知'}
                <small>{effortLabel(e.reasoning_effort, true)}</small>
              </span>
              <span className={e.status}>{statuses[e.status]}</span>
              <b>{num(e.counted_total)}</b>
              <Icon id="chevron-right" />
            </button>
          ))}
        </>
      )}
    </section>
  );
}

export function Files({
  r,
  status,
  change,
}: {
  r: Report;
  status: string;
  change: (s: string) => void;
}) {
  return (
    <section className="card">
      <div className="between">
        <h2>来源文件</h2>
        <div className="tabs">
          <button aria-pressed={status === 'all'} onClick={() => change('all')}>
            全部
          </button>
          <button aria-pressed={status === 'duplicate'} onClick={() => change('duplicate')}>
            完整副本 {r.duplicates}
          </button>
        </div>
      </div>
      {r.sources.map((s) => (
        <div className="file" key={s.file}>
          <Icon id="doc-text" />
          <div>
            {path(s.file)}
            {s.duplicate_of && <small>已排除完整副本 · 与 {path(s.duplicate_of)} 内容相同</small>}
            {s.shared_with && (
              <small>
                至第 {s.shared_through_line} 行与 {path(s.shared_with)} 共享
              </small>
            )}
          </div>
          <small>{num(s.bytes)} B</small>
        </div>
      ))}
      {!r.sources.length && (
        <p className="empty">{status === 'all' ? '所选目录没有 JSONL 文件' : '没有完整副本'}</p>
      )}
    </section>
  );
}
