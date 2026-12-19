/*
 * 图标集 · 自绘线性图标（24×24 网格，圆头圆角）
 *
 * 用法
 *   <svg class="fd-icon" aria-hidden="true"><use href="#fd-i-bell"/></svg>
 *   选中态用带 -fill 后缀的实心版本：#fd-i-house-fill、#fd-i-bell-fill……
 *   线宽、尺寸由 components.css 的 .fd-icon 控制（继承 stroke-width，可用 .fd-icon--bold 加粗）。
 *
 * 脚本在页面里注入一份 SVG 精灵，不需要网络请求，所以直接双击 html 也能显示。
 * 这些图形是为本技能原创绘制的，不含 SF Symbols。动态插入内容后无需重新初始化。
 * window.FD.icons 是全部图标名，方便做图标选择器或检查。
 */
(() => {
  if (window.__fdIcons) return;
  window.__fdIcons = true;

  const dot = (x, y, r = 1.75) => `<circle cx="${x}" cy="${y}" r="${r}" fill="currentColor" stroke="none"/>`;
  const cut = 'style="stroke:var(--fd-icon-cut,var(--fd-page))"';

  // 齿轮：8 个齿，几何生成，保证对称
  const gear = (() => {
    const teeth = 8;
    const outer = 9.3;
    const inner = 7.2;
    const step = (Math.PI * 2) / teeth;
    const pts = [];
    for (let i = 0; i < teeth; i += 1) {
      const a = i * step - Math.PI / 2;
      for (const [k, r] of [[-0.3, inner], [-0.16, outer], [0.16, outer], [0.3, inner]]) {
        const t = a + k * step;
        pts.push(`${(12 + r * Math.cos(t)).toFixed(2)} ${(12 + r * Math.sin(t)).toFixed(2)}`);
      }
    }
    return `M${pts.join('L')}Z`;
  })();
  const gearHole = 'M15.2 12a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 0 1 6.4 0Z';

  const trayBody =
    'M3.8 13.4 6 6.3a1.5 1.5 0 0 1 1.4-1.1h9.2a1.5 1.5 0 0 1 1.4 1.1l2.2 7.1V18a1.6 1.6 0 0 1-1.6 1.6H5.4A1.6 1.6 0 0 1 3.8 18v-4.6Z';
  const trayLine = 'M3.8 13.4h4.5a1 1 0 0 1 .9.6 3.3 3.3 0 0 0 5.6 0 1 1 0 0 1 .9-.6h4.5';

  const rects = [[4, 4], [13.4, 4], [4, 13.4], [13.4, 13.4]]
    .map(([x, y]) => `<rect x="${x}" y="${y}" width="6.6" height="6.6" rx="1.8"/>`)
    .join('');

  // [名称, 线性版本, 实心版本（true 表示复用线性版本，字符串表示单独绘制，省略表示没有实心版）]
  const ICONS = [
    // —— 导航与操作
    ['chevron-right', '<path d="m9.5 5 7 7-7 7"/>'],
    ['chevron-left', '<path d="m14.5 5-7 7 7 7"/>'],
    ['chevron-up', '<path d="m5 14.5 7-7 7 7"/>'],
    ['chevron-down', '<path d="m5 9.5 7 7 7-7"/>'],
    ['chevron-up-down', '<path d="m7.5 9.5 4.5-4.5 4.5 4.5M7.5 14.5l4.5 4.5 4.5-4.5"/>'],
    ['plus', '<path d="M12 5v14M5 12h14"/>'],
    ['minus', '<path d="M5 12h14"/>'],
    ['xmark', '<path d="m6 6 12 12M18 6 6 18"/>'],
    ['checkmark', '<path d="m5 12.5 4.5 4.5L19 7.5"/>'],
    ['arrow-right', '<path d="M5 12h14m-5.5-5.5L19 12l-5.5 5.5"/>'],
    ['arrow-up', '<path d="M12 19V5m-5.5 5.5L12 5l5.5 5.5"/>'],
    ['arrow-down', '<path d="M12 5v14m-5.5-5.5L12 19l5.5-5.5"/>'],
    ['arrow-up-right', '<path d="M7 17 17 7M8.5 7H17v8.5"/>'],
    ['arrow-down-right', '<path d="m7 7 10 10M17 8.5V17H8.5"/>'],
    ['arrow-clockwise', '<path d="M19.5 12.5a7.5 7.5 0 1 1-2.2-5.3M19.5 4.5v4.2h-4.2"/>'],
    ['ellipsis', dot(5.5, 12) + dot(12, 12) + dot(18.5, 12)],
    ['ellipsis-circle', `<circle cx="12" cy="12" r="9"/>${dot(8, 12, 1.2)}${dot(12, 12, 1.2)}${dot(16, 12, 1.2)}`],
    ['magnifier', '<circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/>'],
    ['xmark-circle-fill', `<circle cx="12" cy="12" r="10" fill="currentColor" stroke="none"/><path d="m8.6 8.6 6.8 6.8M15.4 8.6l-6.8 6.8" ${cut} stroke-width="2"/>`],
    ['circle', '<circle cx="12" cy="12" r="9"/>'],
    ['checkmark-circle', '<circle cx="12" cy="12" r="9"/><path d="m8 12.3 2.8 2.8 5.4-5.6"/>'],
    ['checkmark-circle-fill', `<circle cx="12" cy="12" r="10" fill="currentColor" stroke="none"/><path d="m7.8 12.3 2.9 2.9 5.5-5.7" ${cut} stroke-width="2.1"/>`],
    ['info-circle', '<circle cx="12" cy="12" r="9"/><path d="M12 11v5.3M12 7.9h.01"/>'],
    ['exclamation-triangle', '<path d="M12 4.2 3.3 19.2a1 1 0 0 0 .87 1.5h15.66a1 1 0 0 0 .87-1.5L12 4.2Z"/><path d="M12 10v4.4M12 17.3h.01"/>'],
    ['slider', '<path d="M4 7h4M12 7h8M4 12h9M17 12h3M4 17h2M10 17h10"/><circle cx="10" cy="7" r="2"/><circle cx="15" cy="12" r="2"/><circle cx="8" cy="17" r="2"/>'],
    ['share', '<path d="M12 3.5v11.2M8.3 7.2 12 3.5l3.7 3.7M8 10.5H7A1.5 1.5 0 0 0 5.5 12v6.5A1.5 1.5 0 0 0 7 20h10a1.5 1.5 0 0 0 1.5-1.5V12A1.5 1.5 0 0 0 17 10.5h-1"/>'],
    ['trash', '<path d="M4.5 7h15M9.5 7V5.2a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1V7M6.5 7l.8 11.3a1.6 1.6 0 0 0 1.6 1.5h6.2a1.6 1.6 0 0 0 1.6-1.5L17.5 7M10 11v5.2M14 11v5.2"/>'],
    ['pencil', '<path d="m4.2 19.8.9-4L16.8 4.1a1.9 1.9 0 0 1 2.7 0l.4.4a1.9 1.9 0 0 1 0 2.7L8.2 18.9l-4 .9ZM14.5 6.4l3.1 3.1"/>'],
    ['compose', '<path d="M11 5H7.5A2.5 2.5 0 0 0 5 7.5v9A2.5 2.5 0 0 0 7.5 19h9a2.5 2.5 0 0 0 2.5-2.5V13"/><path d="m10 14 .6-3L18.6 3.1a1.7 1.7 0 0 1 2.4 2.4L13 13.5l-3 .5Z"/>'],

    // —— 标记与分类
    ['star', '<path d="M12 3.4 14.3 9.2l6.3.4-4.9 4 1.6 6.1L12 16.3l-5.3 3.4 1.6-6.1-4.9-4 6.3-.4L12 3.4Z"/>', true],
    ['heart', '<path d="M12 20s-7.2-4.4-7.2-9.9A4.2 4.2 0 0 1 12 7.4a4.2 4.2 0 0 1 7.2 2.7C19.2 15.6 12 20 12 20Z"/>', true],
    ['flag', '<path d="M6 20.5V4.5"/><path d="M6 5h12l-3 4 3 4H6"/>', '<path d="M6 20.5V4.5"/><path d="M6 5h12l-3 4 3 4H6Z"/>'],
    ['bookmark', '<path d="M7.5 4.5h9a1 1 0 0 1 1 1V20L12 16l-5.5 4V5.5a1 1 0 0 1 1-1Z"/>', true],
    ['pin', '<path d="M9 4h6l-.8 5 3 3.2H6.8l3-3.2L9 4ZM12 12.2V20"/>'],
    ['tray', `<path d="${trayBody}"/><path d="${trayLine}"/>`, `<path d="${trayBody}"/><path d="${trayLine}" fill="none" ${cut}/>`],
    ['archive', '<rect x="3.5" y="4.5" width="17" height="4.5" rx="1.3"/><path d="M5.5 9v9a1.6 1.6 0 0 0 1.6 1.5h9.8a1.6 1.6 0 0 0 1.6-1.5V9M10 13h4"/>'],
    ['paperplane', '<path d="M20.5 3.5 3.5 10.6l6.4 2.5 2.5 6.4 8.1-16Z"/><path d="m9.9 13.1 10.6-9.6"/>'],
    ['envelope', '<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="m3.6 7.2 8.4 5.8 8.4-5.8"/>'],
    ['bell', '<path d="M6 10a6 6 0 1 1 12 0c0 5.5 2.5 7 2.5 7h-17S6 15.5 6 10Z"/><path d="M10 20.5a2 2 0 0 0 4 0"/>', true],
    ['gear', `<path d="${gear}"/><circle cx="12" cy="12" r="3.1"/>`, `<path fill-rule="evenodd" stroke="none" d="${gear}${gearHole}"/>`],
    ['person', '<circle cx="12" cy="8.2" r="3.9"/><path d="M4.6 20.4a7.4 7.4 0 0 1 14.8 0"/>', '<circle cx="12" cy="8.2" r="4.4" stroke="none"/><path d="M4 21a8 8 0 0 1 16 0Z" stroke="none"/>'],
    ['lock', '<rect x="5" y="10.5" width="14" height="10" rx="2.3"/><path d="M8 10.5V8a4 4 0 0 1 8 0v2.5"/>'],
    ['lightbulb', '<path d="M12 3.5a6 6 0 0 0-3.6 10.8c.7.6 1.1 1.3 1.1 2.2h5c0-.9.4-1.6 1.1-2.2A6 6 0 0 0 12 3.5Z"/><path d="M9.7 19h4.6M10.5 21.3h3"/>', true],
    ['clock', '<circle cx="12" cy="12" r="8.6"/><path d="M12 7.4V12l3.1 1.9"/>'],
    ['calendar', '<rect x="3.5" y="5" width="17" height="15.5" rx="2.6"/><path d="M3.5 10h17M8 3v4M16 3v4"/>'],
    ['timer', '<circle cx="12" cy="13.5" r="7.5"/><path d="M12 13.5V9.6M9.6 3h4.8M12 3v3M18.2 6.6l1.4-1.4"/>'],
    ['folder', '<path d="M3.2 7.6A2.4 2.4 0 0 1 5.6 5.2H9l2 2.4h7.4a2.4 2.4 0 0 1 2.4 2.4v7.4a2.4 2.4 0 0 1-2.4 2.4H5.6a2.4 2.4 0 0 1-2.4-2.4Z"/>', true],
    ['doc-text', '<path d="M7 3.5h6.4L19 9.1V19.5a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1ZM13.2 3.7V9H19M9 13h6M9 16.5h6"/>'],
    ['photo', '<rect x="3.5" y="5" width="17" height="14" rx="2.6"/><circle cx="9" cy="10" r="1.6"/><path d="m4 17 5-4.5 3.4 3 3-2.6L20 17.2"/>'],
    ['camera', '<path d="M4.4 8.6A1.6 1.6 0 0 1 6 7h1.9l1.2-2h5.8l1.2 2H18a1.6 1.6 0 0 1 1.6 1.6v8.8A1.6 1.6 0 0 1 18 19H6a1.6 1.6 0 0 1-1.6-1.6Z"/><circle cx="12" cy="13" r="3.3"/>'],
    ['mic', '<rect x="9" y="3.5" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v2.5"/>'],
    ['grid', rects, true],
    ['list-bullet', `<path d="M9 6.5h11M9 12h11M9 17.5h11"/>${dot(4.8, 6.5, 1.2)}${dot(4.8, 12, 1.2)}${dot(4.8, 17.5, 1.2)}`],
    ['house', '<path d="M4 10.6 12 4l8 6.6V19a1 1 0 0 1-1 1h-4.2v-5.2H9.2V20H5a1 1 0 0 1-1-1v-8.4Z"/>', true],
    ['sparkles', '<path d="M11 4.2 12.9 9l4.8 1.9-4.8 1.9L11 17.6l-1.9-4.8L4.3 10.9 9.1 9 11 4.2ZM18.5 15.5l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7.7-1.8Z"/>'],
    ['repeat', '<path d="M4 9.5a8 8 0 0 1 13.5-4.2L20 7.5M20 4.5v3h-3M20 14.5a8 8 0 0 1-13.5 4.2L4 16.5M4 19.5v-3h3"/>'],
    ['eye', '<path d="M2.6 12S6 5.8 12 5.8 21.4 12 21.4 12 18 18.2 12 18.2 2.6 12 2.6 12Z"/><circle cx="12" cy="12" r="3"/>'],
    ['at', '<circle cx="12" cy="12" r="3.6"/><path d="M15.6 8.6v4.2a2.8 2.8 0 0 0 5.6 0V12a9.2 9.2 0 1 0-3.7 7.4"/>'],
    ['location', '<path d="M20.5 3.5 3.6 10.8l7 2.6 2.6 7.1 7.3-17Z"/>', true],
    ['map-pin', '<path d="M12 21s6.5-5.6 6.5-11a6.5 6.5 0 0 0-13 0c0 5.4 6.5 11 6.5 11Z"/><circle cx="12" cy="10" r="2.4"/>'],
    ['chart-line', '<path d="M4 18.5 9.2 12l3.6 3.6 7.2-9M15.2 6.6H20v4.8"/>'],
    ['chart-bar', '<path d="M5 19.5v-7M10 19.5v-13M15 19.5v-9M20 19.5v-11" stroke-width="3"/>'],

    // —— 天气
    ['sun', '<circle cx="12" cy="12" r="4.2"/><path d="M12 2.8v2.2M12 19v2.2M2.8 12H5M19 12h2.2M5.5 5.5 7 7M17 17l1.5 1.5M18.5 5.5 17 7M7 17l-1.5 1.5"/>'],
    ['sun-min', '<circle cx="12" cy="12" r="3"/><path d="M12 5v1M12 18v1M5 12h1M18 12h1M7 7l.7.7M16.3 16.3l.7.7M17 7l-.7.7M7.7 16.3 7 17"/>'],
    ['moon', '<path d="M20 14.2A8.5 8.5 0 0 1 9.8 4 8.5 8.5 0 1 0 20 14.2Z"/>', true],
    ['cloud', '<path d="M7.2 18.5h9.6a4 4 0 0 0 .6-7.95 5.6 5.6 0 0 0-10.7-.9A4.5 4.5 0 0 0 7.2 18.5Z"/>', true],
    // 太阳和云可以用 --fd-icon-a / --fd-icon-b 分别上色
    ['cloud-sun', '<g style="stroke:var(--fd-icon-a,currentColor)"><circle cx="8.4" cy="8.6" r="2.9"/><path d="M8.4 2.8v1M2.6 8.6h1M4.3 4.5l.7.7M12.5 4.5l-.7.7"/></g><path style="stroke:var(--fd-icon-b,currentColor)" d="M9.8 20.2h7.4a3.5 3.5 0 0 0 .4-7 4.8 4.8 0 0 0-9 .9 3.1 3.1 0 0 0 1.2 6.1Z"/>'],
    ['cloud-rain', '<path d="M7.2 15.2h9.6a3.9 3.9 0 0 0 .6-7.75 5.5 5.5 0 0 0-10.5-.9A4.4 4.4 0 0 0 7.2 15.2Z"/><path d="m8.6 18.2-.9 2.3M12.6 18.2l-.9 2.3M16.6 18.2l-.9 2.3"/>'],
    ['bolt', '<path d="M13.2 2.8 5.6 13.2h5.2l-1 8 7.6-10.4h-5.2l1-8Z"/>', true],
    ['drop', '<path d="M12 3.6s6 6 6 10.2a6 6 0 0 1-12 0c0-4.2 6-10.2 6-10.2Z"/>', true],
    ['wind', '<path d="M3.5 9.5h10.2a2.7 2.7 0 1 0-2.5-3.6M3.5 14h14a2.8 2.8 0 1 1-2.6 3.8M3.5 11.8h6.3"/>'],
    ['thermometer', '<path d="M10 14.3V5.6a2 2 0 0 1 4 0v8.7a4 4 0 1 1-4 0Z"/><path d="M12 9v7.3"/>'],
    ['snowflake', '<path d="M12 3v18M4.2 7.5l15.6 9M19.8 7.5l-15.6 9M9.6 4.6 12 7l2.4-2.4M9.6 19.4 12 17l2.4 2.4"/>'],
    ['flame', '<path d="M12 3c.6 3.1-3.7 5.3-3.7 9.4a3.7 3.7 0 0 0 1.9 3.2c-.2-1.9.6-3.4 1.9-4.5 1.5 1.4 3.4 2.4 3.4 5A4.2 4.2 0 0 1 12 20.5a6.6 6.6 0 0 1-6.6-6.6C5.4 9.6 10 8 12 3Z"/>', true],

    // —— 媒体与设备
    ['volume', '<path d="M4 9.6v4.8h3.4l4.6 3.6V6L7.4 9.6H4Z"/><path d="M15.4 9.2a4 4 0 0 1 0 5.6M18 6.6a7.6 7.6 0 0 1 0 10.8"/>'],
    ['music-note', '<path d="M9 17.5V6.4l10-2v10.7"/><circle cx="6.8" cy="17.6" r="2.3"/><circle cx="16.8" cy="15.3" r="2.3"/>'],
    ['wifi', `<path d="M2.8 9.3a13.2 13.2 0 0 1 18.4 0M5.9 12.5a8.8 8.8 0 0 1 12.2 0M9 15.7a4.4 4.4 0 0 1 6 0"/>${dot(12, 19, 1.3)}`],
    ['bluetooth', '<path d="m7 7.5 10 9-5 4.5V3l5 4.5-10 9"/>'],
    ['airplane', '<path d="M21 12.6 13.5 9V4.2a1.5 1.5 0 0 0-3 0V9L3 12.6v1.6l7.5-2.1v4.4L8.6 18v1.5l3.4-.8 3.4.8V18l-1.9-1.5v-4.4l7.5 2.1v-1.6Z"/>'],
    ['antenna', '<path d="M5 18v-3M10 18v-6M15 18V8.5M20 18V5" stroke-width="2.6"/>'],
    ['battery', '<rect x="2.8" y="7.5" width="16.4" height="9" rx="2.6"/><path d="M21.4 10.4v3.2"/>'],
    ['flashlight', '<path d="M8 3.5h8v3.8l-1.6 2.7v9.5a1 1 0 0 1-1 1h-2.8a1 1 0 0 1-1-1V10L8 7.3V3.5ZM8 7h8"/>'],
    ['window', '<rect x="4" y="3.8" width="16" height="16.4" rx="2.2"/><path d="M12 3.8v16.4M4 12h16"/>'],
    ['phone', '<rect x="7" y="2.8" width="10" height="18.4" rx="2.6"/><path d="M11 18.4h2"/>'],
    ['watch', '<rect x="7.5" y="6.5" width="9" height="11" rx="2.8"/><path d="M9.5 6.5 10.2 3h3.6l.7 3.5M9.5 17.5 10.2 21h3.6l.7-3.5"/>'],
    ['headphones', '<path d="M4.5 14v-2a7.5 7.5 0 0 1 15 0v2"/><rect x="3.5" y="13" width="4" height="7" rx="1.8"/><rect x="16.5" y="13" width="4" height="7" rx="1.8"/>'],
    ['reply', '<path d="M9.5 7 4.5 12l5 5"/><path d="M5 12h8.5A6 6 0 0 1 19.5 18v1.5"/>'],
    ['calculator', '<rect x="5" y="3.5" width="14" height="17" rx="2.5"/><path d="M8.5 8h7M9 12.5h.01M12 12.5h.01M15 12.5h.01M9 16.5h.01M12 16.5h.01M15 16.5h.01"/>'],
  ];

  // 纯实心的图形：播放控制
  const SOLID = [
    ['play-fill', '<path d="M7.6 5.3v13.4a1 1 0 0 0 1.52.85l10.7-6.7a1 1 0 0 0 0-1.7L9.12 4.45a1 1 0 0 0-1.52.85Z"/>'],
    ['pause-fill', '<rect x="6.2" y="4.6" width="4.2" height="14.8" rx="1.3"/><rect x="13.6" y="4.6" width="4.2" height="14.8" rx="1.3"/>'],
    ['forward-fill', '<path d="M3.4 6.3v11.4a.9.9 0 0 0 1.4.75l8.2-5.7a.9.9 0 0 0 0-1.5L4.8 5.55a.9.9 0 0 0-1.4.75ZM12 6.3v11.4a.9.9 0 0 0 1.4.75l8.2-5.7a.9.9 0 0 0 0-1.5l-8.2-5.7A.9.9 0 0 0 12 6.3Z"/>'],
    ['backward-fill', '<g transform="translate(24 0) scale(-1 1)"><path d="M3.4 6.3v11.4a.9.9 0 0 0 1.4.75l8.2-5.7a.9.9 0 0 0 0-1.5L4.8 5.55a.9.9 0 0 0-1.4.75ZM12 6.3v11.4a.9.9 0 0 0 1.4.75l8.2-5.7a.9.9 0 0 0 0-1.5l-8.2-5.7A.9.9 0 0 0 12 6.3Z"/></g>'],
  ];

  // 同一个属性只能写一次（重复的属性会被浏览器丢掉），所以用参数覆盖而不是追加
  const sym = (id, body, { fill = 'none', stroke = 'currentColor' } = {}) =>
    `<symbol id="fd-i-${id}" viewBox="0 0 24 24" fill="${fill}" stroke="${stroke}" stroke-linecap="round" stroke-linejoin="round">${body}</symbol>`;

  const names = [];
  let html = '';
  for (const [id, body, fill] of ICONS) {
    html += sym(id, body);
    names.push(id);
    if (fill) {
      html += sym(`${id}-fill`, typeof fill === 'string' ? fill : body, { fill: 'currentColor' });
      names.push(`${id}-fill`);
    }
  }
  for (const [id, body] of SOLID) {
    html += sym(id, body, { fill: 'currentColor', stroke: 'none' });
    names.push(id);
  }

  (window.FD = window.FD || {}).icons = names;

  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" ' +
    `style="position:absolute;inline-size:0;block-size:0;overflow:hidden">${html}</svg>`;
  const insert = () => document.body.insertAdjacentHTML('afterbegin', svg);
  if (document.body) insert();
  else document.addEventListener('DOMContentLoaded', insert, { once: true });
})();
