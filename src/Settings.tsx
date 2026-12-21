import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Modal } from './Details';

export type Theme = 'system' | 'light' | 'dark';
export type IslandSettings = {
  shown: boolean;
  showIdle: boolean;
  size: 'compact' | 'normal' | 'large';
  opacity: number;
  noticeSeconds: number;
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
  useEffect(() => {
    const read = () => invoke<IslandSettings>('island_settings').then(setIsland).catch((e) => setError(String(e)));
    void read();
    void login();
    window.addEventListener('island-changed', read);
    return () => window.removeEventListener('island-changed', read);
  }, []);
  return (
    <Modal title="设置" close={close}>
      <div className="preferences">
        <h3>常规</h3>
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
        </fieldset>
        <h3>灵动岛</h3>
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
              <span>本轮结束提示<small>仅提示持续至少 1 分钟的轮次。</small></span>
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
