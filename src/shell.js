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
    opened.port?.close();
    clearTimeout(opened.timer);
    opened.frame?.remove();
    opened = undefined;
  }
  list.querySelector('[aria-current]')?.removeAttribute('aria-current');
  $('close').hidden = true;
  $('view-title').textContent = 'Интерфейс плагина';
  $('view-empty').hidden = false;
  $('view-empty').textContent = message || 'Выберите подключение в списке.';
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
    closeFrame('Подключение изменилось или стало недоступно. Откройте интерфейс заново.');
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
      signOut('Пользователь сменился. Войдите снова.');
      return;
    }
    renderCatalog(next);
    if ($('status').dataset.catalogError) {
      delete $('status').dataset.catalogError;
      announce();
    }
  } catch (error) {
    if (epoch !== sessionEpoch) return;
    if (error.status === 401) signOut('Сессия истекла. Войдите снова.');
    else if (error.status !== 409) {
      closeFrame('Интерфейс закрыт: не удалось проверить доступ.');
      catalog = undefined;
      list.replaceChildren();
      $('empty-list').hidden = true;
      $('status').dataset.catalogError = 'true';
      announce('Не удалось загрузить список подключений.');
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
      signOut('Не удалось проверить сессию.');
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
      ? (factor ? 'Код неверный или время входа истекло.' : 'Неверный логин или пароль.')
      : error.status === 429 ? 'Слишком много попыток входа. Попробуйте чуть позже.' : 'Не удалось войти.');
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
    signOut('Вы вышли из системы.');
  } catch (error) {
    if (error.status === 401) signOut();
    else announce('Не удалось завершить сессию.');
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
    revision: catalog.revision,
    controller: new AbortController(),
    endpoint: `/ui/connections/${encodeURIComponent(item.id)}`,
    channel: Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join(''),
  };
  opened = session;
  button.setAttribute('aria-current', 'true');
  $('view-title').textContent = item.id;
  $('close').hidden = false;
  $('view-empty').textContent = 'Загрузка интерфейса…';
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.referrerPolicy = 'no-referrer';
  frame.title = `Интерфейс подключения ${item.id}`;
  frame.hidden = true;
  const handshake = new URLSearchParams({ host: location.origin, channel: session.channel });
  frame.src = `${api}${session.endpoint}/document?revision=${session.revision}#${handshake}`;
  session.frame = frame;
  session.timer = setTimeout(() => closeFrame('Не удалось открыть интерфейс. Проверьте доступ и состояние подключения.'), 8000);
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

async function dispatch(session, message) {
  if (opened !== session || !Number.isSafeInteger(message?.id)) return;
  const { id, name, variant, args } = message;
  const port = session.port;
  if (session.busy || typeof name !== 'string' || typeof variant !== 'string' ||
      !args || typeof args !== 'object' || Array.isArray(args)) {
    port.postMessage({ id, ok: false, error: 'Неверные параметры запроса или предыдущий запрос ещё выполняется.' });
    return;
  }

  session.busy = true;
  try {
    const response = await request(`${session.endpoint}/query`, {
      signal: session.controller.signal,
      body: { name, variant, args, uid: session.uid, revision: session.revision },
    });
    const rows = await response.json();
    if (opened === session) port.postMessage({ id, ok: true, rows });
  } catch (error) {
    if (opened !== session) return;
    if (error.status === 401) signOut('Сессия истекла. Войдите снова.');
    else if (error.status === 409) closeFrame('Подключение или пользователь сменились. Откройте интерфейс заново.');
    else port.postMessage({ id, ok: false, error: ({
      400: 'Проверьте параметры запроса.',
      403: 'Нет доступа к запросу.',
      404: 'Запрос не найден.',
      413: 'Параметры запроса слишком велики.',
    })[error.status] || 'Не удалось выполнить запрос.' });
  } finally {
    session.busy = false;
  }
}

loadSession();
