/*
 * 组件行为 · 无依赖
 * - data-fd-reveal="目标 ID"：开关控制条件区。目标带 .fd-reveal 时做高度过渡并切换 inert，否则切换 hidden。
 * - data-fd-dialog-open="dialog ID"：打开原生对话框，关闭后焦点回到触发按钮（或 data-fd-return-focus 指定的后备元素）。
 * - data-fd-navbar="大标题 ID"：大标题滚到导航栏下方时给导航栏加 data-scrolled。
 * 全部用事件委托，页面加载之后才渲染出来的内容（框架、模板）也有效。
 * 只有「初始状态」需要看一眼 DOM：新内容渲染后调用 FD.init(容器)，可以重复调用。
 */
(() => {
  if (window.FD && window.FD.components) return;
  const FD = (window.FD = window.FD || {});

  const REVEAL = 'input[type="checkbox"][data-fd-reveal]';
  const NAVBAR = "[data-fd-navbar]";
  const within = (scope, selector) => [
    ...(scope instanceof Element && scope.matches(selector) ? [scope] : []),
    ...scope.querySelectorAll(selector),
  ];

  function syncReveal(control) {
    const panel = document.getElementById(control.dataset.fdReveal);
    if (!panel) return;
    const open = control.checked;
    if (!open && panel.contains(document.activeElement)) control.focus();
    if (panel.classList.contains("fd-reveal")) {
      panel.toggleAttribute("data-open", open);
      panel.inert = !open;
    } else {
      panel.hidden = !open;
    }
  }

  document.addEventListener("change", (event) => {
    if (event.target instanceof Element && event.target.matches(REVEAL)) syncReveal(event.target);
  });

  const dialogTriggers = new WeakMap();

  // close 事件不冒泡，在捕获阶段接住
  document.addEventListener("close", (event) => {
    const dialog = event.target;
    if (!(dialog instanceof HTMLDialogElement) || !dialog.hasAttribute("data-fd-dialog") || dialog.open) return;
    const trigger = dialogTriggers.get(dialog);
    if (!trigger) return;
    dialogTriggers.delete(dialog);
    trigger.focus();
    if (document.activeElement !== trigger && dialog.dataset.fdReturnFocus) {
      document.getElementById(dialog.dataset.fdReturnFocus)?.focus();
    }
  }, true);

  document.addEventListener("click", (event) => {
    if (!(event.target instanceof Element)) return;
    const trigger = event.target.closest("button[data-fd-dialog-open]");
    if (!trigger) return;

    const dialog = document.getElementById(trigger.dataset.fdDialogOpen);
    if (!(dialog instanceof HTMLDialogElement) || !dialog.hasAttribute("data-fd-dialog") || dialog.open) return;

    dialogTriggers.set(dialog, trigger);
    dialog.returnValue = "";
    dialog.showModal();
  });

  // 导航栏：大标题滚到栏下方后，栏上出现材质、发丝线和小标题。
  // 滚动容器可以是整个页面，也可以是页面栈里的 .fd-screen（每个页面自己滚动）。
  function updateNavbar(bar) {
    const title = document.getElementById(bar.dataset.fdNavbar);
    if (!title || !bar.getClientRects().length) return; // 没画出来时量不出尺寸，保持原状
    bar.toggleAttribute("data-scrolled", title.getBoundingClientRect().bottom <= bar.getBoundingClientRect().bottom + 1);
  }

  const pending = new Set();
  let frame = 0;
  const flush = () => {
    frame = 0;
    pending.forEach(updateNavbar);
    pending.clear();
  };
  const schedule = (bars) => {
    for (const bar of bars) pending.add(bar);
    if (!frame && pending.size) frame = requestAnimationFrame(flush);
  };

  // scroll 事件同样不冒泡；整页滚动时 target 就是 document
  document.addEventListener("scroll", (event) => {
    schedule([...document.querySelectorAll(NAVBAR)].filter((bar) => (bar.closest(".fd-screen") || document) === event.target));
  }, { capture: true, passive: true });
  window.addEventListener("resize", () => schedule(document.querySelectorAll(NAVBAR)));

  function init(scope = document) {
    within(scope, REVEAL).forEach(syncReveal);
    within(scope, NAVBAR).forEach(updateNavbar);
  }

  FD.components = { init };
  init();
})();
