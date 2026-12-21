(() => {
  'use strict';

  const params = new URLSearchParams(location.hash.slice(1));
  const host = params.get('host');
  const channel = params.get('channel');
  if (parent === window || !host || !channel) return;
  const { port1, port2 } = new MessageChannel();
  let pending;
  let sequence = 0;

  port1.onmessage = ({ data }) => {
    if (!pending || data.id !== pending.id) return;
    const { resolve, reject, timer } = pending;
    pending = undefined;
    clearTimeout(timer);
    if (data.ok) resolve(data.rows);
    else reject(new Error(data.error));
  };

  // The host binds this port to the opening frame, connection and registry revision.
  Object.defineProperty(window, 'svodPluginUi', {
    value: Object.freeze({
      permissions: Object.freeze(JSON.parse(atob(document.currentScript.dataset.permissions))),
      query(name, variant, args) {
        if (pending) return Promise.reject(new Error('Дождитесь ответа на предыдущий запрос.'));
        return new Promise((resolve, reject) => {
          const id = ++sequence;
          const timer = setTimeout(() => {
            pending = undefined;
            reject(new Error('Плагин не ответил вовремя.'));
          }, 30000);
          pending = { id, resolve, reject, timer };
          try {
            port1.postMessage({ id, name, variant, args });
          } catch (error) {
            clearTimeout(timer);
            pending = undefined;
            reject(error);
          }
        });
      },
    }),
  });

  parent.postMessage({ type: 'svod-plugin-ui:ready', channel }, host, [port2]);
})();
