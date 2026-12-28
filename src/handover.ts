import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { type Step, type Task, type Tool, shortNames } from './model';
import { keyOf } from './sessions';

/** What goes over to the other app, as in handover.rs. */
type Parcel = {
  from: Tool;
  to: Tool;
  goal: string | null;
  /** What was added to it last. */
  added: string | null;
  steps: Step[];
  said: string | null;
  files: string[];
  folder: string | null;
  text: string;
  /** A shorter text for the link, if it has no room for all of it. */
  brief: string | null;
  /** Whether this computer has an app that takes it. */
  app: boolean;
};

const other = ({ tool }: Task): Tool => tool === 'claude' ? 'codex' : 'claude';
export const receiver = (task: Task) => shortNames[other(task)];
/** The same words as in jump.rs. */
const shut = (app: string) => `${app} 还没打开，先手动打开它。`;
/** The button that leads there. It is off until the user has opened the other app. */
export function pass(task: Task, closed: Tool[]) {
  const to = receiver(task);
  return closed.includes(other(task)) ? { disabled: true, title: shut(to), children: `先打开 ${to}` }
    : { children: `交给 ${to}` };
}
/** It does not go on by itself, and maybe not for a while. */
export const stuck = ({ state }: Task) => state === 'failed' || state === 'stalled';

/** Whatever was silent for this long does not go on by itself any more, as in live.rs. */
const ABANDONED = 2 * 3600_000;

/** Has the log of a session read, and forgets what was in it together with the page. */
export function useHandover(task: Task, closed: Tool[]) {
  const key = keyOf(task);
  const to = receiver(task);
  const [parcel, setParcel] = useState<Parcel>();
  /** What came of it. */
  const [note, setNote] = useState<{ words: string; failed?: boolean }>();
  const [busy, setBusy] = useState(false);
  /** It can be closed while the parcel is being looked at. */
  const there = !closed.includes(other(task));
  const wanted = useRef('');
  const going = ['running', 'approval', 'asking'].includes(task.state) && '它还在进行。先让它停下再交接'
    || task.state === 'stalled' && Date.now() - Date.parse(task.since) < ABANDONED && '它也可能还在进行。先确认它停了再交接';
  useEffect(() => {
    wanted.current = key;
    invoke<Parcel>('handover', { key })
      .then((parcel) => { if (wanted.current === key) setParcel(parcel); })
      .catch((e) => { if (wanted.current === key) setNote({ words: String(e), failed: true }); });
    return () => { wanted.current = ''; };
  }, [key]);
  async function act(command: string, args: Record<string, unknown>, words: string) {
    setBusy(true);
    await invoke(command, args)
      .then(() => setNote({ words }))
      .catch((e) => setNote({ words: String(e), failed: true }));
    setBusy(false);
  }
  return {
    parcel, note, to,
    ready: !!parcel && !busy && there,
    /** Worth knowing before it goes over. */
    warning: [
      going && going + '，免得两边同时改文件。',
      parcel && !parcel.app && `这台电脑上没有可以打开的 ${to} 桌面版，请复制后粘贴过去。`,
    ].filter(Boolean).join(''),
    /** What is missing, or else what it costs over there. Whether there is a draft cannot be seen from here. */
    hint: !there ? shut(to) : parcel?.app && !note ? `填过去后，${to} 新会话里没发送的草稿会被替换。` : '',
    fill() {
      const { to: tool, folder, text, brief } = parcel!;
      return act('handover_open', { to: tool, folder, text: brief ?? text },
        `已转到 ${to}，检查内容后再发送。没有填好时可以复制粘贴。`);
    },
    copy: () => act('handover_copy', { text: parcel!.text }, `已复制，粘贴到 ${to} 就能接着做。`),
  };
}
