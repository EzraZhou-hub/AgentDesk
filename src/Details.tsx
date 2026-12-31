import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { Icon, Mark } from './Charts';
import { pass, receiver, useHandover } from './handover';
import {
  type Report, type Row, type Counts, type Task, type Tool,
  effortLabel, leaf, num, parent, path, rules, size, statuses, toolNames,
} from './model';
import { Bar } from './Live';
import { clientName, evidence, label, progress, reachable, status, wayBack } from './sessions';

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
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    el.showModal();
    // Otherwise it begins at the button that closes it.
    heading.current!.focus();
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
        <div className="between dialogTitle">
          <h2 id="detail-title" ref={heading} tabIndex={-1}>{title}</h2>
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

/** The list that a session keeps of its work. */
function Steps({ task }: { task: Task }) {
  const { steps } = task;
  return (
    <div className="plan" data-state={task.state}>
      <div className="between"><b>步骤</b><small>{progress(task)!.words}</small></div>
      <Bar steps={steps} />
      {steps.some((step) => step.text) ? (
        <ol>
          {steps.map(({ stage, text }, i) => (
            <li key={i} data-stage={stage}>
              {stage === 'done' ? <Icon id="checkmark" /> : <i />}
              {text ?? '第 ' + (i + 1) + ' 步'}
              {stage === 'doing' && <small>正在做</small>}
            </li>
          ))}
        </ol>
      ) : <small>步骤写了什么属于对话内容，在设置里打开「显示会话名称和步骤」后才显示。</small>}
    </div>
  );
}

/** All that another app gets to know of a session, before it does. */
function Handover({ task, closed, back }: { task: Task; closed: Tool[]; back: () => void }) {
  const { parcel, note, to, ready, warning, hint, fill, copy } = useHandover(task, closed);
  return (
    <>
      <p>
        内容从这个会话的日志里摘取，没有调用模型。填到 {to} 后由你确认再发送。
        {parcel?.brief && '全文放不进链接，填过去的是缩短的一份，要完整的请复制。'}
      </p>
      {warning && <div className="banner warning" role="status">{warning}</div>}
      {parcel ? <textarea readOnly aria-label="要交过去的内容" value={parcel.text} />
        : !note && <p role="status">正在整理…</p>}
      {note && <p role="status" className={note.failed ? 'failed' : undefined}>{note.words}</p>}
      {hint && <p id="hint" role="status">{hint}</p>}
      <div className="tools">
        <button className="back" autoFocus onClick={back}>返回</button>
        <button disabled={!ready} onClick={copy}>复制全文</button>
        {parcel?.app !== false && (
          <button className="primary" aria-describedby="hint" disabled={!ready} onClick={fill}>填到 {to}</button>
        )}
      </div>
    </>
  );
}

/** What is known about a session and what that is based on. */
export function SessionDetails({ task, now, both, closed, reason, over, close, jump, events }: {
  task: Task;
  now: string;
  /** Whether there is another app that can go on with it. */
  both: boolean;
  /** Those that the user has not opened. */
  closed: Tool[];
  /** Why its window could not be brought up. */
  reason?: string | null;
  /** Whether to begin with what goes over to the other app. */
  over?: boolean;
  close: () => void;
  jump: () => void;
  events: (id: string) => void;
}) {
  const [handing, setHanding] = useState(over);
  const time = (t: string | null) => t?.slice(0, 19).replace('T', ' ');
  if (handing) {
    return (
      <Modal title={`把 ${leaf(task.project)} 交给 ${receiver(task)}`} close={close}>
        <Handover task={task} closed={closed} back={() => setHanding(false)} />
      </Modal>
    );
  }
  return (
    <Modal title={[leaf(task.project), label(task, now)].filter(Boolean).join(' · ')} close={close}>
      <div data-state={task.state}>
        <span className="state">{status(task, now)}</span>
        <p>{evidence(task, now)}</p>
      </div>
      {!!task.steps.length && <Steps task={task} />}
      <dl>
        {[
          ['项目', task.project && path(task.project)],
          ['客户端', clientName(task)],
          ['会话标识', task.id],
          ['开始', time(task.opened)],
          ['最后记录', time(task.seen)],
          task.changed > 0 && ['本轮改动', `项目里 ${task.changed} 个文件，不含命令改的`],
          ['日志文件', task.log && path(task.log)],
        ].map((row) => row && (
          <div key={row[0]}>
            <dt>{row[0]}</dt>
            <dd>{row[1] ?? '未知'}</dd>
          </div>
        ))}
      </dl>
      {reason && <p role="status">没有跳转：{reason}</p>}
      {task.id && (
        <div className="tools">
          <button className="back" onClick={() => events(task.id!)}>查看用量事件</button>
          {both && (
            <button autoFocus={handing === false} onClick={() => setHanding(true)} {...pass(task, closed)} />
          )}
          {reachable(task) && <button className="primary" onClick={jump}>{wayBack(task)}</button>}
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
      <div className="tabs" role="group" aria-label="事件状态">
        {(Object.keys(statuses) as (keyof typeof statuses)[]).map((k) => (
          <button key={k} onClick={() => change(k)} aria-pressed={k === status}>
            {statuses[k]} {num(counts[k])}
          </button>
        ))}
      </div>
      {r.events.length === 0 ? (
        <p className="empty">当前条件下没有事件</p>
      ) : (
        <>
          <div className="eventRow tableHead">
            <span>本地时间</span>
            <span>项目 / 会话</span>
            <span>模型 / 思考强度</span>
            <span>状态</span>
            <span>计入用量</span>
          </div>
          {r.events.map((e) => (
            <button className="eventRow item" key={e.file + ':' + e.line} onClick={() => open(e)}>
              <span>{e.timestamp?.slice(5, 16).replace('-', '/').replace('T', ' ') ?? '无日期'}</span>
              <span className="eventProject" title={e.session ?? ''}>
                {both && <Mark tool={e.tool} />}
                <span>{leaf(e.project)}<small>{e.session ?? '未知'}</small></span>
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
            完整副本 {num(r.duplicates)}
          </button>
        </div>
      </div>
      {r.sources.map((s) => (
        <div className="file" key={s.file}>
          <Icon id="doc-text" />
          <div title={path(s.file)}>
            {leaf(s.file)}
            <small>{parent(s.file)}</small>
            {s.duplicate_of && <small>已排除完整副本 · 与 {path(s.duplicate_of)} 内容相同</small>}
            {s.shared_with && (
              <small>
                至第 {s.shared_through_line} 行与 {path(s.shared_with)} 共享
              </small>
            )}
          </div>
          <small title={num(s.bytes) + ' 字节'}>{size(s.bytes)}</small>
        </div>
      ))}
      {!r.sources.length && (
        <p className="empty">{status === 'all' ? '所选目录没有 JSONL 文件' : '没有完整副本'}</p>
      )}
    </section>
  );
}
