window.addEventListener('DOMContentLoaded', () => {
  const timer = setInterval(() => {
    // The ledger and the live view have both answered.
    if (document.querySelector('.sub') && document.querySelector('.empty')) {
      clearInterval(timer);
      document.title = 'agentdesk-smoke-ok';
    }
  }, 200);
});
