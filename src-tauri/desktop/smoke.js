window.addEventListener('DOMContentLoaded', () => {
  const timer = setInterval(() => {
    if (document.querySelector('[data-total="0"]') && document.querySelector('.empty')) {
      clearInterval(timer);
      document.title = 'agentdesk-smoke-ok';
    }
  }, 200);
});
