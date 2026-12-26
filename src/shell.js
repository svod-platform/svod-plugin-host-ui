/* global csrf */

const $ = id => document.getElementById(id);
const api = '/api/v1';
const list = $('connections');
const loginForm = $('login-form');
const factorForm = $('factor-form');
const restartLogin = $('restart-login');
let user;
let catalog;
let opened;
let sessionEpoch = 0;
let refreshTimer;

function announce(message = '') {
  $('status').textContent = message;
  $('status').hidden = !message;
}

async function request(path, { signal, body, method = body === undefined ? 'GET' : 'POST' } = {}) {
  const headers = new Headers();
  if (body !== undefined) headers.set('Content-Type', 'application/json');
  if (csrf && method !== 'GET') {
    const [cookie, header] = csrf;
    const prefix = `${cookie}=`;
    const token = document.cookie.split('; ').find(item => item.startsWith(prefix));
    if (token) headers.set(header, token.slice(prefix.length));
  }
  const response = await fetch(api + path, {
    method, signal, headers, credentials: 'same-origin', cache: 'no-store', body: JSON.stringify(body),
  });
  if (!response.ok) throw Object.assign(new Error(`HTTP ${response.status}`), { status: response.status });
  return response;
}

function closeFrame(message = '') {
  if (opened) {
    opened.controller.abort();
    opened.stream?.close();
    opened.port?.close();
    clearTimeout(opened.timer);
    opened.frame?.remove();
    opened = undefined;
  }
  list.querySelector('[aria-current]')?.removeAttribute('aria-current');
  $('close').hidden = true;
  $('view-title').textContent = 'Plugin interface';
  $('view-empty').hidden = false;
  $('view-empty').textContent = message || 'Select a connection from the list.';
}

function resetLogin() {
  loginForm.reset();
  factorForm.reset();
  factorForm.hidden = true;
  loginForm.hidden = false;
}

function signOut(message) {
  ++sessionEpoch;
  clearTimeout(refreshTimer);
  closeFrame();
  user = catalog = undefined;
  list.replaceChildren();
  $('workspace').hidden = $('account').hidden = true;
  $('sign-in').hidden = false;
  resetLogin();
  if (message) loginForm.elements.login.focus();
  announce(message);
}

function renderCatalog(next) {
  if (opened && (opened.revision !== next.revision || !next.connections.some(item =>
    item.id === opened.id && JSON.stringify(item.permissions) === opened.permissions))) {
    closeFrame('The connection has changed or is no longer available. Open the interface again.');
  }
  const changed = !catalog || catalog.revision !== next.revision ||
    catalog.connections.length !== next.connections.length ||
    next.connections.some((item, index) => item.id !== catalog.connections[index].id);
  catalog = next;
  if (!changed) return;

  const focusId = list.contains(document.activeElement) ? document.activeElement.dataset.connection : undefined;
  list.replaceChildren(...next.connections.map(item => {
    const row = document.createElement('li');
    const button = document.createElement('button');
    button.className = 'host-connection';
    button.type = 'button';
    button.dataset.connection = item.id;
    if (opened?.id === item.id) button.setAttribute('aria-current', 'true');
    const title = document.createElement('strong');
    title.textContent = item.id;
    const meta = document.createElement('span');
    meta.textContent = `${item.package} · ${item.version}`;
    button.append(title, meta);
    button.addEventListener('click', () => openFrame(catalog.connections.find(c => c.id === item.id), button));
    row.append(button);
    return row;
  }));
  $('empty-list').hidden = next.connections.length !== 0;
  if (focusId) [...list.querySelectorAll('button')].find(button => button.dataset.connection === focusId)?.focus();
}

async function refreshCatalog() {
  clearTimeout(refreshTimer);
  const epoch = sessionEpoch;
  try {
    const response = await request('/ui/connections');
    const next = await response.json();
    if (epoch !== sessionEpoch) return;
    if (user.uid !== next.uid) {
      signOut('The user has changed. Log in again.');
      return;
    }
    renderCatalog(next);
    if ($('status').dataset.catalogError) {
      delete $('status').dataset.catalogError;
      announce();
    }
  } catch (error) {
    if (epoch !== sessionEpoch) return;
    if (error.status === 401) signOut('Session expired. Log in again.');
    else if (error.status !== 409) {
      closeFrame('Interface closed: access could not be verified.');
      catalog = undefined;
      list.replaceChildren();
      $('empty-list').hidden = true;
      $('status').dataset.catalogError = 'true';
      announce('Failed to load the connection list.');
    }
  } finally {
    if (epoch === sessionEpoch) refreshTimer = setTimeout(refreshCatalog, 2000);
  }
}

async function loadSession() {
  try {
    user = await (await request('/me')).json();
  } catch (error) {
    if (error.status !== 401) {
      signOut('Failed to verify the session.');
      return;
    }
    signOut();
    return;
  }
  $('sign-in').hidden = true;
  $('identity').textContent = user.name || user.username;
  $('workspace').hidden = $('account').hidden = false;
  announce();
  await refreshCatalog();
}

async function submitLogin(event) {
  event.preventDefault();
  const form = event.currentTarget;
  const factor = form === factorForm;
  const secret = factor ? form.elements.code : form.elements.password;
  const button = form.querySelector('button[type="submit"]');
  if (button.disabled) return;
  button.disabled = true;
  if (factor) restartLogin.disabled = true;
  announce();
  try {
    const pending = request(factor ? '/auth/login/totp' : '/auth/login', {
      body: factor ? { code: secret.value.trim() } : {
        username: form.elements.login.value,
        password: secret.value,
      },
    });
    secret.value = '';
    const response = await pending;
    if (!factor && (await response.json()).twoFactorRequired) {
      loginForm.hidden = true;
      factorForm.hidden = false;
      factorForm.elements.code.focus();
      return;
    }
    await loadSession();
    if (user) {
      resetLogin();
      $('logout').focus();
    }
  } catch (error) {
    announce(error.status === 401
      ? (factor ? 'Incorrect code or sign-in expired.' : 'Incorrect username or password.')
      : error.status === 429 ? 'Too many login attempts. Try again shortly.' : 'Failed to log in.');
    secret.focus();
  } finally {
    button.disabled = false;
    if (factor) restartLogin.disabled = false;
  }
}

loginForm.addEventListener('submit', submitLogin);
factorForm.addEventListener('submit', submitLogin);
restartLogin.addEventListener('click', () => {
  resetLogin();
  loginForm.elements.login.focus();
  announce();
});

$('logout').addEventListener('click', async () => {
  const button = $('logout');
  button.disabled = true;
  closeFrame();
  try {
    await request('/auth/logout', { method: 'POST' });
    signOut('You have logged out.');
  } catch (error) {
    if (error.status === 401) signOut();
    else announce('Failed to end the session.');
  } finally {
    button.disabled = false;
  }
});

$('close').addEventListener('click', () => {
  const button = list.querySelector('[aria-current]');
  closeFrame();
  button?.focus();
});

function openFrame(item, button) {
  closeFrame();
  const session = {
    id: item.id,
    uid: user.uid,
    permissions: JSON.stringify(item.permissions),
    subscriptions: new Map(),
    inflight: 0,
    deliveries: 0,
    revision: catalog.revision,
    controller: new AbortController(),
    endpoint: `/ui/connections/${encodeURIComponent(item.id)}`,
    channel: Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join(''),
  };
  opened = session;
  button.setAttribute('aria-current', 'true');
  $('view-title').textContent = item.id;
  $('close').hidden = false;
  $('view-empty').textContent = 'Loading interface…';
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.referrerPolicy = 'no-referrer';
  frame.title = `Connection interface ${item.id}`;
  frame.hidden = true;
  const handshake = new URLSearchParams({ host: location.origin, channel: session.channel });
  frame.src = `${api}${session.endpoint}/document?revision=${session.revision}#${handshake}`;
  session.frame = frame;
  session.timer = setTimeout(() => closeFrame('Failed to open the interface. Check access and connection status.'), 8000);
  $('frame-container').append(frame);
}

window.addEventListener('message', event => {
  const session = opened;
  if (!session?.frame || session.port || event.source !== session.frame.contentWindow || event.origin !== 'null' ||
      event.data?.type !== 'svod-plugin-ui:ready' || event.data.channel !== session.channel || event.ports.length !== 1) return;
  clearTimeout(session.timer);
  session.port = event.ports[0];
  session.port.onmessage = ({ data }) => dispatch(session, data);
  $('view-empty').hidden = true;
  session.frame.hidden = false;
});

async function invoke(session, operation) {
  const { uid, revision } = session;
  let path = `${session.endpoint}/invoke`;
  let body = { uid, revision, operation };
  if (operation.op === 'query') {
    path = `${session.endpoint}/query`;
    body = { uid, revision, name: operation.name, variant: operation.variant, args: operation.args };
  } else if (operation.op === 'command') {
    if (typeof operation.name !== 'string' || !/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(operation.name)) {
      throw Object.assign(new Error('Invalid command name.'), { status: 400 });
    }
    path = `${session.endpoint}/commands/${operation.name}`;
    body = { uid, revision, payload: operation.payload };
  } else if (operation.op === 'graphql') {
    path = `${session.endpoint}/graphql`;
    const { query, operationName, variables } = operation.request || {};
    body = { uid, revision, query, operationName, variables };
  }
  const result = await request(path, { signal: session.controller.signal, body });
  return result.json();
}

function failStream(session, error) {
  if (opened !== session) return;
  if (error?.status === 401) signOut('Session expired. Log in again.');
  else closeFrame('Subscription interrupted. Reopen the interface to refresh the data.');
}

function streamEvents(session, instance) {
  const filter = new URLSearchParams({ source: session.id, instance });
  const stream = new EventSource(`${api}/events?${filter}`);
  session.stream = stream;
  stream.addEventListener('reset', () => failStream(session));
  stream.onerror = () => {
    if (stream.readyState === EventSource.CLOSED && session.stream === stream) failStream(session);
  };
  stream.onmessage = ({ data }) => {
    if (opened !== session || stream !== session.stream) return;
    const { eventId, kind, origin } = JSON.parse(data);
    if (origin?.source !== session.id || origin.instance !== instance) return;
    const { topic, version } = origin;
    const key = `${topic}:${version}`;
    const subscription = session.subscriptions.get(key);
    if (!subscription) return;
    if (session.deliveries >= 64) return failStream(session);
    // SSE checks the audience. Recheck the frame's user and revision before forwarding the hint.
    session.deliveries++;
    session.delivery = session.delivery.then(async () => {
      if (opened !== session || session.subscriptions.get(key) !== subscription) return;
      const active = await invoke(session, subscription);
      if (opened === session && active === instance && session.subscriptions.get(key) === subscription) {
        session.port.postMessage({ event: { eventId, kind, origin: { source: session.id, instance, topic, version } } });
      }
    }).catch(error => failStream(session, error)).finally(() => session.deliveries--);
  };
}

async function subscription(session, { subscribe, topic, version }) {
  if (typeof topic !== 'string' || topic.length > 128 || !Number.isSafeInteger(version)) return;
  const key = `${topic}:${version}`;
  if (!subscribe) {
    session.subscriptions.delete(key);
    if (!session.subscriptions.size) {
      session.stream?.close();
      session.stream = undefined;
    }
    return;
  }
  if (session.subscriptions.has(key)) return;
  if (session.subscriptions.size >= 32) return failStream(session);
  const check = { op: 'events', topic, version };
  session.subscriptions.set(key, check);
  try {
    const instance = await invoke(session, check);
    if (opened !== session || session.subscriptions.get(key) !== check || session.stream) return;
    session.delivery = Promise.resolve();
    streamEvents(session, instance);
  } catch (error) {
    if (session.subscriptions.get(key) === check) failStream(session, error);
  }
}

const errors = {
  400: ['bad_request', 'Check the request parameters.'],
  401: ['unauthorized', 'Session expired.'],
  403: ['forbidden', 'Access denied.'],
  404: ['not_found', 'Operation unavailable.'],
  409: ['conflict', 'The data or connection has changed.'],
  413: ['too_large', 'Request too large.'],
  422: ['bad_request', 'Invalid operation.'],
  429: ['rate_limited', 'Too many requests.'],
};

async function dispatch(session, message) {
  if (opened !== session) return;
  if (typeof message?.subscribe === 'boolean') return subscription(session, message);
  if (!Number.isSafeInteger(message?.id)) return;
  const { id, operation } = message;
  const reject = status => {
    const [code, error] = errors[status] || ['unavailable', 'Operation failed.'];
    session.port.postMessage({ id, ok: false, code, error, status });
  };
  if (session.inflight >= 8) return reject(429);
  if (!operation || typeof operation.op !== 'string') return reject(400);
  const { op, target } = operation;
  if (op === 'notify' && (typeof operation.message !== 'string' || !operation.message.trim() ||
      operation.message.length > 512)) return reject(400);
  session.inflight++;
  try {
    const result = await invoke(session, op === 'notify' ? { op } : operation);
    if (opened !== session) return;
    if (op === 'notify') announce(`${session.id}: ${operation.message}`);
    if (op === 'navigate') {
      const button = [...list.querySelectorAll('button')].find(item => item.dataset.connection === target);
      if (!button) return reject(404);
      requestAnimationFrame(() => { if (opened === session) button.click(); });
    }
    session.port.postMessage({ id, ok: true, result });
  } catch (error) {
    if (opened !== session) return;
    if (error.status === 401) signOut('Session expired. Log in again.');
    else reject(error.status || 503);
  } finally {
    session.inflight--;
  }
}

loadSession();
