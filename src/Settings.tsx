import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Icon } from './Charts';
import { Modal } from './Details';
import { moment } from './quota';

export type Theme = 'system' | 'light' | 'dark';
export type IslandSettings = {
  shown: boolean;
  showIdle: boolean;
  size: 'compact' | 'normal' | 'large';
  opacity: number;
  noticeSeconds: number;
};
export type NotifySettings = {
  enabled: boolean;
  attention: boolean;
  finished: boolean;
  quota: boolean;
  sound: 'off' | 'default' | 'im' | 'mail' | 'reminder' | 'sms';
  names: boolean;
  /** Minutes without input that count as an absence. None do if it is 0. */
  away: number;
  quiet: 'off' | 'hour' | 'morning' | 'always';
  until: string | null;
  /** Windows itself keeps them from showing. */
  blocked: boolean;
};

function Toggle({ title, hint, checked, change, disabled }: {
  title: string; hint?: string; checked: boolean; change: (on: boolean) => void; disabled?: boolean;
}) {
  return (
    <label>
      <span>{title}{hint && <small>{hint}</small>}</span>
      <span className="fd-switch">
        <input type="checkbox" role="switch" aria-label={title} checked={checked}
          disabled={disabled} onChange={(e) => change(e.target.checked)} />
        <span className="fd-switch__track" />
      </span>
    </label>
  );
}

export function Settings({ theme, setTheme, close }: {
  theme: Theme; setTheme: (theme: Theme) => void; close: () => void;
}) {
  const [island, setIsland] = useState<IslandSettings>();
  const [notify, setNotify] = useState<NotifySettings>();
  const [startup, setStartup] = useState<boolean>();
  const [loginError, setLoginError] = useState('');
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const [reset, setReset] = useState(false);

  async function login(enabled?: boolean) {
    setStartup(undefined);
    setLoginError('');
    try {
      setStartup(await invoke<boolean>('login_startup', { enabled }));
    } catch (e) {
      setLoginError(String(e));
      if (enabled !== undefined) {
        setStartup(await invoke<boolean>('login_startup').catch(() => undefined));
      }
    }
  }
  async function save(edit: Partial<IslandSettings> | 'center' | 'reset') {
    setSaving(true);
    setError('');
    try {
      setIsland(await invoke<IslandSettings>('island_settings', { edit }));
      if (edit === 'reset') {
        localStorage.islandPinned = 'off';
        setReset(false);
      }
    } catch (e) {
      setError('未能保存灵动岛设置。' + String(e));
    } finally {
      setSaving(false);
    }
  }
  /** Without a change it only reads them. */
  function tell(edit?: Partial<NotifySettings>) {
    setError('');
    invoke<NotifySettings>('notify_settings', { edit }).then(setNotify)
      .catch((e) => setError((edit ? '未能保存通知设置。' : '') + String(e)));
  }
  useEffect(() => {
    const read = () => invoke<IslandSettings>('island_settings').then(setIsland).catch((e) => setError(String(e)));
    const listen = () => tell();
    void read();
    void login();
    tell();
    window.addEventListener('island-changed', read);
    window.addEventListener('notify-changed', listen);
    return () => {
      window.removeEventListener('island-changed', read);
      window.removeEventListener('notify-changed', listen);
    };
  }, []);
  return (
    <Modal title="设置" close={close}>
      <div className="preferences">
        <h3><Icon id="gear-fill" />常规</h3>
        <fieldset>
          <Toggle title="开机自启" hint="登录 Windows 后自动运行，主窗口隐藏到托盘。"
            checked={startup ?? false} change={login} disabled={startup === undefined} />
          {loginError && <div role="alert">无法访问启动项。{loginError}
            <button className="link" onClick={() => login()}>重试</button>
          </div>}
          <label>外观
            <select value={theme} onChange={(e) => setTheme(e.target.value as Theme)}>
              <option value="system">跟随系统</option>
              <option value="light">浅色</option>
              <option value="dark">深色</option>
            </select>
          </label>
          {notify && (
            <Toggle title="显示会话名称和步骤"
              hint="名称和步骤由 Claude Code 和 Codex 根据对话内容写成，显示在主窗口和灵动岛里，通知里只有名称。"
              checked={notify.names} change={(names) => tell({ names })} />
          )}
          {notify && (
            <label>
              <span>回来时汇总
                <small>键盘和鼠标停了这么久再动，就在灵动岛汇总期间的会话和用量。</small>
              </span>
              <select value={notify.away} onChange={(e) => tell({ away: Number(e.target.value) })}>
                <option value={0}>关闭</option>
                <option value={10}>10 分钟以上</option>
                <option value={30}>30 分钟以上</option>
                <option value={60}>1 小时以上</option>
              </select>
            </label>
          )}
        </fieldset>
        <h3><Icon id="bell-fill" />通知</h3>
        {notify && (
          <fieldset>
            <Toggle title="Windows 通知" checked={notify.enabled} change={(enabled) => tell({ enabled })}
              hint={notify.blocked ? '已在 Windows 的「设置 > 系统 > 通知」中关闭，需要在那里打开。' : undefined} />
            {notify.enabled && (
              <>
                <Toggle title="需要处理" hint="等你批准或回答、本轮失败、很久没有新记录。"
                  checked={notify.attention} change={(attention) => tell({ attention })} />
                <Toggle title="一轮结束" hint="仅提醒持续至少 1 分钟的轮次。"
                  checked={notify.finished} change={(finished) => tell({ finished })} />
                <Toggle title="额度偏低" hint="Claude 和 Codex 的额度剩余 20% 和 5% 时各提醒一次。"
                  checked={notify.quota} change={(quota) => tell({ quota })} />
                <label>提示音
                  <select value={notify.sound}
                    onChange={(e) => tell({ sound: e.target.value as NotifySettings['sound'] })}>
                    <option value="off">静音</option>
                    <option value="default">默认</option>
                    <option value="im">即时消息</option>
                    <option value="mail">邮件</option>
                    <option value="reminder">日程</option>
                    <option value="sms">短信</option>
                  </select>
                </label>
                <label>
                  <span>免打扰
                    <small>
                      {notify.until
                        ? moment(notify.until, new Date().toISOString()) + ' 自动关闭'
                        : '期间不弹通知和摘要，灵动岛只留记号，不放大。'}
                    </small>
                  </span>
                  <select value={notify.quiet}
                    onChange={(e) => tell({ quiet: e.target.value as NotifySettings['quiet'] })}>
                    <option value="off">关闭</option>
                    <option value="hour">1 小时</option>
                    <option value="morning">到明天 8 点</option>
                    <option value="always">一直开启</option>
                  </select>
                </label>
                <div className="between">
                  <button className="link" onClick={() => invoke('notify_test').catch((e) => setError(String(e)))}>
                    发送测试通知
                  </button>
                </div>
              </>
            )}
          </fieldset>
        )}
        <h3><Icon id="window" />灵动岛</h3>
        {island && (
          <fieldset disabled={saving}>
            <Toggle title="显示灵动岛" hint="关闭后仍在后台监测，可从托盘重新开启。"
              checked={island.shown} change={(shown) => save({ shown })} />
            <Toggle title="空闲时显示今日用量" checked={island.showIdle}
              change={(showIdle) => save({ showIdle })} />
            <label>收起时的大小
              <select value={island.size} onChange={(e) => save({ size: e.target.value as IslandSettings['size'] })}>
                <option value="compact">紧凑</option>
                <option value="normal">标准</option>
                <option value="large">大号</option>
              </select>
            </label>
            <label>背景不透明度
              <select value={island.opacity} onChange={(e) => save({ opacity: Number(e.target.value) })}>
                {[70, 80, 90, 100].map((n) => <option key={n} value={n}>{n}%</option>)}
              </select>
            </label>
            <label>
              <span>提示停留时间<small>结束、失败或等你处理时放大这么久，关闭后只留记号。</small></span>
              <select value={island.noticeSeconds} onChange={(e) => save({ noticeSeconds: Number(e.target.value) })}>
                {[0, 3, 5, 10, 15].map((n) => <option key={n} value={n}>{n ? n + ' 秒' : '关闭'}</option>)}
              </select>
            </label>
            <div className="between">
              {reset ? <>
                <span>恢复灵动岛的默认设置和位置？</span>
                <span>
                  <button onClick={() => setReset(false)}>取消</button>
                  <button className="link" onClick={() => save('reset')}>确认恢复</button>
                </span>
              </> : <>
                <button className="link" onClick={() => save('center')}>移回主屏顶部</button>
                <button onClick={() => setReset(true)}>恢复默认设置</button>
              </>}
            </div>
          </fieldset>
        )}
        {error && <p role="alert">{error}</p>}
      </div>
    </Modal>
  );
}
