import { Icon, Mark } from './Charts';
import { type Connection, type Quota, type Tool, num, path, toolNames } from './model';
import { origins } from './quota';

/** What a total is made of. The two tools do not write down the same things. */
const basis: Record<Tool, string> = {
  codex: '相邻累计值之差。输入已含缓存输入，输出已含推理。',
  claude: '每次回答记录的用量，同一次回答只计一次。输入已含缓存输入和缓存写入，输出已含推理。',
};

const second = (time: string) => time.slice(0, 19).replace('T', ' ');

function Details({ connection: { tool, files, scanned_at, cache }, quotas }: {
  connection: Connection;
  quotas?: Quota[];
}) {
  const { counts, bindings: [{ selected, resolved }] } = cache;
  const quota = quotas?.find((q) => q.tool === tool);
  return (
    <section className="sourceDetail">
      <h3><Mark tool={tool} />{toolNames[tool]} · {num(files)} 份文件</h3>
      <dl>
        {[
          ['日志源', path(resolved)],
          path(resolved) !== selected && ['选择入口', selected],
          // What was only looked up has not been counted.
          ['最近扫描', [second(scanned_at), ...(cache.status === 'fresh' ? [
            ['完整解析', counts.full], ['追加', counts.appended], ['复用', counts.unchanged], ['移除', counts.removed],
          ] as const : []).flatMap(([what, n]) => (n ? `${what} ${num(n)}` : []))].join(' · ')],
          ['统计口径', basis[tool]],
          quotas && ['额度来源', !quota ? origins[tool].missing : quota.file ? path(quota.file) : '会话日志里的额度记录'],
          quota && ['额度更新', `${second(quota.seen)}。${origins[tool].update}。`],
        ].map((row) => row && (
          <div key={row[0]}>
            <dt>{row[0]}</dt>
            <dd>{row[1]}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/** Which logs are connected, and what can be done about it. */
export function Sources({ connected, quotas, data, busy, autoStart, setAutoStart, update, clear }: {
  connected: Connection[];
  /** Not there until the logs are watched. */
  quotas?: Quota[];
  /** The folder for everything that AgentDesk keeps. */
  data: string;
  busy: boolean;
  autoStart: boolean;
  setAutoStart: (on: boolean) => void;
  update: (action: 'auto' | 'choose' | 'rebuild') => void;
  clear: () => void;
}) {
  return (
    <section className="card source">
      <div className="between">
        <h2>{connected.length ? '本机日志' : '未连接日志'}</h2>
        <button className="primary" disabled={busy} onClick={() => update('choose')}>
          <Icon id="folder" />
          选择目录
        </button>
      </div>
      {connected.length > 0 && (
        <div className="sourceDetails">
          {connected.map((c) => <Details key={c.tool} connection={c} quotas={quotas} />)}
        </div>
      )}
      <dl>
        <div>
          <dt>数据目录</dt>
          <dd>{path(data)}</dd>
        </div>
      </dl>
      <div className="tools">
        <button disabled={busy} onClick={() => update('auto')}><Icon id="magnifier" />自动识别</button>
        {connected.length > 0 && (
          <>
            <button disabled={busy} onClick={() => update('rebuild')}><Icon id="arrow-clockwise" />重建缓存</button>
            <button disabled={busy} className="danger" onClick={clear}>清空缓存</button>
          </>
        )}
      </div>
      <label className="autoStart">
        <span>启动时自动识别并读取本机会话</span>
        <span className="fd-switch">
          <input type="checkbox" role="switch" checked={autoStart} disabled={busy}
            onChange={(e) => setAutoStart(e.target.checked)} />
          <span className="fd-switch__track" />
        </span>
      </label>
      <p>
        自动识别会查找 Claude Code 的 projects 文件夹和 Codex 的 sessions 文件夹，只读扫描。
        Claude 的额度来自 Claude 桌面版在本机的记录，同样只读。手动选择时按日志内容判断是哪一种，只替换那一种。关闭自动识别后，下次启动时可手动加载日志。
      </p>
    </section>
  );
}
