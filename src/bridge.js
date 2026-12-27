(() => {
  'use strict';

  const params = new URLSearchParams(location.hash.slice(1));
  const host = params.get('host');
  const channel = params.get('channel');
  if (parent === window || !host || !channel) return;
  const bytes = Uint8Array.from(atob(document.currentScript.dataset.context), c => c.charCodeAt(0));
  const { permissions, messages, ...identity } = JSON.parse(new TextDecoder().decode(bytes));
  const { port1, port2 } = new MessageChannel();
  const pending = new Map();
  const subscriptions = new Map();
  const themes = new Set();
  const media = matchMedia('(prefers-color-scheme: dark)');
  const theme = () => media.matches ? 'dark' : 'light';
  media.addEventListener('change', () => themes.forEach(fn => fn(theme())));
  let sequence = 0;

  const failure = (message, code, status = 0) => Object.assign(new Error(message), { code, status });
  function call(operation) {
    if (pending.size >= 8) return Promise.reject(failure('Too many requests.', 'rate_limited', 429));
    const id = ++sequence;
    return new Promise((resolve, reject) => {
      port1.postMessage({ id, operation });
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(failure('The request timed out.', 'timeout'));
      }, 30000);
      pending.set(id, { resolve, reject, timer });
    });
  }

  port1.onmessage = ({ data }) => {
    if (data.event) {
      const event = data.event;
      subscriptions.get(`${event.origin.topic}:${event.origin.version}`)?.forEach(fn => fn(event));
      return;
    }
    const item = pending.get(data.id);
    if (!item) return;
    clearTimeout(item.timer);
    pending.delete(data.id);
    if (data.ok) item.resolve(data.result);
    else item.reject(failure(data.error, data.code, data.status));
  };

  function subscribe(topic, version, listener) {
    if (typeof listener !== 'function' || typeof topic !== 'string' || !Number.isSafeInteger(version) || version < 1) {
      throw failure('Invalid event subscription.', 'bad_request', 400);
    }
    if (!permissions['events.subscribe']) throw failure('Event access denied.', 'forbidden', 403);
    const key = `${topic}:${version}`;
    let listeners = subscriptions.get(key);
    if (!listeners) {
      if (subscriptions.size >= 32) throw failure('Too many event subscriptions.', 'rate_limited', 429);
      listeners = new Set();
      subscriptions.set(key, listeners);
      port1.postMessage({ subscribe: true, topic, version });
    }
    const receive = event => listener(event);
    listeners.add(receive);
    return () => {
      if (listeners.delete(receive) && !listeners.size) {
        subscriptions.delete(key);
        port1.postMessage({ subscribe: false, topic, version });
      }
    };
  }

  const runtime = Object.freeze({
    ...identity,
    query: (name, variant, args) => call({ op: 'query', name, variant, args }),
    command: (name, payload) => call({ op: 'command', name, payload }),
    graphql: request => call({ op: 'graphql', request }),
    events: Object.freeze({ subscribe }),
    jobs: Object.freeze({
      submit: (name, variant, args) => call({ op: 'submit', name, variant, args }),
      cancel: async id => { await call({ op: 'cancel', id }); },
    }),
    settings: Object.freeze({
      get: () => call({ op: 'settings' }),
      update: (revision, values) => call({ op: 'update', revision, values }),
    }),
    permissions: Object.freeze({ can: key => Object.hasOwn(permissions, key) && permissions[key] === true }),
    navigation: Object.freeze({ open: async target => { await call({ op: 'navigate', target }); } }),
    notifications: Object.freeze({ show: async message => { await call({ op: 'notify', message }); } }),
    theme: Object.freeze({ subscribe(listener) {
      listener(theme());
      themes.add(listener);
      return () => themes.delete(listener);
    } }),
    i18n: Object.freeze({ translate: key => Object.hasOwn(messages, key) ? messages[key] : key }),
  });
  Object.defineProperty(window, 'createPluginRuntime', { value: () => runtime });
  parent.postMessage({ type: 'svod-plugin-ui:ready', channel }, host, [port2]);
})();
