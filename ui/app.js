'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (s, el = document) => el.querySelector(s);
const h = (tag, attrs = {}, ...kids) => {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') el.className = v;
    else if (k === 'style') el.style.cssText = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (v !== false && v != null) el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...kids.flat().filter((k) => k != null && k !== false));
  return el;
};
const icon = (name, cls = 'i') => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', cls);
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `icons.svg#${name}`);
  svg.append(use);
  return svg;
};

// ---------- persistence (per-device UI prefs only; hosts live in ~/.ssh/config) ----------
const store = {
  get(k, d) { try { return JSON.parse(localStorage.getItem(`hostdeck.${k}`)) ?? d; } catch { return d; } },
  set(k, v) { try { localStorage.setItem(`hostdeck.${k}`, JSON.stringify(v)); } catch { /* private mode */ } },
};

const THEMES = {
  midnight: {
    name: 'Midnight', background: '#0c0c0e', foreground: '#e4e4e7', cursor: '#3ecf8e', cursorAccent: '#0c0c0e',
    selectionBackground: 'rgba(62,207,142,.25)',
    black: '#27272a', red: '#e5675f', green: '#3ecf8e', yellow: '#e0b14a', blue: '#6ea8fe', magenta: '#c49af0', cyan: '#5cc8d7', white: '#d4d4d8',
    brightBlack: '#52525b', brightRed: '#f08a84', brightGreen: '#6ee0ac', brightYellow: '#f0c96e', brightBlue: '#93bdff', brightMagenta: '#d7b7f7', brightCyan: '#86dbe6', brightWhite: '#fafafa',
  },
  graphite: {
    name: 'Graphite', background: '#1b1b1e', foreground: '#d4d4d4', cursor: '#d4d4d4', cursorAccent: '#1b1b1e',
    selectionBackground: 'rgba(255,255,255,.16)',
    black: '#3a3a3f', red: '#d9776f', green: '#9fc97f', yellow: '#d8bb72', blue: '#7fa8d9', magenta: '#b996d0', cyan: '#78bfbf', white: '#c8c8c8',
    brightBlack: '#65656b', brightRed: '#ec958e', brightGreen: '#b8dc9c', brightYellow: '#e9d08f', brightBlue: '#9fc1e8', brightMagenta: '#cfb1e1', brightCyan: '#98d3d3', brightWhite: '#f2f2f2',
  },
  solarized: {
    name: 'Solarized', background: '#002b36', foreground: '#93a1a1', cursor: '#93a1a1', cursorAccent: '#002b36',
    selectionBackground: 'rgba(147,161,161,.22)',
    black: '#073642', red: '#dc322f', green: '#859900', yellow: '#b58900', blue: '#268bd2', magenta: '#d33682', cyan: '#2aa198', white: '#eee8d5',
    brightBlack: '#586e75', brightRed: '#cb4b16', brightGreen: '#93a1a1', brightYellow: '#839496', brightBlue: '#839496', brightMagenta: '#6c71c4', brightCyan: '#93a1a1', brightWhite: '#fdf6e3',
  },
  paper: {
    name: 'Paper', background: '#f6f5f1', foreground: '#2c2c2e', cursor: '#1f7a50', cursorAccent: '#f6f5f1',
    selectionBackground: 'rgba(31,122,80,.18)',
    black: '#2c2c2e', red: '#b4443c', green: '#1f7a50', yellow: '#8a6a12', blue: '#2f5f9e', magenta: '#80499a', cyan: '#1f7480', white: '#c9c7c0',
    brightBlack: '#77756f', brightRed: '#c9584f', brightGreen: '#2a9465', brightYellow: '#a27f1c', brightBlue: '#3d74bb', brightMagenta: '#9659b3', brightCyan: '#278c99', brightWhite: '#1c1c1e',
  },
};

const settings = Object.assign(
  { theme: 'midnight', fontSize: 14, cursorStyle: 'block', cursorBlink: true, copyOnSelect: false, rightClickPaste: true },
  store.get('settings', {}),
);
const meta = Object.assign({ fav: [], recent: {} }, store.get('meta', {})); // recent: alias -> last connect ms
const saveMeta = () => store.set('meta', meta);
const saveSettings = () => store.set('settings', settings);

let hosts = [];
let hostsLoaded = false;
const tabs = [];           // ordered tab objects
const bySession = new Map(); // backend session id -> tab
const pending = new Map();   // output that arrived before open_session returned
let active = null;
let tabSeq = 0;

// ---------- helpers ----------
const hue = (s) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7) % 360;
const initials = (alias) => {
  const parts = alias.split(/[-_.]/).filter(Boolean);
  return (parts.length > 1 ? parts[0][0] + parts[1][0] : alias.slice(0, 2)) || '?';
};
const avatar = (alias) => h('span', { class: 'avatar', style: `--h:${hue(alias)}`, 'aria-hidden': 'true' }, initials(alias));
const addr = (x) => `${x.user ? `${x.user}@` : ''}${x.hostName}${x.port && x.port !== '22' ? `:${x.port}` : ''}`;
const findHost = (alias) => hosts.find((x) => x.alias === alias);
const isFav = (alias) => meta.fav.includes(alias);
const relTime = (t) => {
  const s = (Date.now() - t) / 1000;
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
  return `${Math.floor(s / 86400)}d ago`;
};
const duration = (ms) => {
  const s = Math.floor(ms / 1000);
  const hh = Math.floor(s / 3600), mm = Math.floor((s % 3600) / 60), ss = s % 60;
  return (hh ? `${hh}:${String(mm).padStart(2, '0')}` : `${mm}`) + `:${String(ss).padStart(2, '0')}`;
};

function toast(msg, kind = 'ok') {
  const el = h('div', { class: `toast ${kind}`, role: 'status' }, icon(kind === 'error' ? 'warning-circle' : 'check-circle'), h('span', {}, msg));
  $('#toasts').append(el);
  setTimeout(() => { el.classList.add('out'); setTimeout(() => el.remove(), 180); }, kind === 'error' ? 5000 : 2600);
}

function confirmDialog(title, body, okLabel = 'Delete') {
  const d = $('#confirm');
  $('#confirm-title').textContent = title;
  $('#confirm-body').textContent = body;
  $('#confirm-ok').textContent = okLabel;
  d.showModal();
  return new Promise((resolve) => {
    const done = (v) => { d.close(); cleanup(); resolve(v); };
    const ok = () => done(true);
    const cancel = () => resolve(false);
    const cleanup = () => { $('#confirm-ok').removeEventListener('click', ok); d.removeEventListener('close', cancel); };
    $('#confirm-ok').addEventListener('click', ok);
    d.addEventListener('close', cancel, { once: true });
    $('#confirm-ok').focus();
  });
}

for (const btn of document.querySelectorAll('[data-close]')) btn.addEventListener('click', () => btn.closest('dialog').close());
// click on the backdrop closes a sheet
for (const d of document.querySelectorAll('dialog')) {
  d.addEventListener('mousedown', (e) => { if (e.target === d) d.close(); });
}

// ---------- context menu ----------
function openMenu(anchor, items, onClose) {
  const m = $('#menu');
  m.replaceChildren(...items.map((it) => it === '-' ? h('hr') : h('button', {
    class: it.danger ? 'danger' : '', role: 'menuitem',
    onclick: () => { closeMenu(); it.run(); },
  }, icon(it.icon), it.label)));
  m.hidden = false;
  const isEl = anchor instanceof Element;
  const r = isEl ? anchor.getBoundingClientRect() : { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y };
  let x = isEl ? r.right - m.offsetWidth : r.left;
  let y = r.bottom + 4;
  if (y + m.offsetHeight > innerHeight - 8) y = r.top - m.offsetHeight - 4;
  m.style.left = `${Math.max(8, Math.min(x, innerWidth - m.offsetWidth - 8))}px`;
  m.style.top = `${Math.max(8, y)}px`;
  m._onClose = onClose;
  m.querySelector('button')?.focus();
}
function closeMenu() {
  const m = $('#menu');
  if (m.hidden) return;
  m.hidden = true;
  m._onClose?.();
}
document.addEventListener('mousedown', (e) => { if (!e.target.closest('#menu')) closeMenu(); });

// ---------- host list ----------
async function loadHosts() {
  try {
    hosts = await invoke('list_hosts');
    $('#side-empty').querySelector('p').textContent = 'No hosts yet.';
  } catch (e) {
    hosts = [];
    $('#side-empty').querySelector('p').textContent = `Could not read ~/.ssh/config: ${e}`;
  }
  hostsLoaded = true;
  // drop prefs for hosts that no longer exist
  meta.fav = meta.fav.filter(findHost);
  for (const a of Object.keys(meta.recent)) if (!findHost(a)) delete meta.recent[a];
  saveMeta();
  renderHosts();
}

function hostRow(x, i) {
  const liveTab = tabs.some((t) => t.alias === x.alias && t.state !== 'dead');
  const more = h('button', { class: 'icon-btn sm more', 'aria-label': `More actions for ${x.alias}`, title: 'More' }, icon('dots-three-vertical'));
  const fav = h('button', {
    class: `icon-btn sm fav${isFav(x.alias) ? ' on' : ''}`,
    'aria-label': isFav(x.alias) ? `Unfavorite ${x.alias}` : `Favorite ${x.alias}`,
    'aria-pressed': String(isFav(x.alias)),
    title: 'Favorite',
  }, icon(isFav(x.alias) ? 'star-fill' : 'star'));
  const li = h('li', {
    class: `host${liveTab ? ' live' : ''}`, tabindex: '0', style: `--i:${i}`,
    title: `Double-click to connect: ssh ${x.alias}`,
    ondblclick: () => connect(x.alias),
    onkeydown: (e) => { if (e.key === 'Enter' && e.target === li) connect(x.alias); },
    oncontextmenu: (e) => { e.preventDefault(); hostMenu(x, { x: e.clientX, y: e.clientY }, li); },
  },
  avatar(x.alias),
  h('div', { class: 'host-info' },
    h('div', { class: 'host-name' }, h('span', {}, x.alias), isFav(x.alias) ? icon('star-fill', 'i fav-mark') : null),
    h('div', { class: 'host-addr' }, addr(x))),
  h('div', { class: 'host-actions' }, fav, more));
  fav.addEventListener('click', (e) => { e.stopPropagation(); toggleFav(x.alias); });
  fav.addEventListener('dblclick', (e) => e.stopPropagation());
  more.addEventListener('click', (e) => { e.stopPropagation(); hostMenu(x, more, li); });
  more.addEventListener('dblclick', (e) => e.stopPropagation());
  return li;
}

function hostMenu(x, anchor, li) {
  li.classList.add('menu-open');
  openMenu(anchor, [
    { icon: 'plugs-connected', label: 'Connect', run: () => connect(x.alias) },
    { icon: 'copy', label: 'Copy ssh command', run: () => copyText(`ssh ${x.alias}`, 'Copied ssh command') },
    '-',
    { icon: 'pencil-simple', label: 'Edit', run: () => openForm(x) },
    { icon: 'copy', label: 'Duplicate', run: () => openForm({ ...x, alias: `${x.alias}-copy` }, true) },
    '-',
    { icon: 'trash', label: 'Delete', danger: true, run: () => deleteHost(x) },
  ], () => li.classList.remove('menu-open'));
}

function renderHosts() {
  const favs = hosts.filter((x) => isFav(x.alias));
  const recents = hosts
    .filter((x) => meta.recent[x.alias] && !isFav(x.alias))
    .sort((a, b) => meta.recent[b.alias] - meta.recent[a.alias])
    .slice(0, 5);
  $('#group-fav').hidden = !favs.length;
  $('#group-recent').hidden = !recents.length;
  $('#list-fav').replaceChildren(...favs.map(hostRow));
  $('#list-recent').replaceChildren(...recents.map(hostRow));
  const all = [...hosts].sort((a, b) => a.alias.localeCompare(b.alias));
  $('#list-all').replaceChildren(...all.map(hostRow));
  $('#host-count').textContent = hosts.length || '';
  $('#side-empty').hidden = !hostsLoaded || hosts.length > 0;
  renderWelcome();
}

function renderWelcome() {
  const picks = [...hosts]
    .sort((a, b) => (meta.recent[b.alias] ?? 0) - (meta.recent[a.alias] ?? 0) || isFav(b.alias) - isFav(a.alias))
    .slice(0, 5);
  $('#quick-grid').replaceChildren(
    ...picks.map((x, i) => h('button', { class: 'quick', style: `--i:${i}`, onclick: () => connect(x.alias) },
      avatar(x.alias),
      h('span', { class: 'quick-meta' }, h('strong', {}, x.alias), h('small', {}, addr(x))),
      meta.recent[x.alias] ? h('span', { class: 'when' }, relTime(meta.recent[x.alias])) : null)),
    h('button', { class: 'quick add', style: `--i:${picks.length}`, onclick: () => openForm(null) }, icon('plus'), 'Add a host'),
  );
}

function toggleFav(alias) {
  meta.fav = isFav(alias) ? meta.fav.filter((a) => a !== alias) : [...meta.fav, alias];
  saveMeta();
  renderHosts();
}

async function deleteHost(x) {
  if (!await confirmDialog(`Delete ${x.alias}?`, `This removes the Host block from ~/.ssh/config. The previous file is kept as ~/.ssh/config.bak.`)) return;
  try {
    await invoke('delete_host', { alias: x.alias });
    toast(`Deleted ${x.alias}`);
  } catch (e) {
    toast(String(e), 'error');
  }
  loadHosts();
}

async function copyText(text, msg = 'Copied') {
  try { await navigator.clipboard.writeText(text); toast(msg); } catch { toast('Clipboard unavailable', 'error'); }
}

// ---------- sessions ----------
listen('pty-data', ({ payload: { id, data } }) => {
  const bytes = new Uint8Array(data);
  const t = bySession.get(id);
  if (!t) return void (pending.get(id) ?? pending.set(id, []).get(id)).push(bytes);
  t.term.write(bytes);
  if (t.state === 'connecting') setState(t, 'live');
});

listen('pty-exit', ({ payload: { id, code } }) => {
  const t = bySession.get(id);
  if (!t) return;
  bySession.delete(id);
  t.session = null;
  t.code = code;
  setState(t, 'dead');
  showEnded(t);
  renderHosts();
});

function themeFor(name) {
  const { name: _, ...theme } = THEMES[name] ?? THEMES.midnight;
  return theme;
}

function newTerminal() {
  const term = new Terminal({
    fontFamily: '"JetBrains Mono", "Cascadia Mono", "Ubuntu Mono", Consolas, monospace',
    fontSize: settings.fontSize,
    lineHeight: 1.15,
    cursorBlink: settings.cursorBlink,
    cursorStyle: settings.cursorStyle,
    theme: themeFor(settings.theme),
    scrollback: 10000,
    allowProposedApi: true,
  });
  const fit = new FitAddon.FitAddon();
  const search = new SearchAddon.SearchAddon();
  term.loadAddon(fit);
  term.loadAddon(search);
  search.onDidChangeResults(({ resultIndex, resultCount }) => {
    if (active?.search === search) $('#find-count').textContent = resultCount ? `${resultIndex + 1}/${resultCount}` : 'none';
  });
  return { term, fit, search };
}

function connect(alias) {
  if (!findHost(alias)) return toast(`Unknown host ${alias}`, 'error');
  const { term, fit, search } = newTerminal();
  const pane = h('div', { class: 'pane', style: `background:${THEMES[settings.theme].background}` });
  $('#terms').append(pane);
  term.open(pane);

  const tab = { uid: ++tabSeq, alias, term, fit, search, pane, state: 'connecting', session: null, started: Date.now(), code: null };
  const dot = h('span', { class: 'dot connecting' });
  const close = h('button', { class: 'icon-btn', 'aria-label': `Close ${alias}`, title: 'Close  Ctrl+Shift+W' }, icon('x'));
  tab.el = h('div', {
    class: 'tab', role: 'tab', tabindex: '-1', title: addr(findHost(alias)),
    onclick: () => activate(tab),
    onauxclick: (e) => { if (e.button === 1) closeTab(tab); },
  }, dot, h('span', { class: 'tab-label' }, alias), close);
  tab.dot = dot;
  close.addEventListener('click', (e) => { e.stopPropagation(); closeTab(tab); });
  $('#tabs').append(tab.el);
  tabs.push(tab);

  term.onData((data) => {
    if (tab.session === null) {
      if (tab.state === 'dead' && (data === '\r' || data === 'r')) reconnect(tab);
      return;
    }
    invoke('write_session', { id: tab.session, data }).catch(() => {});
  });
  term.onResize(({ cols, rows }) => {
    if (tab.session !== null) invoke('resize_session', { id: tab.session, cols, rows });
    if (tab === active) updateStatus();
  });
  term.onSelectionChange(() => {
    if (settings.copyOnSelect && term.hasSelection()) navigator.clipboard.writeText(term.getSelection()).catch(() => {});
  });
  pane.addEventListener('contextmenu', (e) => {
    if (!settings.rightClickPaste) return;
    e.preventDefault();
    if (term.hasSelection()) { navigator.clipboard.writeText(term.getSelection()); term.clearSelection(); } else pasteInto(tab);
  });

  meta.recent[alias] = Date.now();
  saveMeta();
  activate(tab);
  start(tab);
  renderHosts();
}

async function start(tab) {
  setState(tab, 'connecting');
  tab.started = Date.now();
  tab.fit.fit();
  try {
    const id = await invoke('open_session', { alias: tab.alias, cols: tab.term.cols, rows: tab.term.rows });
    tab.session = id;
    bySession.set(id, tab);
    for (const b of pending.get(id) ?? []) { tab.term.write(b); setState(tab, 'live'); }
    pending.delete(id);
  } catch (e) {
    tab.term.write(`\x1b[31mCould not start ssh: ${e}\x1b[0m\r\n`);
    tab.code = -1;
    setState(tab, 'dead');
    showEnded(tab);
  }
}

function reconnect(tab) {
  if (tab.state !== 'dead') return;
  tab.endedEl?.remove();
  tab.endedEl = null;
  tab.term.write(`\r\n\x1b[90m── reconnecting to ${tab.alias} ──\x1b[0m\r\n`);
  start(tab);
  tab.term.focus();
}

function setState(tab, state) {
  tab.state = state;
  tab.dot.className = `dot ${state}`;
  tab.el.dataset.state = state;
  if (tab === active) updateStatus();
}

function showEnded(tab) {
  tab.endedEl?.remove();
  const why = tab.code === 0 ? 'Session ended' : tab.code === 255 ? 'Connection failed or dropped' : 'Session ended with an error';
  tab.endedEl = h('div', { class: 'ended', role: 'status' },
    icon('warning-circle'),
    h('div', { class: 'ended-text' }, h('strong', {}, why), h('small', {}, `ssh exited with code ${tab.code}`)),
    h('button', { class: 'btn', onclick: () => closeTab(tab) }, 'Close'),
    h('button', { class: 'btn btn-primary', onclick: () => reconnect(tab) }, icon('arrow-clockwise'), 'Reconnect'));
  tab.pane.append(tab.endedEl);
}

function activate(tab) {
  if (!tab) return;
  active = tab;
  for (const t of tabs) {
    t.pane.classList.toggle('off', t !== tab);
    t.el.classList.toggle('active', t === tab);
    t.el.setAttribute('aria-selected', String(t === tab));
  }
  $('#welcome').hidden = true;
  tab.el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  requestAnimationFrame(() => { tab.fit.fit(); tab.term.refresh(0, tab.term.rows - 1); tab.term.focus(); });
  updateStatus();
}

function closeTab(tab = active) {
  if (!tab) return;
  if (tab.session !== null) { invoke('close_session', { id: tab.session }); bySession.delete(tab.session); }
  const i = tabs.indexOf(tab);
  tabs.splice(i, 1);
  tab.term.dispose();
  tab.pane.remove();
  tab.el.remove();
  if (active === tab) {
    active = null;
    if (tabs.length) activate(tabs[Math.min(i, tabs.length - 1)]);
    else { $('#welcome').hidden = false; closeFind(); updateStatus(); }
  }
  renderHosts();
}

function cycleTab(dir) {
  if (tabs.length < 2) return;
  activate(tabs[(tabs.indexOf(active) + dir + tabs.length) % tabs.length]);
}

async function pasteInto(tab) {
  try {
    const text = await navigator.clipboard.readText();
    if (text) tab.term.paste(text);
  } catch { toast('Clipboard unavailable', 'error'); }
}

function updateStatus() {
  const t = active;
  const label = $('#sb-host-text');
  const dot = $('#sb-host .dot');
  if (!t) {
    label.textContent = hosts.length ? `${hosts.length} host${hosts.length === 1 ? '' : 's'}` : 'No session';
    dot.className = 'dot';
    $('#sb-size').textContent = '';
    $('#sb-time').textContent = '';
    return;
  }
  const x = findHost(t.alias);
  label.textContent = x ? `${t.alias}  ·  ${addr(x)}` : t.alias;
  dot.className = `dot ${t.state}`;
  $('#sb-size').textContent = `${t.term.cols}×${t.term.rows}`;
  $('#sb-time').textContent = t.state === 'live' ? duration(Date.now() - t.started)
    : t.state === 'connecting' ? 'connecting…' : `exited ${t.code}`;
}
setInterval(() => { if (active?.state === 'live') updateStatus(); }, 1000);
new ResizeObserver(() => active?.fit.fit()).observe($('#terms'));

// ---------- find ----------
const findOpts = { decorations: { matchOverviewRuler: '#e0b14a', activeMatchColorOverviewRuler: '#3ecf8e', matchBackground: '#5a4a1e', activeMatchBackground: '#1f6b49' } };
function openFind() {
  if (!active) return;
  $('#findbar').hidden = false;
  const sel = active.term.getSelection();
  if (sel && !sel.includes('\n')) $('#find-input').value = sel;
  $('#find-input').select();
  $('#find-input').focus();
}
function closeFind() {
  $('#findbar').hidden = true;
  active?.search.clearDecorations();
  active?.term.focus();
}
function find(dir) {
  const q = $('#find-input').value;
  if (!active || !q) { $('#find-count').textContent = ''; return; }
  const ok = dir < 0 ? active.search.findPrevious(q, findOpts) : active.search.findNext(q, findOpts);
  if (!ok) $('#find-count').textContent = 'none';
}
$('#find-input').addEventListener('input', () => find(1));
$('#find-input').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') { e.preventDefault(); find(e.shiftKey ? -1 : 1); }
  if (e.key === 'Escape') { e.preventDefault(); closeFind(); }
});
$('#find-next').addEventListener('click', () => find(1));
$('#find-prev').addEventListener('click', () => find(-1));
$('#find-close').addEventListener('click', closeFind);

// ---------- host form ----------
const form = $('#form');
let editing = null; // original alias, null = new
const FIELDS = ['alias', 'hostName', 'user', 'port', 'identityFile'];

function openForm(x, asNew = false) {
  editing = x && !asNew ? x.alias : null;
  $('#form-title').textContent = editing ? `Edit ${x.alias}` : asNew ? 'Duplicate host' : 'New host';
  $('#save').textContent = editing ? 'Save changes' : 'Add host';
  for (const k of FIELDS) form.elements[k].value = x?.[k] ?? '';
  clearErrors();
  renderPreview();
  $('#form-dialog').showModal();
  form.elements.alias.focus();
  form.elements.alias.select();
}

function clearErrors() {
  $('#form-error').textContent = '';
  for (const f of form.querySelectorAll('.field')) f.classList.remove('invalid');
  for (const e of form.querySelectorAll('.err')) e.textContent = '';
}

// Mirrors backend validation for instant feedback; the backend still re-validates.
function validate(v) {
  const errs = {};
  if (!v.alias) errs.alias = 'Required.';
  else if (/[\s*?!#"]/.test(v.alias) || v.alias.startsWith('-')) errs.alias = 'One word, no spaces or * ? ! # " and no leading -.';
  else if (hosts.some((x) => x.alias === v.alias && x.alias !== editing)) errs.alias = 'A host with this alias already exists.';
  if (!v.hostName) errs.hostName = 'Required.';
  if (v.port && !(/^\d+$/.test(v.port) && +v.port >= 1 && +v.port <= 65535)) errs.port = '1–65535.';
  for (const k of FIELDS) if (/["\r\n]/.test(v[k])) errs[k] = 'No quotes or line breaks.';
  return errs;
}

function formValues() {
  return Object.fromEntries(FIELDS.map((k) => [k, form.elements[k].value.trim()]));
}

function renderPreview() {
  const v = formValues();
  const pre = $('#form-preview');
  const q = (s) => (/\s/.test(s) ? `"${s}"` : s);
  const lines = [['Host', v.alias || '…'], ['HostName', v.hostName], ['User', v.user], ['Port', v.port], ['IdentityFile', v.identityFile]]
    .filter(([, val], i) => i < 2 || val);
  pre.replaceChildren(...lines.flatMap(([k, val], i) => [
    i ? '\n    ' : '', h('span', { class: 'k' }, k), ` ${q(val || '…')}`,
  ]));
}

form.addEventListener('input', (e) => {
  renderPreview();
  const field = e.target.closest('.field');
  if (field?.classList.contains('invalid')) {
    const errs = validate(formValues());
    if (!errs[e.target.name]) { field.classList.remove('invalid'); $(`.err[data-for="${e.target.name}"]`, form).textContent = ''; }
  }
});

form.addEventListener('submit', async (e) => {
  e.preventDefault();
  clearErrors();
  const host = formValues();
  const errs = validate(host);
  if (Object.keys(errs).length) {
    for (const [k, msg] of Object.entries(errs)) {
      form.elements[k].closest('.field').classList.add('invalid');
      const slot = $(`.err[data-for="${k}"]`, form);
      if (slot) slot.textContent = msg; else $('#form-error').textContent = msg;
    }
    form.elements[Object.keys(errs)[0]].focus();
    return;
  }
  $('#save').disabled = true;
  try {
    await invoke('save_host', { original: editing, host });
    if (editing && editing !== host.alias) { // carry prefs over a rename
      meta.fav = meta.fav.map((a) => (a === editing ? host.alias : a));
      if (meta.recent[editing]) { meta.recent[host.alias] = meta.recent[editing]; delete meta.recent[editing]; }
      saveMeta();
    }
    $('#form-dialog').close();
    toast(editing ? `Saved ${host.alias}` : `Added ${host.alias}`);
    loadHosts();
  } catch (err) {
    $('#form-error').textContent = String(err);
  } finally {
    $('#save').disabled = false;
  }
});

// ---------- settings ----------
function applySettings() {
  for (const t of tabs) {
    Object.assign(t.term.options, {
      fontSize: settings.fontSize, cursorStyle: settings.cursorStyle, cursorBlink: settings.cursorBlink, theme: themeFor(settings.theme),
    });
    t.pane.style.background = THEMES[settings.theme].background;
    t.fit.fit();
  }
  saveSettings();
  renderSettings();
}

function renderSettings() {
  $('#s-theme').replaceChildren(...Object.entries(THEMES).map(([key, t]) => h('button', {
    type: 'button', class: 'swatch', role: 'radio', 'aria-checked': String(settings.theme === key), 'aria-label': t.name,
    style: `background:${t.background};color:${t.foreground}`,
    onclick: () => { settings.theme = key; applySettings(); },
  }, t.name, h('span', {}, ...[t.red, t.green, t.yellow, t.blue].map((c) => h('i', { style: `background:${c}` }))))));
  $('#s-font').value = settings.fontSize;
  $('#s-font-val').textContent = `${settings.fontSize}px`;
  for (const b of $('#s-cursor').children) b.setAttribute('aria-checked', String(b.dataset.v === settings.cursorStyle));
  $('#s-blink').checked = settings.cursorBlink;
  $('#s-copysel').checked = settings.copyOnSelect;
  $('#s-rclick').checked = settings.rightClickPaste;
}
$('#s-font').addEventListener('input', (e) => { settings.fontSize = +e.target.value; applySettings(); });
$('#s-cursor').addEventListener('click', (e) => { const v = e.target.closest('button')?.dataset.v; if (v) { settings.cursorStyle = v; applySettings(); } });
$('#s-blink').addEventListener('change', (e) => { settings.cursorBlink = e.target.checked; applySettings(); });
$('#s-copysel').addEventListener('change', (e) => { settings.copyOnSelect = e.target.checked; applySettings(); });
$('#s-rclick').addEventListener('change', (e) => { settings.rightClickPaste = e.target.checked; applySettings(); });
function openSettings() { renderSettings(); $('#settings').showModal(); }
$('#settings').addEventListener('close', () => active?.term.focus());

function zoom(delta) {
  settings.fontSize = delta ? Math.min(24, Math.max(10, settings.fontSize + delta)) : 14;
  applySettings();
}

// ---------- command palette ----------
const ACTIONS = [
  { label: 'New host', icon: 'plus', keys: '', run: () => openForm(null) },
  { label: 'Settings', icon: 'gear-six', keys: 'Ctrl ,', run: openSettings },
  { label: 'Find in terminal', icon: 'magnifying-glass', keys: 'Ctrl Shift F', when: () => active, run: openFind },
  { label: 'Reconnect', icon: 'arrow-clockwise', keys: 'Ctrl Shift R', when: () => active?.state === 'dead', run: () => reconnect(active) },
  { label: 'Duplicate tab', icon: 'copy', keys: 'Ctrl Shift D', when: () => active, run: () => connect(active.alias) },
  { label: 'Close tab', icon: 'x', keys: 'Ctrl Shift W', when: () => active, run: () => closeTab() },
  { label: 'Toggle sidebar', icon: 'sidebar-simple', keys: 'Ctrl Shift B', run: () => toggleSidebar() },
  { label: 'Reload hosts from ~/.ssh/config', icon: 'clock-counter-clockwise', keys: '', run: () => loadHosts().then(() => toast('Hosts reloaded')) },
];
let paletteItems = [];
let paletteSel = 0;

// Fuzzy subsequence match; returns score (higher is better) and matched indexes, or null.
function fuzzy(q, s) {
  if (!q) return { score: 0, idx: [] };
  const lq = q.toLowerCase(), ls = s.toLowerCase();
  const at = ls.indexOf(lq);
  if (at >= 0) return { score: 100 - at - (s.length - q.length) * 0.1 + (at === 0 ? 50 : 0), idx: [...Array(q.length)].map((_, i) => at + i) };
  const idx = [];
  let j = 0;
  for (let i = 0; i < ls.length && j < lq.length; i++) if (ls[i] === lq[j]) { idx.push(i); j++; }
  return j === lq.length ? { score: 20 - (idx.at(-1) - idx[0]) * 0.5, idx } : null;
}
const highlight = (s, idx) => {
  const set = new Set(idx);
  return [...s].map((c, i) => (set.has(i) ? h('mark', {}, c) : c));
};

function openPalette(prefill = '') {
  closeMenu();
  $('#palette-input').value = prefill;
  renderPalette();
  $('#palette').showModal();
  $('#palette-input').focus();
}
$('#palette').addEventListener('close', () => active?.term.focus());

function renderPalette() {
  const q = $('#palette-input').value.trim();
  const hostOpts = hosts.map((x) => {
    const m = fuzzy(q, x.alias) ?? (q && fuzzy(q, addr(x)) ? { score: 5, idx: [] } : null);
    return m && { kind: 'host', x, m, sort: m.score + (isFav(x.alias) ? 3 : 0) + (meta.recent[x.alias] ? 2 : 0) };
  }).filter(Boolean).sort((a, b) => b.sort - a.sort || (meta.recent[b.x.alias] ?? 0) - (meta.recent[a.x.alias] ?? 0));
  const actOpts = ACTIONS.filter((a) => !a.when || a.when()).map((a) => {
    const m = fuzzy(q, a.label);
    return m && { kind: 'action', a, m };
  }).filter(Boolean).sort((a, b) => b.m.score - a.m.score);

  paletteItems = [...hostOpts, ...actOpts];
  paletteSel = 0;
  const list = $('#palette-list');
  const rows = [];
  if (hostOpts.length) rows.push(h('li', { class: 'group', role: 'presentation' }, 'Connect'));
  hostOpts.forEach((o, i) => rows.push(h('li', { class: 'opt', role: 'option', id: `opt-${i}`, 'data-i': i },
    avatar(o.x.alias),
    h('div', { class: 'opt-main' }, h('div', {}, highlight(o.x.alias, o.m.idx)), h('small', {}, addr(o.x))),
    isFav(o.x.alias) ? icon('star-fill') : null)));
  if (actOpts.length) rows.push(h('li', { class: 'group', role: 'presentation' }, 'Actions'));
  actOpts.forEach((o, k) => {
    const i = hostOpts.length + k;
    rows.push(h('li', { class: 'opt', role: 'option', id: `opt-${i}`, 'data-i': i },
      h('span', { class: 'op-icon' }, icon(o.a.icon)),
      h('div', { class: 'opt-main' }, highlight(o.a.label, o.m.idx)),
      o.a.keys ? h('kbd', {}, o.a.keys) : null));
  });
  list.replaceChildren(...rows);
  $('#palette-empty').hidden = paletteItems.length > 0;
  selectPalette(0);
}

function selectPalette(i) {
  if (!paletteItems.length) return;
  paletteSel = (i + paletteItems.length) % paletteItems.length;
  for (const el of $('#palette-list').querySelectorAll('.opt')) el.setAttribute('aria-selected', String(+el.dataset.i === paletteSel));
  $(`#opt-${paletteSel}`)?.scrollIntoView({ block: 'nearest' });
  $('#palette-input').setAttribute('aria-activedescendant', `opt-${paletteSel}`);
}

function runPalette(i = paletteSel) {
  const o = paletteItems[i];
  if (!o) return;
  $('#palette').close();
  if (o.kind === 'host') connect(o.x.alias); else o.a.run();
}

$('#palette-input').addEventListener('input', renderPalette);
$('#palette-input').addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown') { e.preventDefault(); selectPalette(paletteSel + 1); }
  else if (e.key === 'ArrowUp') { e.preventDefault(); selectPalette(paletteSel - 1); }
  else if (e.key === 'Enter') { e.preventDefault(); runPalette(); }
});
$('#palette-list').addEventListener('mousemove', (e) => { const o = e.target.closest('.opt'); if (o && +o.dataset.i !== paletteSel) selectPalette(+o.dataset.i); });
$('#palette-list').addEventListener('click', (e) => { const o = e.target.closest('.opt'); if (o) runPalette(+o.dataset.i); });

// ---------- sidebar ----------
function toggleSidebar(force) {
  const collapsed = $('#app').classList.toggle('collapsed', force);
  $('#expand').hidden = !collapsed;
  store.set('sidebarCollapsed', collapsed);
  setTimeout(() => active?.fit.fit(), 240);
}
$('#collapse').addEventListener('click', () => toggleSidebar(true));
$('#expand').addEventListener('click', () => toggleSidebar(false));
if (store.get('sidebarCollapsed', false)) toggleSidebar(true);

$('#search-trigger').addEventListener('click', () => openPalette());
$('#new-tab').addEventListener('click', () => openPalette());
$('#add').addEventListener('click', () => openForm(null));
$('#open-settings').addEventListener('click', openSettings);

// ---------- global shortcuts (capture phase so the terminal never sees them) ----------
window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !$('#menu').hidden) { closeMenu(); return; }
  const ctrl = e.ctrlKey || e.metaKey;
  if (!ctrl || e.altKey) return;
  const inDialog = document.querySelector('dialog[open]');
  const k = e.code;
  let handled = true;
  if (e.shiftKey) {
    if (k === 'KeyP' || k === 'KeyT') inDialog ? (handled = false) : openPalette();
    else if (k === 'KeyW') closeTab();
    else if (k === 'KeyF') openFind();
    else if (k === 'KeyR') active && reconnect(active);
    else if (k === 'KeyD') active && connect(active.alias);
    else if (k === 'KeyB') toggleSidebar();
    else if (k === 'KeyC' && active && !inDialog) { if (active.term.hasSelection()) copyText(active.term.getSelection()); }
    else if (k === 'KeyV' && active && !inDialog) pasteInto(active);
    else if (k === 'Tab') cycleTab(-1);
    else if (/^Digit[1-9]$/.test(k)) activate(tabs[+k.slice(5) - 1]);
    else handled = false;
  } else if (k === 'Tab') cycleTab(1);
  else if (k === 'Comma') openSettings();
  else if ((k === 'Equal' || k === 'NumpadAdd') && !inDialog) zoom(1);
  else if ((k === 'Minus' || k === 'NumpadSubtract') && !inDialog) zoom(-1);
  else if ((k === 'Digit0' || k === 'Numpad0') && !inDialog) zoom(0);
  else handled = false;
  if (handled) { e.preventDefault(); e.stopPropagation(); }
}, true);

// ---------- boot ----------
renderSettings();
updateStatus();
loadHosts();
