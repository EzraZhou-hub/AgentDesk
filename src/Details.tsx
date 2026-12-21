import { useLayoutEffect, useRef, type ReactNode } from 'react';
import { Icon } from './Charts';
import { type Report, type Row, type Counts, effortLabel, leaf, num, path, rules, statuses } from './model';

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
export function Evidence({ e, close }: { e: Row; close: () => void }) {
  return (
    <Modal title="事件核对" close={close}>
      <p className="reason">
        <span className={e.status}>{statuses[e.status]}</span> {rules[e.rule] ?? e.rule} · 计入{' '}
        {num(e.counted_total)} tokens
      </p>
      <dl>
        {[
          ['时间', e.timestamp?.replace('T', ' ')],
          ['项目', e.project],
          ['模型', e.model],
          ['思考强度', effortLabel(e.reasoning_effort, true)],
          ['会话', e.session],
          ['来源', place(e.file, e.line)],
          [
            '基线',
            e.baseline_line
              ? place(e.baseline_file, e.baseline_line)
              : e.baseline
                ? '样例声明'
                : '未知',
          ],
        ].map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v ?? '未知'}</dd>
          </div>
        ))}
      </dl>
      <div className="tableWrap">
        <table>
          <thead>
            <tr>
              {['计数', '基线', '累计', '差值', '单次'].map((v) => (
                <th key={v}>{v}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {metrics.map(([key, label]) => (
              <tr key={key}>
                <td>{label}</td>
                {[e.baseline, e.cumulative, e.delta, e.last].map((v, i) => (
                  <td key={i}>{num(v?.[key])}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p>
        累计输入与输出之和为 {num(e.derived_total)}
        。缓存输入与推理输出已包含在对应分项中。横线表示未知或不适用。
      </p>
      <small>规则 · {e.rule}</small>
    </Modal>
  );
}

export function Events({
  r,
  status,
  change,
  open,
}: {
  r: Report;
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
                <small>{leaf(e.project)}</small>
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
