'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const opener = window.__TAURI__.opener;

// ================= helpers =================
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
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
const uid = () => Math.random().toString(36).slice(2, 10);
const hue = (s) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7) % 360;
const initials = (alias) => {
  const parts = alias.split(/[-_.]/).filter(Boolean);
  return (parts.length > 1 ? parts[0][0] + parts[1][0] : alias.slice(0, 2)) || '?';
};
const avatar = (alias) => h('span', { class: 'avatar', style: `--h:${hue(nameOf(alias))}`, 'aria-hidden': 'true' }, initials(nameOf(alias)));
const addr = (x) => `${x.user ? `${x.user}@` : ''}${x.hostName}${x.port && x.port !== '22' ? `:${x.port}` : ''}`;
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

function toast(msg, kind = 'ok', action) {
  const el = h('div', { class: `toast ${kind}`, role: 'status' },
    icon(kind === 'error' ? 'warning-circle' : 'check-circle'), h('span', {}, msg),
    action ? h('button', { class: 'toast-act', onclick: () => { action.run(); el.remove(); } }, action.label) : null,
    action?.sticky ? h('button', { class: 'icon-btn sm', 'aria-label': 'Dismiss', onclick: () => el.remove() }, icon('x')) : null);
  $('#toasts').append(el);
  if (!action?.sticky) setTimeout(() => { el.classList.add('out'); setTimeout(() => el.remove(), 180); }, kind === 'error' ? 6000 : action ? 5000 : 2600);
}

function confirmDialog(title, body, okLabel = 'Delete') {
  const d = $('#confirm');
  $('#confirm-title').textContent = title;
  $('#confirm-body').textContent = body;
  $('#confirm-ok').textContent = okLabel;
  d.showModal();
  return new Promise((resolve) => {
    const ok = () => { d.removeEventListener('close', cancel); d.close(); resolve(true); };
    const cancel = () => { $('#confirm-ok').removeEventListener('click', ok); resolve(false); };
    $('#confirm-ok').addEventListener('click', ok, { once: true });
    d.addEventListener('close', cancel, { once: true });
    $('#confirm-ok').focus();
  });
}

for (const btn of $$('[data-close]')) btn.addEventListener('click', () => btn.closest('dialog').close());
for (const d of $$('dialog')) d.addEventListener('mousedown', (e) => { if (e.target === d) d.close(); });

// ---------- context menu ----------
function openMenu(anchor, items, onClose) {
  const m = $('#menu');
  m.replaceChildren(...items.filter(Boolean).map((it) => it === '-' ? h('hr') : h('button', {
    class: it.danger ? 'danger' : '', role: 'menuitem',
    onclick: () => { closeMenu(); it.run(); },
  }, icon(it.icon), it.label, it.keys ? h('kbd', {}, it.keys) : null)));
  m.hidden = false;
  const isEl = anchor instanceof Element;
  const r = isEl ? anchor.getBoundingClientRect() : { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y };
  const x = isEl ? r.right - m.offsetWidth : r.left;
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

// ---------- mini form dialog ----------
// fields: [{ name, label, type: 'text'|'textarea'|'select'|'check'|'seg', options, value, placeholder, help, span }]
function miniForm({ title, sub = '', ok = 'Save', fields, submit }) {
  $('#mini-title').textContent = title;
  $('#mini-sub').textContent = sub;
  $('#mini-ok').textContent = ok;
  $('#mini-error').textContent = '';
  const box = $('#mini-fields');
  box.replaceChildren(...fields.map((f) => {
    const id = `m-${f.name}`;
    let input;
    if (f.type === 'textarea') input = h('textarea', { id, name: f.name, rows: f.rows ?? 3, spellcheck: 'false', placeholder: f.placeholder ?? '' });
    else if (f.type === 'select') input = h('select', { id, name: f.name }, ...f.options.map(([v, l]) => h('option', { value: v }, l)));
    else if (f.type === 'check') {
      return h('label', { class: 'field span-2 check' }, h('input', { type: 'checkbox', id, name: f.name, checked: !!f.value }), h('span', {}, f.label));
    } else if (f.type === 'seg') {
      const seg = h('div', { class: 'seg', role: 'radiogroup', 'data-name': f.name },
        ...f.options.map(([v, l]) => h('button', { type: 'button', role: 'radio', 'data-v': v, 'aria-checked': String(v === f.value) }, l)));
      seg.addEventListener('click', (e) => {
        const b = e.target.closest('button');
        if (b) for (const x of seg.children) x.setAttribute('aria-checked', String(x === b));
      });
      return h('div', { class: `field ${f.span === 1 ? '' : 'span-2'}` }, h('label', {}, f.label), seg);
    } else input = h('input', { id, name: f.name, autocomplete: 'off', spellcheck: 'false', placeholder: f.placeholder ?? '' });
    if (f.type !== 'select' || f.value != null) input.value = f.value ?? '';
    return h('div', { class: `field ${f.span === 1 ? '' : 'span-2'}` },
      h('label', { for: id }, f.label), input,
      f.help ? h('small', { class: 'help' }, f.help) : null);
  }));
  const d = $('#mini');
  d.showModal();
  box.querySelector('input,textarea,select')?.focus();
  return new Promise((resolve) => {
    const form = $('#mini-form');
    const onSubmit = async (e) => {
      e.preventDefault();
      const values = {};
      for (const f of fields) {
        if (f.type === 'check') values[f.name] = form.elements[f.name].checked;
        else if (f.type === 'seg') values[f.name] = $(`[data-name="${f.name}"] [aria-checked="true"]`, form)?.dataset.v ?? '';
        else values[f.name] = form.elements[f.name].value.trim();
      }
      try {
        const out = await submit(values);
        cleanup();
        d.close();
        resolve(out ?? values);
      } catch (err) {
        $('#mini-error').textContent = String(err?.message ?? err);
      }
    };
    const onClose = () => { cleanup(); resolve(null); };
    const cleanup = () => { form.removeEventListener('submit', onSubmit); d.removeEventListener('close', onClose); };
    form.addEventListener('submit', onSubmit);
    d.addEventListener('close', onClose, { once: true });
  });
}

// ================= app state (hostdeck.db via backend) =================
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

const DEFAULTS = {
  settings: { theme: 'midnight', fontSize: 14, cursorStyle: 'block', cursorBlink: true, copyOnSelect: false, rightClickPaste: true, confirmPaste: true, autoReconnect: true, updateCheck: true },
  fav: [], recent: {}, snippets: [], tunnels: [], collapsedGroups: [], sidebarCollapsed: false, view: 'hosts',
  sync: { folder: '', auto: true, syncedAt: 0 },
  // AI agent access (never synced: permissions stay per device)
  agents: { enabled: false, interactive: false, hosts: {} },
};
let S = structuredClone(DEFAULTS);
let saveTimer = null;
// `synced` = this change belongs in the sync bundle (not just view state like the open sidebar tab).
function persist(synced = true) {
  if (synced) S.updatedAt = Date.now();
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    invoke('save_state', { state: S }).catch((e) => toast(`Could not save settings: ${e}`, 'error'));
    if (synced) autoPush();
  }, 250);
}

async function loadState() {
  let loaded = {};
  try { loaded = await invoke('load_state'); } catch (e) { toast(String(e), 'error'); }
  if (!Object.keys(loaded).length) loaded = migrateLocalStorage();
  S = { ...structuredClone(DEFAULTS), ...loaded, settings: { ...DEFAULTS.settings, ...loaded.settings }, sync: { ...DEFAULTS.sync, ...loaded.sync }, agents: { ...DEFAULTS.agents, ...loaded.agents } };
}

// One-time import of prefs from the first version, which used localStorage.
function migrateLocalStorage() {
  const get = (k) => { try { return JSON.parse(localStorage.getItem(`hostdeck.${k}`)); } catch { return null; } };
  const meta = get('meta') ?? {};
  const out = { settings: get('settings') ?? {}, fav: meta.fav ?? [], recent: meta.recent ?? {}, sidebarCollapsed: !!get('sidebarCollapsed') };
  if (get('settings') || get('meta')) persist();
  return out;
}

// ================= hosts =================
let hosts = [];
let hostsLoaded = false;
const findHost = (alias) => hosts.find((x) => x.alias === alias);
const isFav = (alias) => S.fav.includes(alias);
// WSL hosts come as `wsl:<distro>:<alias>` and are read-only (the distro's own ~/.ssh/config)
const wslOf = (alias) => /^wsl:([^:]+):(.+)$/.exec(alias);
const nameOf = (alias) => wslOf(alias)?.[2] ?? alias;
const fullName = (alias) => { const w = wslOf(alias); return w ? `${w[2]} (WSL ${w[1]})` : alias; };
const wslTag = (alias) => { const w = wslOf(alias); return w && h('span', { class: 'tag wsl', title: `From ~/.ssh/config in WSL ${w[1]}` }, w[1]); };
let wslHidden = {}; // distro -> count of hosts identical to a Windows host

async function loadHosts() {
  try {
    hosts = await invoke('list_hosts');
    $('#side-empty p').textContent = 'No hosts yet.';
  } catch (e) {
    hosts = [];
    $('#side-empty p').textContent = `Could not read ~/.ssh/config: ${e}`;
  }
  renderHosts(); // show Windows hosts now; WSL may need seconds to start
  // A WSL host that matches a Windows host (same name, address, user, port) is the same server: show it once
  const same = (w) => hosts.some((x) => x.alias === nameOf(w.alias) && x.hostName === w.hostName && x.user === w.user && x.port === w.port);
  const wsl = await invoke('list_wsl_hosts').catch(() => []);
  wslHidden = {};
  for (const w of wsl.filter(same)) wslHidden[wslOf(w.alias)[1]] = (wslHidden[wslOf(w.alias)[1]] ?? 0) + 1;
  hosts = hosts.concat(wsl.filter((w) => !same(w)));
  hostsLoaded = true;
  S.fav = S.fav.filter(findHost);
  for (const a of Object.keys(S.recent)) if (!findHost(a)) delete S.recent[a];
  persist(false);
  renderHosts();
}

function hostRow(x, i, inWslSection = false) {
  const liveTab = tabs.some((ws) => ws.panes.some((p) => p.alias === x.alias && p.state !== 'dead'));
  const more = h('button', { class: 'icon-btn sm more', 'aria-label': `More actions for ${fullName(x.alias)}`, title: 'More' }, icon('dots-three-vertical'));
  const fav = h('button', {
    class: `icon-btn sm fav${isFav(x.alias) ? ' on' : ''}`,
    'aria-label': isFav(x.alias) ? `Unfavorite ${x.alias}` : `Favorite ${x.alias}`,
    'aria-pressed': String(isFav(x.alias)), title: 'Favorite',
  }, icon(isFav(x.alias) ? 'star-fill' : 'star'));
  const li = h('li', {
    class: `host${liveTab ? ' live' : ''}`, tabindex: '0', style: `--i:${i}`,
    title: `Double-click to connect: ${sshCommand(x.alias)}`,
    ondblclick: () => connect(x.alias),
    onkeydown: (e) => { if (e.key === 'Enter' && e.target === li) connect(x.alias); },
    oncontextmenu: (e) => { e.preventDefault(); hostMenu(x, { x: e.clientX, y: e.clientY }, li); },
  },
  avatar(x.alias),
  h('div', { class: 'host-info' },
    h('div', { class: 'host-name' }, h('span', {}, nameOf(x.alias)), inWslSection ? null : wslTag(x.alias), isFav(x.alias) ? icon('star-fill', 'i fav-mark') : null,
      x.proxyJump ? h('span', { class: 'tag', title: `via ${x.proxyJump}` }, 'jump') : null,
      x.localForwards?.length || x.remoteForwards?.length ? h('span', { class: 'tag', title: 'Has port forwards' }, 'fwd') : null),
    h('div', { class: 'host-addr' }, addr(x))),
  h('div', { class: 'host-actions' }, fav, more));
  for (const b of [fav, more]) b.addEventListener('dblclick', (e) => e.stopPropagation());
  fav.addEventListener('click', (e) => { e.stopPropagation(); toggleFav(x.alias); });
  more.addEventListener('click', (e) => { e.stopPropagation(); hostMenu(x, more, li); });
  return li;
}

function sshCommand(alias) {
  const w = wslOf(alias);
  return w ? `wsl -d ${w[1]} ssh ${w[2]}` : `ssh ${alias}`;
}

function hostMenu(x, anchor, li) {
  li.classList.add('menu-open');
  openMenu(anchor, [
    { icon: 'plugs-connected', label: 'Connect', run: () => connect(x.alias) },
    active && { icon: 'columns', label: 'Connect in split', run: () => split('row', { kind: 'ssh', alias: x.alias }) },
    { icon: 'folder-open', label: 'Browse files', run: () => openFiles(x.alias) },
    { icon: 'copy', label: 'Copy ssh command', run: () => copyText(sshCommand(x.alias), 'Copied ssh command') },
    ...(wslOf(x.alias) ? [] : [
      { icon: 'key', label: 'Install a public key…', run: () => installKeyFlow(x.alias) },
      '-',
      { icon: 'pencil-simple', label: 'Edit', run: () => openForm(x) },
      { icon: 'copy', label: 'Duplicate', run: () => openForm({ ...x, alias: `${x.alias}-copy` }, true) },
      '-',
      { icon: 'trash', label: 'Delete', danger: true, run: () => deleteHost(x) },
    ]),
  ], () => li.classList.remove('menu-open'));
}

function renderHosts() {
  const favs = hosts.filter((x) => isFav(x.alias));
  const recents = hosts.filter((x) => S.recent[x.alias] && !isFav(x.alias))
    .sort((a, b) => S.recent[b.alias] - S.recent[a.alias]).slice(0, 5);
  $('#group-fav').hidden = !favs.length;
  $('#group-recent').hidden = !recents.length;
  $('#list-fav').replaceChildren(...favs.map((x, i) => hostRow(x, i)));
  $('#list-recent').replaceChildren(...recents.map((x, i) => hostRow(x, i)));

  // Windows hosts by group, then one read-only section per WSL distro
  const local = hosts.filter((x) => !wslOf(x.alias));
  const distros = new Map();
  for (const x of hosts) if (wslOf(x.alias)) {
    const d = wslOf(x.alias)[1];
    if (!distros.has(d)) distros.set(d, []);
    distros.get(d).push(x);
  }
  const byName = (a, b) => nameOf(a.alias).localeCompare(nameOf(b.alias));
  const groups = new Map();
  for (const x of local.sort(byName)) {
    const g = x.group || '';
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g).push(x);
  }
  const names = [...groups.keys()].sort((a, b) => (a === '') - (b === '') || a.localeCompare(b));
  const collapsible = (key, title, list, rows) => {
    const collapsed = S.collapsedGroups.includes(key);
    const head = h('button', {
      class: 'group-head', 'aria-expanded': String(!collapsed),
      onclick: () => {
        S.collapsedGroups = collapsed ? S.collapsedGroups.filter((x) => x !== key) : [...S.collapsedGroups, key];
        persist();
        renderHosts();
      },
    }, icon(collapsed ? 'caret-right' : 'caret-down'), h('span', {}, title), h('span', { class: 'count' }, list.length));
    return h('section', { class: 'host-group' }, head, collapsed ? null : h('ul', { class: 'host-list' }, ...rows));
  };
  const hidden = Object.keys(wslHidden).filter((d) => !distros.has(d));
  const sources = distros.size > 0 || hidden.length > 0;
  $('#host-groups').replaceChildren(
    // replaceChildren (unlike h) prints null as text, so spread an empty list instead
    ...(sources && local.length ? [h('h2', { class: 'source-head' }, icon('hard-drives'), 'This PC')] : []),
    ...(sources && names.length === 1 && names[0] === ''
      ? [h('ul', { class: 'host-list' }, ...groups.get('').map((x, i) => hostRow(x, i)))]
      : names.map((g) => collapsible(g, g || (names.length > 1 ? 'Ungrouped' : 'All hosts'), groups.get(g), groups.get(g).map((x, i) => hostRow(x, i))))),
    ...[...[...distros.keys()], ...hidden].sort().map((d) => {
      const list = (distros.get(d) ?? []).sort(byName);
      const key = `wsl:${d}`;
      const collapsed = S.collapsedGroups.includes(key);
      const dup = wslHidden[d];
      return h('section', { class: 'wsl-source' },
        h('h2', { class: 'source-head' }, icon('terminal'), `WSL · ${d}`,
          h('span', { class: 'tag', title: `Edit ~/.ssh/config inside ${d} to change these` }, 'read-only'),
          list.length ? h('button', {
            class: 'icon-btn sm', 'aria-expanded': String(!collapsed), 'aria-label': `${collapsed ? 'Expand' : 'Collapse'} WSL ${d}`,
            onclick: () => {
              S.collapsedGroups = collapsed ? S.collapsedGroups.filter((x) => x !== key) : [...S.collapsedGroups, key];
              persist();
              renderHosts();
            },
          }, icon(collapsed ? 'caret-right' : 'caret-down')) : null),
        collapsed ? null : h('ul', { class: 'host-list' }, ...list.map((x, i) => hostRow(x, i, true))),
        dup ? h('p', { class: 'side-note', title: 'Same name, address, user and port as a host in your Windows ~/.ssh/config' },
          `${dup} same as on this PC, shown once above`) : null);
    }));
  $('#side-empty').hidden = !hostsLoaded || hosts.length > 0;
  for (const [id, values] of [
    ['#group-options', [...new Set(hosts.map((x) => x.group).filter(Boolean))]],
    ['#alias-options', hosts.filter((x) => !wslOf(x.alias)).map((x) => x.alias)],
  ]) $(id).replaceChildren(...values.map((v) => h('option', { value: v })));
  renderWelcome();
  updateStatus();
  if (S.view === 'agents') renderAgents();
}

function renderWelcome() {
  const picks = [...hosts]
    .sort((a, b) => (S.recent[b.alias] ?? 0) - (S.recent[a.alias] ?? 0) || isFav(b.alias) - isFav(a.alias))
    .slice(0, 5);
  $('#quick-grid').replaceChildren(
    ...picks.map((x, i) => h('button', { class: 'quick', style: `--i:${i}`, onclick: () => connect(x.alias) },
      avatar(x.alias),
      h('span', { class: 'quick-meta' }, h('strong', {}, nameOf(x.alias), wslTag(x.alias)), h('small', {}, addr(x))),
      S.recent[x.alias] ? h('span', { class: 'when' }, relTime(S.recent[x.alias])) : null)),
    h('button', { class: 'quick add', style: `--i:${picks.length}`, onclick: () => openForm(null) }, icon('plus'), 'Add a host'),
  );
}

function toggleFav(alias) {
  S.fav = isFav(alias) ? S.fav.filter((a) => a !== alias) : [...S.fav, alias];
  persist();
  renderHosts();
}

async function deleteHost(x) {
  if (!await confirmDialog(`Delete ${x.alias}?`, 'This removes the Host block from ~/.ssh/config. The previous file is kept as ~/.ssh/config.bak.')) return;
  try {
    await invoke('delete_host', { alias: x.alias });
    delete S.agents.hosts[x.alias];
    persist(false);
    toast(`Deleted ${x.alias}`);
  } catch (e) {
    toast(String(e), 'error');
  }
  loadHosts();
}

async function copyText(text, msg = 'Copied') {
  try { await navigator.clipboard.writeText(text); toast(msg); } catch { toast('Clipboard unavailable', 'error'); }
}

// ================= workspaces (tabs) and panes =================
const tabs = [];              // workspaces, in tab order
const bySession = new Map();  // backend session id -> pane
const earlyExit = new Map();  // exit codes that arrived before the spawn call returned
let active = null;            // active workspace
let seq = 0;
const MAX_PANES = 4;

listen('pty-exit', ({ payload }) => onExit(payload));

function onExit({ id, code }) {
  const p = bySession.get(id);
  if (!p) return void earlyExit.set(id, code);
  bySession.delete(id);
  p.session = null;
  p.code = code;
  p.log = null;
  setState(p, 'dead');
  if (p.kind === 'tool') {
    const sent = p.cmd === 'agent_request_run' ? `exit ${code}, output sent to the agent. ` : '';
    p.term.write(`\r\n\x1b[90m[${sent}done — press any key to close]\x1b[0m\r\n`);
    loadKeys();
    return;
  }
  maybeAutoReconnect(p) || showEnded(p);
  renderHosts();
}

function themeFor(name) {
  const { name: _, ...theme } = THEMES[name] ?? THEMES.midnight;
  return theme;
}

function paneLabel(p) {
  return p.kind === 'ssh' ? nameOf(p.alias) : p.kind === 'local' ? 'Local' : p.title;
}

function newWorkspace() {
  const ws = { uid: ++seq, panes: [], focused: null, dir: 'row', broadcast: false, title: '', custom: false };
  ws.el = h('div', { class: 'ws', 'data-n': '0' });
  $('#terms').append(ws.el);
  ws.dot = h('span', { class: 'dot connecting' });
  ws.label = h('span', { class: 'tab-label' });
  const close = h('button', { class: 'icon-btn', 'aria-label': 'Close tab', title: 'Close tab' }, icon('x'));
  ws.tabEl = h('div', {
    class: 'tab', role: 'tab', tabindex: '-1', draggable: 'true',
    onclick: () => activate(ws),
    onauxclick: (e) => { if (e.button === 1) closeWorkspace(ws); },
    oncontextmenu: (e) => { e.preventDefault(); tabMenu(ws, { x: e.clientX, y: e.clientY }); },
  }, ws.dot, h('span', { class: 'bcast-mark', title: 'Typing goes to all panes' }, icon('broadcast')), ws.label, close);
  ws.label.addEventListener('dblclick', (e) => { e.stopPropagation(); renameTab(ws); });
  close.addEventListener('click', (e) => { e.stopPropagation(); closeWorkspace(ws); });
  wireDrag(ws);
  $('#tabs').append(ws.tabEl);
  tabs.push(ws);
  return ws;
}

function addPane(ws, spec) {
  if (ws.panes.length >= MAX_PANES) { toast(`A tab holds up to ${MAX_PANES} panes`, 'error'); return null; }
  const term = new Terminal({
    fontFamily: '"JetBrains Mono", "Cascadia Mono", "Ubuntu Mono", Consolas, monospace',
    fontSize: S.settings.fontSize, lineHeight: 1.15,
    cursorBlink: S.settings.cursorBlink, cursorStyle: S.settings.cursorStyle,
    theme: themeFor(S.settings.theme), scrollback: 10000, allowProposedApi: true,
  });
  const fit = new FitAddon.FitAddon();
  const search = new SearchAddon.SearchAddon();
  term.loadAddon(fit);
  term.loadAddon(search);
  term.loadAddon(new WebLinksAddon.WebLinksAddon((e, uri) => openLink(e, uri)));
  // OSC 8 hyperlinks come from the server; xterm's default handler would window.open any scheme.
  term.options.linkHandler = { activate: (e, uri) => openLink(e, uri), allowNonHttpProtocols: false };
  const el = h('div', { class: 'pane', style: `background:${THEMES[S.settings.theme].background}` });
  const pane = { id: uid(), ws, ...spec, term, fit, search, el, state: 'connecting', session: null, started: Date.now(), code: null, log: null, retries: 0 };
  ws.panes.push(pane);
  ws.el.append(el);
  term.open(el);
  // GPU renderer: far faster than the DOM renderer for busy output (htop, logs, vim).
  // Browsers cap live WebGL contexts, so fall back to the DOM renderer if one is lost.
  try {
    const gl = new WebglAddon.WebglAddon();
    gl.onContextLoss(() => gl.dispose());
    term.loadAddon(gl);
  } catch { /* WebGL unavailable: DOM renderer */ }
  layout(ws);

  search.onDidChangeResults(({ resultIndex, resultCount }) => {
    if (focusedPane()?.search === search) $('#find-count').textContent = resultCount ? `${resultIndex + 1}/${resultCount}` : 'none';
  });
  term.onData((data) => {
    if (pane.session === null) {
      if (pane.state === 'dead') {
        if (pane.kind === 'tool') closePane(pane);
        else if (data === '\r' || data === 'r') reconnect(pane);
      }
      return;
    }
    sendInput(pane, data);
  });
  term.onResize(({ cols, rows }) => {
    if (pane.session !== null) invoke('resize_session', { id: pane.session, cols, rows });
    if (pane === focusedPane()) updateStatus();
  });
  term.onSelectionChange(() => {
    if (S.settings.copyOnSelect && term.hasSelection()) navigator.clipboard.writeText(term.getSelection()).catch(() => {});
  });
  term.textarea?.addEventListener('focus', () => focusPane(pane, false));
  el.addEventListener('mousedown', () => focusPane(pane, false));
  el.addEventListener('contextmenu', (e) => {
    if (!S.settings.rightClickPaste) return;
    e.preventDefault();
    if (term.hasSelection()) { copyText(term.getSelection()); term.clearSelection(); } else pasteInto(pane);
  });

  if (pane.kind === 'ssh') { S.recent[pane.alias] = Date.now(); persist(false); }
  focusPane(pane);
  start(pane);
  renderHosts();
  return pane;
}

// Terminal links are server-controlled text: only http(s), only on Ctrl+click, via the OS browser.
function openLink(e, uri) {
  if (!(e.ctrlKey || e.metaKey)) return toast('Ctrl+click to open links');
  let url;
  try { url = new URL(uri); } catch { return toast('Not a valid link', 'error'); }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return toast(`Blocked ${url.protocol} link`, 'error');
  opener.openUrl(url.href).catch((err) => toast(String(err), 'error'));
}

// Input typed into one pane goes to every pane of the tab while broadcast is on.
function sendInput(pane, data) {
  const targets = pane.ws.broadcast ? pane.ws.panes.filter((p) => p.session !== null) : [pane];
  for (const p of targets) invoke('write_session', { id: p.session, data }).catch(() => {});
}

async function start(pane) {
  setState(pane, 'connecting');
  pane.started = Date.now();
  pane.fit.fit();
  // Output arrives as raw bytes on a channel owned by this pane: no JSON, no global event fan-out.
  const onData = new window.__TAURI__.core.Channel();
  onData.onmessage = (buf) => {
    pane.term.write(new Uint8Array(buf)); // ArrayBuffer (raw) or number[] both work
    if (pane.state === 'connecting') setState(pane, 'live');
  };
  const args = { cols: pane.term.cols, rows: pane.term.rows, onData };
  try {
    const id = pane.kind === 'ssh' ? await invoke('open_session', { alias: pane.alias, ...args })
      : pane.kind === 'local' ? await invoke('open_local', args)
      : await invoke(pane.cmd, { ...pane.args, ...args });
    pane.session = id;
    bySession.set(id, pane);
    if (earlyExit.has(id)) { const code = earlyExit.get(id); earlyExit.delete(id); onExit({ id, code }); }
  } catch (e) {
    pane.term.write(`\x1b[31m${e}\x1b[0m\r\n`);
    pane.code = -1;
    setState(pane, 'dead');
    if (pane.kind !== 'tool') showEnded(pane);
  }
}

function connect(alias, opts = {}) {
  if (!findHost(alias)) return toast(`Unknown host ${alias}`, 'error');
  const ws = newWorkspace();
  addPane(ws, { kind: 'ssh', alias });
  activate(ws);
  return ws;
}

function openLocal() {
  const ws = newWorkspace();
  addPane(ws, { kind: 'local' });
  activate(ws);
}

function openTool(title, cmd, args) {
  const ws = newWorkspace();
  const pane = addPane(ws, { kind: 'tool', title, cmd, args });
  activate(ws);
  return pane;
}

function split(dir, spec) {
  const ws = active;
  if (!ws) return;
  if (ws.kind === 'files') return toast('Split works in terminal tabs', 'error');
  const from = focusedPane();
  spec ??= from?.kind === 'ssh' ? { kind: 'ssh', alias: from.alias } : { kind: 'local' };
  if (ws.panes.length === 1) ws.dir = dir;
  addPane(ws, spec);
  activate(ws);
}

function layout(ws) {
  ws.el.dataset.n = ws.panes.length;
  ws.el.dataset.dir = ws.dir;
  ws.panes.forEach((p, i) => { p.el.style.gridArea = `p${i}`; });
  requestAnimationFrame(() => ws.panes.forEach((p) => p.fit.fit()));
}

const focusedPane = () => active?.focused ?? null;

function focusPane(pane, moveFocus = true) {
  const ws = pane.ws;
  ws.focused = pane;
  for (const p of ws.panes) p.el.classList.toggle('focused', p === pane && ws.panes.length > 1);
  if (moveFocus) pane.term.focus();
  updateTab(ws);
  if (ws === active) updateStatus();
}

function cyclePane(dir) {
  const ws = active;
  if (!ws || ws.panes.length < 2) return;
  const i = ws.panes.indexOf(ws.focused);
  focusPane(ws.panes[(i + dir + ws.panes.length) % ws.panes.length]);
}

function setState(pane, state) {
  pane.state = state;
  pane.el.dataset.state = state;
  if (state === 'live' && Date.now() - pane.started > 10000) pane.retries = 0;
  updateTab(pane.ws);
  if (pane.ws === active) updateStatus();
}

function updateTab(ws) {
  const p = ws.focused;
  if (!p) return;
  ws.dot.className = `dot ${p.state}`;
  ws.label.textContent = ws.custom ? ws.title : ws.panes.length > 1 ? `${paneLabel(p)} +${ws.panes.length - 1}` : paneLabel(p);
  ws.tabEl.title = p.kind === 'ssh' && findHost(p.alias) ? addr(findHost(p.alias)) : paneLabel(p);
  ws.tabEl.classList.toggle('bcast', ws.broadcast);
  ws.el.classList.toggle('bcast', ws.broadcast);
}

function showEnded(pane) {
  pane.endedEl?.remove();
  const why = pane.code === 0 ? 'Session ended' : pane.code === 255 ? 'Connection failed or dropped' : 'Session ended with an error';
  pane.endedEl = h('div', { class: 'ended', role: 'status' },
    icon('warning-circle'),
    h('div', { class: 'ended-text' }, h('strong', {}, why), h('small', {}, pane.kind === 'ssh' ? `ssh exited with code ${pane.code}` : `exit code ${pane.code}`)),
    h('button', { class: 'btn', onclick: () => closePane(pane) }, 'Close'),
    h('button', { class: 'btn btn-primary', onclick: () => reconnect(pane) }, icon('arrow-clockwise'), pane.kind === 'ssh' ? 'Reconnect' : 'Restart'));
  pane.el.append(pane.endedEl);
}

// Retry after a network drop (exit 255) of a session that had been up, with a visible countdown.
function maybeAutoReconnect(pane) {
  if (!S.settings.autoReconnect || pane.kind !== 'ssh' || pane.code !== 255) return false;
  // A quick failure mid-retry (network still down) keeps retrying; a quick failure on first connect does not.
  if ((Date.now() - pane.started < 5000 && !pane.retries) || pane.retries >= 10) return false;
  pane.retries++;
  let left = Math.min(5 * pane.retries, 30);
  const text = h('small', {}, '');
  const tick = () => { text.textContent = `Reconnecting in ${left}s (attempt ${pane.retries} of 10)`; };
  tick();
  pane.endedEl?.remove();
  pane.endedEl = h('div', { class: 'ended', role: 'status' },
    icon('arrow-clockwise'),
    h('div', { class: 'ended-text' }, h('strong', {}, 'Connection dropped'), text),
    h('button', { class: 'btn', onclick: () => { clearInterval(pane.timer); showEnded(pane); } }, 'Cancel'),
    h('button', { class: 'btn btn-primary', onclick: () => { clearInterval(pane.timer); reconnect(pane); } }, 'Now'));
  pane.el.append(pane.endedEl);
  pane.timer = setInterval(() => {
    left--;
    if (left > 0) return tick();
    clearInterval(pane.timer);
    reconnect(pane);
  }, 1000);
  return true;
}

function reconnect(pane) {
  if (pane.state !== 'dead') return;
  clearInterval(pane.timer);
  pane.endedEl?.remove();
  pane.endedEl = null;
  pane.term.write(`\r\n\x1b[90m── reconnecting ${paneLabel(pane)} ──\x1b[0m\r\n`);
  start(pane);
  pane.term.focus();
}

function activate(ws) {
  if (!ws) return;
  active = ws;
  for (const t of tabs) {
    t.el.classList.toggle('off', t !== ws);
    t.tabEl.classList.toggle('active', t === ws);
    t.tabEl.setAttribute('aria-selected', String(t === ws));
  }
  $('#welcome').hidden = true;
  ws.tabEl.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  requestAnimationFrame(() => {
    for (const p of ws.panes) { p.fit.fit(); p.term.refresh(0, p.term.rows - 1); }
    ws.focused?.term.focus();
  });
  updateStatus();
}

function disposePane(p) {
  clearInterval(p.timer);
  if (p.session !== null) { invoke('close_session', { id: p.session }); bySession.delete(p.session); }
  p.term.dispose();
  p.el.remove();
}

function closePane(pane = focusedPane()) {
  if (!pane) return active?.kind === 'files' && closeWorkspace(active);
  const ws = pane.ws;
  if (ws.panes.length === 1) return closeWorkspace(ws);
  const i = ws.panes.indexOf(pane);
  disposePane(pane);
  ws.panes.splice(i, 1);
  layout(ws);
  focusPane(ws.panes[Math.min(i, ws.panes.length - 1)]);
  renderHosts();
}

function closeWorkspace(ws = active) {
  if (!ws) return;
  ws.onClose?.();
  ws.panes.forEach(disposePane);
  const i = tabs.indexOf(ws);
  tabs.splice(i, 1);
  ws.el.remove();
  ws.tabEl.remove();
  if (active === ws) {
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

function renameTab(ws) {
  const input = h('input', { class: 'tab-rename', value: ws.custom ? ws.title : ws.label.textContent, 'aria-label': 'Tab name' });
  ws.label.replaceWith(input);
  input.select();
  const done = (save) => {
    if (save) { ws.title = input.value.trim(); ws.custom = !!ws.title; }
    input.replaceWith(ws.label);
    updateTab(ws);
  };
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') done(true);
    if (e.key === 'Escape') done(false);
  });
  input.addEventListener('blur', () => input.isConnected && done(true));
}

function wireDrag(ws) {
  const el = ws.tabEl;
  el.addEventListener('dragstart', (e) => { e.dataTransfer.effectAllowed = 'move'; el.classList.add('dragging'); wireDrag.dragging = ws; });
  el.addEventListener('dragend', () => {
    el.classList.remove('dragging');
    wireDrag.dragging = null;
    const order = $$('#tabs .tab');
    tabs.sort((a, b) => order.indexOf(a.tabEl) - order.indexOf(b.tabEl));
  });
  el.addEventListener('dragover', (e) => {
    const src = wireDrag.dragging;
    if (!src || src === ws) return;
    e.preventDefault();
    const r = el.getBoundingClientRect();
    el.parentNode.insertBefore(src.tabEl, e.clientX < r.left + r.width / 2 ? el : el.nextSibling);
  });
}

function tabMenu(ws, at) {
  activate(ws);
  const p = ws.focused;
  openMenu(at, [
    { icon: 'text-t', label: 'Rename tab', run: () => renameTab(ws) },
    { icon: 'columns', label: 'Split right', keys: 'Ctrl Shift E', run: () => split('row') },
    { icon: 'rows', label: 'Split down', keys: 'Ctrl Shift O', run: () => split('col') },
    ws.panes.length > 1 && { icon: 'broadcast', label: ws.broadcast ? 'Stop typing in all panes' : 'Type in all panes', keys: 'Ctrl Shift A', run: toggleBroadcast },
    p?.session != null && { icon: 'record', label: p.log ? 'Stop logging' : 'Log output to file', run: () => toggleLog(p) },
    p?.kind === 'ssh' && { icon: 'copy', label: 'Duplicate', keys: 'Ctrl Shift D', run: () => connect(p.alias) },
    '-',
    ws.panes.length > 1 && { icon: 'x', label: 'Close pane', run: () => closePane(p) },
    { icon: 'x', label: 'Close tab', danger: true, run: () => closeWorkspace(ws) },
  ]);
}

function toggleBroadcast() {
  if (!active) return;
  active.broadcast = !active.broadcast;
  updateTab(active);
  updateStatus();
  toast(active.broadcast ? 'Typing goes to every pane in this tab' : 'Broadcast off');
}

async function toggleLog(p = focusedPane()) {
  if (!p || p.session === null) return;
  try {
    if (p.log) {
      await invoke('stop_log', { id: p.session });
      toast('Logging stopped', 'ok', { label: 'Show file', run: () => opener.revealItemInDir(p.lastLog) });
      p.log = null;
    } else {
      p.log = await invoke('start_log', { id: p.session, label: paneLabel(p) });
      p.lastLog = p.log;
      toast('Logging this session to a file', 'ok', { label: 'Show', run: () => opener.revealItemInDir(p.log) });
    }
  } catch (e) { toast(String(e), 'error'); }
  updateStatus();
}

async function pasteInto(pane) {
  try {
    const text = await invoke('read_clipboard').catch(() => navigator.clipboard.readText());
    if (!text) return;
    // Multi-line text runs each line on Enter, unless the shell has bracketed paste on.
    const lines = text.replace(/\r?\n$/, '').split(/\r?\n/);
    if (S.settings.confirmPaste && lines.length > 1 && !pane.term.modes.bracketedPasteMode) {
      const preview = lines.slice(0, 5).join('\n') + (lines.length > 5 ? `\n… (${lines.length - 5} more)` : '');
      const ok = await confirmDialog(`Paste ${lines.length} lines?`, `Each line may run as a command.\n\n${preview}`, 'Paste');
      pane.term.focus();
      if (!ok) return;
    }
    pane.term.paste(text);
  } catch { toast('Clipboard unavailable', 'error'); }
}

function updateStatus() {
  const p = focusedPane();
  const label = $('#sb-host-text');
  const dot = $('#sb-host .dot');
  const running = [...tunnelRuns.values()].filter((r) => r.state === 'up').length;
  $('#sb-tunnels').hidden = !running;
  $('#sb-tunnels span').textContent = `${running} tunnel${running === 1 ? '' : 's'}`;
  const shared = Object.values(S.agents.hosts).filter((a) => a !== 'off').length;
  $('#sb-agents').hidden = !S.agents.enabled;
  $('#sb-agents span').textContent = `Agents · ${shared} host${shared === 1 ? '' : 's'}`;
  $('#sb-rec').hidden = !p?.log;
  $('#sb-bcast').hidden = !active?.broadcast;
  if (!p && active?.kind === 'files') {
    label.textContent = `Files  ·  ${fullName(active.alias)}`;
    dot.className = active.dot.className;
    $('#sb-size').textContent = '';
    $('#sb-time').textContent = '';
    return;
  }
  if (!p) {
    label.textContent = hosts.length ? `${hosts.length} host${hosts.length === 1 ? '' : 's'}` : 'No session';
    dot.className = 'dot';
    $('#sb-size').textContent = '';
    $('#sb-time').textContent = '';
    return;
  }
  const x = p.kind === 'ssh' && findHost(p.alias);
  label.textContent = x ? `${fullName(p.alias)}  ·  ${addr(x)}` : paneLabel(p);
  dot.className = `dot ${p.state}`;
  $('#sb-size').textContent = `${p.term.cols}×${p.term.rows}`;
  $('#sb-time').textContent = p.state === 'live' ? duration(Date.now() - p.started)
    : p.state === 'connecting' ? 'connecting…' : `exited ${p.code}`;
}
setInterval(() => { if (focusedPane()?.state === 'live') updateStatus(); }, 1000);
new ResizeObserver(() => active?.panes.forEach((p) => p.fit.fit())).observe($('#terms'));
$('#sb-rec').addEventListener('click', () => { const p = focusedPane(); if (p?.log) opener.revealItemInDir(p.log); });

// ---------- find ----------
const findOpts = { decorations: { matchOverviewRuler: '#e0b14a', activeMatchColorOverviewRuler: '#3ecf8e', matchBackground: '#5a4a1e', activeMatchBackground: '#1f6b49' } };
function openFind() {
  const p = focusedPane();
  if (!p) return;
  $('#findbar').hidden = false;
  const sel = p.term.getSelection();
  if (sel && !sel.includes('\n')) $('#find-input').value = sel;
  $('#find-input').select();
  $('#find-input').focus();
}
function closeFind() {
  $('#findbar').hidden = true;
  focusedPane()?.search.clearDecorations();
  focusedPane()?.term.focus();
}
function find(dir) {
  const q = $('#find-input').value;
  const p = focusedPane();
  if (!p || !q) { $('#find-count').textContent = ''; return; }
  const ok = dir < 0 ? p.search.findPrevious(q, findOpts) : p.search.findNext(q, findOpts);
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

// ================= host form =================
const form = $('#form');
let editing = null; // original alias, null = new
const TEXT_FIELDS = ['alias', 'group', 'hostName', 'user', 'port', 'identityFile', 'proxyJump', 'serverAliveInterval'];
const LIST_FIELDS = ['localForwards', 'remoteForwards'];

function openForm(x, asNew = false) {
  editing = x && !asNew ? x.alias : null;
  $('#form-title').textContent = editing ? `Edit ${x.alias}` : asNew ? 'Duplicate host' : 'New host';
  $('#save').textContent = editing ? 'Save changes' : 'Add host';
  $('#paste-row').hidden = !!editing;
  $('#paste-ssh').value = '';
  fillForm(x ?? {});
  $('#advanced').open = !!(x?.proxyJump || x?.forwardAgent || x?.serverAliveInterval || x?.localForwards?.length || x?.remoteForwards?.length);
  $('#form-dialog').showModal();
  (editing ? form.elements.alias : $('#paste-ssh')).focus();
}

function fillForm(x) {
  for (const k of TEXT_FIELDS) form.elements[k].value = x[k] ?? '';
  for (const k of LIST_FIELDS) form.elements[k].value = (x[k] ?? []).join('\n');
  for (const b of $('#f-agent').children) b.setAttribute('aria-checked', String(b.dataset.v === (x.forwardAgent ?? '')));
  clearErrors();
  renderPreview();
}
$('#f-agent').addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (!b) return;
  for (const x of $('#f-agent').children) x.setAttribute('aria-checked', String(x === b));
  renderPreview();
});

function clearErrors() {
  $('#form-error').textContent = '';
  for (const f of $$('.field', form)) f.classList.remove('invalid');
  for (const e of $$('.err', form)) e.textContent = '';
}

function formValues() {
  const v = Object.fromEntries(TEXT_FIELDS.map((k) => [k, form.elements[k].value.trim()]));
  for (const k of LIST_FIELDS) v[k] = form.elements[k].value.split('\n').map((s) => s.trim().replace(/\s+/g, ' ')).filter(Boolean);
  v.forwardAgent = $('#f-agent [aria-checked="true"]')?.dataset.v ?? '';
  return v;
}

const FWD = /^(\[?[\w.:*-]+\]?:)?\d{1,5} [\w.\[\]:-]+:\d{1,5}$/;
// Mirrors backend validation for instant feedback; the backend still re-validates.
function validate(v) {
  const errs = {};
  if (!v.alias) errs.alias = 'Required.';
  else if (/[\s*?!#"]/.test(v.alias) || v.alias.startsWith('-')) errs.alias = 'One word, no spaces or * ? ! # " and no leading -.';
  else if (hosts.some((x) => x.alias === v.alias && x.alias !== editing)) errs.alias = 'A host with this alias already exists.';
  if (!v.hostName) errs.hostName = 'Required.';
  else if (!/^[A-Za-z0-9._:\[\]%][A-Za-z0-9._:\[\]%-]*$/.test(v.hostName)) errs.hostName = 'Letters, digits and . _ - : [ ] % only; no leading -.';
  if (v.user && (/^-/.test(v.user) || /[\s'"`$;&|<>(){}*?!#]/.test(v.user))) errs.user = 'One word, no shell characters, no leading -.';
  if (v.proxyJump && v.proxyJump !== 'none' && !v.proxyJump.split(',').every((hop) => /^(ssh:\/\/)?([A-Za-z0-9._][A-Za-z0-9._-]*@)?[A-Za-z0-9._:\[\]%][A-Za-z0-9._:\[\]%-]*$/.test(hop))) {
    errs.proxyJump = '[user@]host[:port], comma-separated for several hops.';
  }
  if (v.port && !(/^\d+$/.test(v.port) && +v.port >= 1 && +v.port <= 65535)) errs.port = '1–65535.';
  if (v.serverAliveInterval && !/^\d+$/.test(v.serverAliveInterval)) errs.serverAliveInterval = 'Seconds, e.g. 30.';
  for (const k of LIST_FIELDS) if (v[k].some((f) => !FWD.test(f))) errs[k] = 'Each line: [bind:]port host:port';
  for (const k of TEXT_FIELDS) if (/["\r\n]/.test(v[k])) errs[k] = 'No quotes or line breaks.';
  return errs;
}

function renderPreview() {
  const v = formValues();
  const q = (s) => (/\s/.test(s) ? `"${s}"` : s);
  const lines = [
    v.group && ['#', `hostdeck: group=${v.group}`],
    ['HostName', v.hostName || '…'], v.user && ['User', v.user], v.port && ['Port', v.port],
    v.identityFile && ['IdentityFile', q(v.identityFile)], v.proxyJump && ['ProxyJump', v.proxyJump],
    v.forwardAgent && ['ForwardAgent', v.forwardAgent], v.serverAliveInterval && ['ServerAliveInterval', v.serverAliveInterval],
    ...v.localForwards.map((f) => ['LocalForward', f]), ...v.remoteForwards.map((f) => ['RemoteForward', f]),
  ].filter(Boolean);
  $('#form-preview').replaceChildren(h('span', { class: 'k' }, 'Host'), ` ${v.alias || '…'}`,
    ...lines.flatMap(([k, val]) => ['\n    ', h('span', { class: k === '#' ? 'c' : 'k' }, k), ` ${val}`]));
}

form.addEventListener('input', (e) => {
  renderPreview();
  const field = e.target.closest('.field');
  if (field?.classList.contains('invalid') && !validate(formValues())[e.target.name]) {
    field.classList.remove('invalid');
    $(`.err[data-for="${e.target.name}"]`, form).textContent = '';
  }
});

form.addEventListener('submit', async (e) => {
  e.preventDefault();
  clearErrors();
  const host = formValues();
  const errs = validate(host);
  if (Object.keys(errs).length) {
    for (const [k, msg] of Object.entries(errs)) {
      form.elements[k]?.closest('.field')?.classList.add('invalid');
      const slot = $(`.err[data-for="${k}"]`, form);
      if (slot) slot.textContent = msg; else $('#form-error').textContent = msg;
      if (LIST_FIELDS.includes(k) || ['proxyJump', 'serverAliveInterval'].includes(k)) $('#advanced').open = true;
    }
    form.elements[Object.keys(errs)[0]]?.focus();
    return;
  }
  $('#save').disabled = true;
  try {
    await invoke('save_host', { original: editing, host });
    if (editing && editing !== host.alias) { // carry prefs over a rename
      S.fav = S.fav.map((a) => (a === editing ? host.alias : a));
      if (S.recent[editing]) { S.recent[host.alias] = S.recent[editing]; delete S.recent[editing]; }
      for (const t of S.tunnels) if (t.alias === editing) t.alias = host.alias;
      if (S.agents.hosts[editing]) { S.agents.hosts[host.alias] = S.agents.hosts[editing]; delete S.agents.hosts[editing]; }
      persist();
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

// Parse `ssh -p 2222 -i key -J bastion user@host` (or ssh://user@host:port) into form values.
function parseSshCommand(cmd) {
  const tok = cmd.trim().split(/\s+/).map((t) => t.replace(/^['"]|['"]$/g, ''));
  if (tok[0] === 'ssh') tok.shift();
  const v = { localForwards: [], remoteForwards: [] };
  const fwd = (s) => {
    const parts = s.split(':');
    return parts.length === 3 ? `${parts[0]} ${parts[1]}:${parts[2]}` : parts.length === 4 ? `${parts[0]}:${parts[1]} ${parts[2]}:${parts[3]}` : s;
  };
  let target = '';
  for (let i = 0; i < tok.length; i++) {
    const t = tok[i];
    const next = () => tok[++i] ?? '';
    if (t === '-p') v.port = next();
    else if (t === '-i') v.identityFile = next();
    else if (t === '-l') v.user = next();
    else if (t === '-J') v.proxyJump = next();
    else if (t === '-A') v.forwardAgent = 'yes';
    else if (t === '-L') v.localForwards.push(fwd(next()));
    else if (t === '-R') v.remoteForwards.push(fwd(next()));
    else if (t === '-o') {
      const [k, val] = next().split('=');
      if (/^port$/i.test(k)) v.port = val;
      if (/^user$/i.test(k)) v.user = val;
      if (/^serveraliveinterval$/i.test(k)) v.serverAliveInterval = val;
      if (/^proxyjump$/i.test(k)) v.proxyJump = val;
    } else if (/^-[46ACKNTXYafgknqstvxy]+$/.test(t)) { /* flags without values */ }
    else if (/^-[BbcDEeFIiLlmOoPpQRSWw]$/.test(t)) next();
    else if (!t.startsWith('-') && !target) target = t;
  }
  const url = target.match(/^ssh:\/\/(?:([^@]+)@)?([^:/]+)(?::(\d+))?/);
  if (url) { v.user ??= url[1]; v.hostName = url[2]; v.port ??= url[3]; }
  else if (target.includes('@')) { [v.user, v.hostName] = [target.slice(0, target.lastIndexOf('@')), target.slice(target.lastIndexOf('@') + 1)]; }
  else v.hostName = target;
  if (!v.hostName) return null;
  const base = /^\d+(\.\d+){3}$/.test(v.hostName) ? `host-${v.hostName.split('.').at(-1)}` : v.hostName.split('.')[0];
  let alias = base.replace(/[^\w.-]/g, '-');
  for (let n = 2; hosts.some((x) => x.alias === alias); n++) alias = `${base}-${n}`;
  v.alias = alias;
  if (v.port === '22') v.port = '';
  return v;
}
$('#paste-fill').addEventListener('click', () => {
  const v = parseSshCommand($('#paste-ssh').value);
  if (!v) return toast('Could not find a host in that command', 'error');
  fillForm({ ...formValues(), ...v, group: form.elements.group.value });
  $('#advanced').open = !!(v.proxyJump || v.localForwards.length || v.remoteForwards.length || v.forwardAgent);
  form.elements.alias.focus();
  form.elements.alias.select();
});
$('#paste-ssh').addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); $('#paste-fill').click(); } });

// ================= snippets =================
function renderSnippets() {
  $('#snippet-empty').hidden = S.snippets.length > 0;
  $('#snippet-list').replaceChildren(...S.snippets.map((s, i) => {
    const more = h('button', { class: 'icon-btn sm', 'aria-label': `Edit ${s.name}`, title: 'Edit' }, icon('pencil-simple'));
    const li = h('li', {
      class: 'item', tabindex: '0', style: `--i:${i}`, title: s.run ? 'Click to run' : 'Click to type (without Enter)',
      onclick: () => runSnippet(s),
      onkeydown: (e) => { if (e.key === 'Enter' && e.target === li) runSnippet(s); },
      oncontextmenu: (e) => { e.preventDefault(); snippetMenu(s, { x: e.clientX, y: e.clientY }); },
    },
    h('span', { class: 'item-icon' }, icon(s.run ? 'play' : 'code')),
    h('div', { class: 'item-main' }, h('div', { class: 'item-title' }, s.name), h('div', { class: 'item-sub mono' }, s.command.split('\n')[0])),
    h('div', { class: 'item-actions' }, more));
    more.addEventListener('click', (e) => { e.stopPropagation(); snippetMenu(s, more); });
    return li;
  }));
}

function snippetMenu(s, at) {
  openMenu(at, [
    { icon: 'play', label: 'Run in focused terminal', run: () => runSnippet(s) },
    { icon: 'copy', label: 'Copy command', run: () => copyText(s.command) },
    { icon: 'pencil-simple', label: 'Edit', run: () => editSnippet(s) },
    '-',
    { icon: 'trash', label: 'Delete', danger: true, run: async () => {
      if (!await confirmDialog(`Delete snippet "${s.name}"?`, s.command)) return;
      S.snippets = S.snippets.filter((x) => x !== s);
      persist();
      renderSnippets();
    } },
  ]);
}

async function editSnippet(s) {
  await miniForm({
    title: s ? 'Edit snippet' : 'New snippet',
    sub: 'Sent to the focused terminal. With "Run", Enter is pressed after it.',
    fields: [
      { name: 'name', label: 'Name', value: s?.name, placeholder: 'Restart nginx' },
      { name: 'command', label: 'Command', type: 'textarea', value: s?.command, placeholder: 'sudo systemctl restart nginx' },
      { name: 'run', label: 'Run (press Enter after sending)', type: 'check', value: s?.run ?? true },
    ],
    submit: (v) => {
      if (!v.name) throw new Error('Give it a name.');
      if (!v.command) throw new Error('Enter a command.');
      if (s) Object.assign(s, v); else S.snippets.push({ id: uid(), ...v });
      persist();
      renderSnippets();
    },
  });
}

function runSnippet(s) {
  const p = focusedPane();
  if (!p || p.session === null) return toast('Open a session first, then run the snippet', 'error');
  const text = s.command.replace(/\r?\n/g, '\r') + (s.run ? '\r' : '');
  sendInput(p, text);
  p.term.focus();
}
$('#add-snippet').addEventListener('click', () => editSnippet(null));

// ================= tunnels =================
const tunnelRuns = new Map(); // saved tunnel id -> { backendId, state: 'up'|'starting'|'error', error }

listen('tunnel-exit', ({ payload: { id, code, error } }) => {
  for (const [tid, r] of tunnelRuns) {
    if (r.backendId !== id) continue;
    const t = S.tunnels.find((x) => x.id === tid);
    if (r.stopping) tunnelRuns.delete(tid);
    else {
      tunnelRuns.set(tid, { state: 'error', error: error || `ssh exited with code ${code}` });
      toast(`Tunnel ${t?.name ?? ''} stopped: ${error || `exit ${code}`}`, 'error');
    }
  }
  renderTunnels();
  updateStatus();
});

async function startTunnel(t) {
  tunnelRuns.set(t.id, { state: 'starting' });
  renderTunnels();
  try {
    const backendId = await invoke('start_tunnel', { alias: t.alias, kind: t.kind, spec: t.spec });
    tunnelRuns.set(t.id, { backendId, state: 'up' });
  } catch (e) {
    tunnelRuns.set(t.id, { state: 'error', error: String(e) });
  }
  renderTunnels();
  updateStatus();
}

function stopTunnel(t) {
  const r = tunnelRuns.get(t.id);
  if (r?.backendId == null) { tunnelRuns.delete(t.id); renderTunnels(); return; }
  r.stopping = true;
  invoke('stop_tunnel', { id: r.backendId });
}

function renderTunnels() {
  $('#tunnel-empty').hidden = S.tunnels.length > 0;
  $('#tunnel-list').replaceChildren(...S.tunnels.map((t, i) => {
    const r = tunnelRuns.get(t.id);
    const on = r && r.state !== 'error';
    const sw = h('input', { type: 'checkbox', role: 'switch', 'aria-label': `Run ${t.name}`, checked: on });
    sw.addEventListener('change', () => (sw.checked ? startTunnel(t) : stopTunnel(t)));
    const [from, to] = t.spec.split(' ');
    const li = h('li', {
      class: `item tunnel ${r?.state ?? 'off'}`, style: `--i:${i}`,
      oncontextmenu: (e) => { e.preventDefault(); tunnelMenu(t, { x: e.clientX, y: e.clientY }); },
    },
    h('span', { class: 'item-icon' }, icon('arrows-left-right')),
    h('div', { class: 'item-main' },
      h('div', { class: 'item-title' }, t.name, t.autostart ? h('span', { class: 'tag' }, 'auto') : null),
      h('div', { class: 'item-sub mono' }, t.kind === 'local' ? `localhost:${from.split(':').at(-1)} → ${t.alias} → ${to}` : `${t.alias}:${from.split(':').at(-1)} → local ${to}`),
      r?.state === 'error' ? h('div', { class: 'item-err' }, r.error) : null),
    sw);
    return li;
  }));
}

function tunnelMenu(t, at) {
  openMenu(at, [
    { icon: 'pencil-simple', label: 'Edit', run: () => editTunnel(t) },
    { icon: 'trash', label: 'Delete', danger: true, run: async () => {
      if (!await confirmDialog(`Delete tunnel "${t.name}"?`, `${t.alias}: ${t.spec}`)) return;
      stopTunnel(t);
      S.tunnels = S.tunnels.filter((x) => x !== t);
      persist();
      renderTunnels();
    } },
  ]);
}

async function editTunnel(t) {
  if (!hosts.length) return toast('Add a host first', 'error');
  await miniForm({
    title: t ? 'Edit tunnel' : 'New tunnel',
    sub: 'Runs ssh -N in the background. Password logins are not supported here; use a key or agent.',
    fields: [
      { name: 'name', label: 'Name', value: t?.name, placeholder: 'Prod database' },
      { name: 'alias', label: 'Through host', type: 'select', options: hosts.map((x) => [x.alias, fullName(x.alias)]), value: t?.alias ?? hosts[0].alias, span: 1 },
      { name: 'kind', label: 'Direction', type: 'seg', options: [['local', 'Local → remote'], ['remote', 'Remote → local']], value: t?.kind ?? 'local', span: 1 },
      { name: 'spec', label: 'Forward', value: t?.spec, placeholder: '5432 localhost:5432', help: 'Local: localPort targetHost:targetPort (target as seen from the server). Remote: remotePort localHost:localPort.' },
      { name: 'autostart', label: 'Start when Hostdeck opens', type: 'check', value: t?.autostart },
    ],
    submit: (v) => {
      if (!v.name) throw new Error('Give it a name.');
      v.spec = v.spec.replace(/\s+/g, ' ');
      if (!FWD.test(v.spec)) throw new Error('Forward must look like: 5432 localhost:5432');
      if (t) { const wasUp = tunnelRuns.has(t.id); Object.assign(t, v); if (wasUp) { stopTunnel(t); setTimeout(() => startTunnel(t), 300); } }
      else S.tunnels.push({ id: uid(), ...v });
      persist();
      renderTunnels();
    },
  });
}
$('#add-tunnel').addEventListener('click', () => editTunnel(null));

// ================= keys & known hosts =================
let keys = [];
let paths = {};

async function loadKeys() {
  try { keys = await invoke('list_keys'); } catch { keys = []; }
  $('#key-empty').hidden = keys.length > 0;
  $('#key-options').replaceChildren(...keys.filter((k) => k.hasPrivate).map((k) => h('option', { value: `~/.ssh/${k.name}` })));
  $('#key-list').replaceChildren(...keys.map((k, i) => {
    const more = h('button', { class: 'icon-btn sm', 'aria-label': `Actions for ${k.name}` }, icon('dots-three-vertical'));
    const li = h('li', { class: 'item', style: `--i:${i}`, oncontextmenu: (e) => { e.preventDefault(); keyMenu(k, { x: e.clientX, y: e.clientY }); } },
      h('span', { class: 'item-icon' }, icon('key')),
      h('div', { class: 'item-main' },
        h('div', { class: 'item-title' }, k.name, h('span', { class: 'tag' }, k.kind || '?'), !k.hasPrivate ? h('span', { class: 'tag warn' }, 'public only') : null),
        h('div', { class: 'item-sub mono', title: k.fingerprint }, k.fingerprint ? k.fingerprint.replace('SHA256:', '').slice(0, 22) + '…' : 'unreadable'),
        k.comment ? h('div', { class: 'item-sub' }, k.comment) : null),
      h('div', { class: 'item-actions' }, more));
    more.addEventListener('click', (e) => { e.stopPropagation(); keyMenu(k, more); });
    return li;
  }));
  loadKnownHosts();
}

function keyMenu(k, at) {
  openMenu(at, [
    { icon: 'copy', label: 'Copy public key', run: async () => copyText(await invoke('read_public_key', { name: k.name }), 'Public key copied') },
    { icon: 'upload-simple', label: 'Install on a host…', run: () => installKeyFlow(null, k.name) },
    { icon: 'folder-open', label: 'Show in folder', run: () => opener.revealItemInDir(`${paths.sshDir}/${k.name}.pub`) },
  ]);
}

async function installKeyFlow(alias, keyName) {
  const pubs = keys.map((k) => [k.name, `${k.name} (${k.kind})`]);
  if (!pubs.length) return toast('No keys yet. Generate one first.', 'error');
  await miniForm({
    title: 'Install a public key',
    sub: 'Appends the key to ~/.ssh/authorized_keys on the server. You may be asked for the password once.',
    ok: 'Install',
    fields: [
      { name: 'alias', label: 'Host', type: 'select', options: hosts.filter((x) => !wslOf(x.alias)).map((x) => [x.alias, x.alias]), value: alias ?? hosts[0]?.alias, span: 1 },
      { name: 'key', label: 'Key', type: 'select', options: pubs, value: keyName ?? pubs[0][0], span: 1 },
    ],
    submit: (v) => openTool(`Install key → ${v.alias}`, 'copy_id_session', { alias: v.alias, key: v.key }),
  });
}

async function generateKeyFlow() {
  await miniForm({
    title: 'Generate an SSH key',
    sub: 'Creates an ed25519 key pair in ~/.ssh. You choose the passphrase in the terminal that opens.',
    ok: 'Generate',
    fields: [
      { name: 'name', label: 'File name', value: keys.some((k) => k.name === 'id_ed25519') ? 'id_ed25519_hostdeck' : 'id_ed25519', help: 'Letters, digits, . _ -' },
      { name: 'comment', label: 'Comment', placeholder: 'laptop-2026', help: 'Shown next to the key on servers.' },
    ],
    submit: (v) => {
      if (!/^[\w][\w.-]*$/.test(v.name)) throw new Error('Use letters, digits, . _ - only.');
      if (keys.some((k) => k.name === v.name)) throw new Error('A key with that name already exists.');
      openTool(`ssh-keygen ${v.name}`, 'keygen_session', { name: v.name, comment: v.comment });
    },
  });
}
$('#gen-key').addEventListener('click', generateKeyFlow);
$('#reveal-ssh').addEventListener('click', () => opener.revealItemInDir(paths.sshConfig));

async function loadKnownHosts() {
  let list = [];
  try { list = await invoke('list_known_hosts'); } catch { /* none */ }
  $('#kh-count').textContent = list.length || '';
  $('#kh-list').replaceChildren(...list.slice(0, 200).map((k) => {
    const host = k.hashed ? null : k.hosts.split(',')[0];
    return h('li', { class: 'item' },
      h('div', { class: 'item-main' },
        h('div', { class: 'item-title mono' }, k.hashed ? 'hashed entry' : k.hosts.split(',').join(', ')),
        h('div', { class: 'item-sub' }, k.keyType)),
      host ? h('button', { class: 'icon-btn sm', 'aria-label': `Forget ${host}`, title: 'Forget this host key', onclick: () => forgetHost(host) }, icon('trash')) : null);
  }));
}

async function forgetHost(host) {
  if (!await confirmDialog(`Forget ${host}?`, 'Removes its saved host key from known_hosts (a copy is kept as known_hosts.old). Use this after a server was rebuilt.', 'Forget')) return;
  try {
    await invoke('remove_known_host', { host });
    toast(`Forgot ${host}`);
  } catch (e) { toast(String(e), 'error'); }
  loadKnownHosts();
}
$('#kh-remove-form').addEventListener('submit', (e) => {
  e.preventDefault();
  const v = $('#kh-remove').value.trim();
  if (v) forgetHost(v);
});

// ================= PuTTY import =================
let importDrafts = [];
async function importPutty() {
  try { importDrafts = await invoke('import_putty'); } catch (e) { return toast(String(e), 'error'); }
  if (!importDrafts.length) return toast('No PuTTY sessions found');
  $('#import-list').replaceChildren(...importDrafts.map((x, i) => {
    const exists = !!findHost(x.alias);
    return h('li', {}, h('label', { class: exists ? 'muted' : '' },
      h('input', { type: 'checkbox', 'data-i': i, checked: !exists, disabled: exists }),
      avatar(x.alias), h('span', { class: 'quick-meta' }, h('strong', {}, x.alias), h('small', {}, exists ? 'already exists' : addr(x)))));
  }));
  $('#import').showModal();
}
$('#import-ok').addEventListener('click', async () => {
  const picked = $$('#import-list input:checked').map((c) => importDrafts[+c.dataset.i]);
  let ok = 0;
  for (const x of picked) {
    try { await invoke('save_host', { original: null, host: x }); ok++; } catch (e) { toast(`${x.alias}: ${e}`, 'error'); }
  }
  $('#import').close();
  toast(`Imported ${ok} host${ok === 1 ? '' : 's'}`);
  loadHosts();
});

// ================= files (SFTP two-pane browser) =================
const fmtSize = (n) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : n < 1073741824 ? `${(n / 1048576).toFixed(1)} MB` : `${(n / 1073741824).toFixed(2)} GB`;
const fmtTime = (s) => {
  if (!s) return '';
  const d = new Date(s * 1000);
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
};
const rjoin = (dir, name) => `${dir.replace(/\/+$/, '')}/${name}`;
const rparent = (dir) => dir.replace(/\/+$/, '').replace(/\/[^/]*$/, '') || '/';

listen('sftp-progress', ({ payload: { transfer, done, total } }) => {
  const row = document.getElementById(`tx-${transfer}`);
  if (!row) return;
  row.querySelector('progress').max = total || 1;
  row.querySelector('progress').value = done;
  row.querySelector('.tx-num').textContent = `${fmtSize(done)} / ${fmtSize(total)}`;
});

function openFiles(alias) {
  if (!findHost(alias)) return toast(`Unknown host ${alias}`, 'error');
  const ws = newWorkspace();
  ws.kind = 'files';
  ws.alias = alias;
  ws.custom = true;
  ws.title = `Files · ${alias}`;
  ws.label.textContent = ws.title;
  ws.dot.className = 'dot connecting';
  ws.el.classList.add('files-ws');
  const fs = ws.files = { id: null, local: { path: '', entries: [] }, remote: { path: '', entries: [] } };
  const panel = (side, title) => {
    const p = fs[side];
    p.pathInput = h('input', { class: 'fp-path', 'aria-label': `${title} path`, spellcheck: 'false', onkeydown: (e) => { if (e.key === 'Enter') navigate(ws, side, p.pathInput.value.trim()); } });
    p.list = h('div', { class: 'fp-list', role: 'grid', 'aria-label': `${title} files`, tabindex: '0' });
    p.list.addEventListener('dragover', (e) => { if (fs.dragging && fs.dragging.side !== side) { e.preventDefault(); p.el.classList.add('drop'); } });
    p.list.addEventListener('dragleave', () => p.el.classList.remove('drop'));
    p.list.addEventListener('drop', (e) => {
      e.preventDefault();
      p.el.classList.remove('drop');
      const d = fs.dragging;
      if (d && d.side !== side) transfer(ws, d.side, d.entry);
    });
    p.list.addEventListener('contextmenu', (e) => {
      if (e.target.closest('.fp-row')) return;
      e.preventDefault();
      openMenu({ x: e.clientX, y: e.clientY }, [
        { icon: 'folder', label: 'New folder', run: () => mkdir(ws, side) },
        { icon: 'arrow-clockwise', label: 'Refresh', run: () => navigate(ws, side, p.path) },
      ]);
    });
    p.el = h('section', { class: `fp ${side}` },
      h('header', { class: 'fp-head' },
        h('span', { class: 'fp-title' }, icon(side === 'local' ? 'hard-drives' : 'cloud-arrow-up'), title),
        h('button', { class: 'icon-btn sm', title: 'Up one folder', 'aria-label': 'Up one folder', onclick: () => up(ws, side) }, icon('arrow-up')),
        p.pathInput,
        h('button', { class: 'icon-btn sm', title: 'New folder', 'aria-label': 'New folder', onclick: () => mkdir(ws, side) }, icon('folder')),
        h('button', { class: 'icon-btn sm', title: 'Refresh', 'aria-label': 'Refresh', onclick: () => navigate(ws, side, p.path) }, icon('arrow-clockwise'))),
      h('div', { class: 'fp-cols' }, h('span', {}, 'Name'), h('span', {}, 'Size'), h('span', {}, 'Modified')),
      p.list);
    return p.el;
  };
  fs.tx = h('div', { class: 'fp-tx', 'aria-live': 'polite' });
  ws.el.append(panel('local', 'This computer'), panel('remote', alias), fs.tx);
  ws.onClose = () => fs.id != null && invoke('sftp_close', { id: fs.id });
  activate(ws);
  fs.remote.list.replaceChildren(...[0, 1, 2, 3].map(() => h('div', { class: 'skeleton row' })));

  (async () => {
    try {
      navigate(ws, 'local', await invoke('local_home'));
      const [id, home] = await invoke('sftp_open', { alias });
      fs.id = id;
      ws.dot.className = 'dot live';
      updateStatus();
      navigate(ws, 'remote', home);
      S.recent[alias] = Date.now();
      persist(false);
    } catch (e) {
      ws.dot.className = 'dot dead';
      updateStatus();
      fs.remote.list.replaceChildren(h('div', { class: 'fp-error' }, icon('warning-circle'), h('p', {}, String(e)),
        h('button', { class: 'btn sm', onclick: () => { closeWorkspace(ws); openFiles(alias); } }, 'Try again')));
    }
  })();
  return ws;
}

async function navigate(ws, side, path) {
  const fs = ws.files;
  const p = fs[side];
  try {
    const entries = side === 'local' ? await invoke('local_list', { path }) : await invoke('sftp_list', { id: fs.id, path });
    p.path = path;
    p.entries = entries;
    p.pathInput.value = path;
    renderPanel(ws, side);
  } catch (e) {
    p.pathInput.value = p.path;
    toast(String(e), 'error');
  }
}

async function up(ws, side) {
  const p = ws.files[side];
  const parent = side === 'local' ? await invoke('local_parent', { path: p.path }) : rparent(p.path);
  if (parent && parent !== p.path) navigate(ws, side, parent);
}

function renderPanel(ws, side) {
  const p = ws.files[side];
  if (!p.entries.length) return p.list.replaceChildren(h('div', { class: 'fp-empty' }, 'Empty folder'));
  p.list.replaceChildren(...p.entries.map((e) => {
    const row = h('div', {
      class: `fp-row${e.dir ? ' dir' : ''}`, role: 'row', tabindex: '-1', draggable: 'true',
      ondblclick: () => openEntry(ws, side, e),
      onkeydown: (ev) => { if (ev.key === 'Enter') openEntry(ws, side, e); if (ev.key === 'Delete') remove(ws, side, e); },
      oncontextmenu: (ev) => { ev.preventDefault(); rowMenu(ws, side, e, { x: ev.clientX, y: ev.clientY }); },
      ondragstart: (ev) => { ws.files.dragging = { side, entry: e }; ev.dataTransfer.effectAllowed = 'copy'; },
      ondragend: () => { ws.files.dragging = null; },
    },
    h('span', { class: 'fp-name' }, icon(e.dir ? 'folder' : 'file'), h('span', {}, e.name), e.link ? h('span', { class: 'tag' }, 'link') : null),
    h('span', { class: 'fp-size' }, e.dir ? '' : fmtSize(e.size)),
    h('span', { class: 'fp-time' }, fmtTime(e.mtime)));
    row.addEventListener('click', () => { for (const r of $$('.fp-row.sel', p.list)) r.classList.remove('sel'); row.classList.add('sel'); });
    return row;
  }));
}

async function openEntry(ws, side, e) {
  const p = ws.files[side];
  if (!e.dir) return transfer(ws, side, e);
  const path = side === 'local' ? await invoke('local_join', { dir: p.path, name: e.name }) : rjoin(p.path, e.name);
  navigate(ws, side, path);
}

function rowMenu(ws, side, e, at) {
  openMenu(at, [
    e.dir ? { icon: 'folder-open', label: 'Open', run: () => openEntry(ws, side, e) }
      : { icon: side === 'local' ? 'upload-simple' : 'download-simple', label: side === 'local' ? `Upload to ${fullName(ws.alias)}` : 'Download to this computer', run: () => transfer(ws, side, e) },
    side === 'remote' && !e.dir && { icon: 'download-simple', label: 'Download to…', run: () => saveAs(ws, e) },
    { icon: 'text-t', label: 'Rename', run: () => rename(ws, side, e) },
    { icon: 'copy', label: 'Copy path', run: async () => copyText(side === 'local' ? await invoke('local_join', { dir: ws.files.local.path, name: e.name }) : rjoin(ws.files.remote.path, e.name), 'Path copied') },
    side === 'remote' && '-',
    side === 'remote' && { icon: 'trash', label: 'Delete', danger: true, run: () => remove(ws, side, e) },
  ]);
}

function txRow(ws, label) {
  const id = uid();
  const row = h('div', { class: 'tx', id: `tx-${id}` }, h('span', { class: 'tx-name' }, label), h('progress', { value: 0, max: 1 }), h('span', { class: 'tx-num mono' }, 'starting…'));
  ws.files.tx.append(row);
  return { id, row };
}

// shortcut: single files only; folders would need a recursive walk, add when asked for.
async function transfer(ws, fromSide, e, localTarget) {
  const fs = ws.files;
  if (e.dir) return toast('Folder transfers are not supported yet. Zip it first.', 'error');
  if (fs.id == null) return toast('Not connected', 'error');
  const down = fromSide === 'remote';
  const { id, row } = txRow(ws, `${down ? '↓' : '↑'} ${e.name}`);
  try {
    if (down) {
      const local = localTarget ?? await invoke('local_join', { dir: fs.local.path, name: e.name });
      await invoke('sftp_download', { id: fs.id, remote: rjoin(fs.remote.path, e.name), local, transfer: id });
      if (!localTarget) navigate(ws, 'local', fs.local.path);
    } else {
      const local = await invoke('local_join', { dir: fs.local.path, name: e.name });
      await invoke('sftp_upload', { id: fs.id, local, remote: rjoin(fs.remote.path, e.name), transfer: id });
      navigate(ws, 'remote', fs.remote.path);
    }
    row.classList.add('ok');
    setTimeout(() => row.remove(), 2500);
  } catch (err) {
    row.classList.add('err');
    row.querySelector('.tx-num').textContent = String(err);
    setTimeout(() => row.remove(), 8000);
  }
}

async function uploadPaths(ws, paths) {
  const fs = ws.files;
  for (const local of paths) {
    const name = local.split(/[\\/]/).pop();
    const { id, row } = txRow(ws, `↑ ${name}`);
    try {
      await invoke('sftp_upload', { id: fs.id, local, remote: rjoin(fs.remote.path, name), transfer: id });
      row.classList.add('ok');
      setTimeout(() => row.remove(), 2500);
    } catch (err) {
      row.classList.add('err');
      row.querySelector('.tx-num').textContent = String(err);
      setTimeout(() => row.remove(), 8000);
    }
  }
  navigate(ws, 'remote', fs.remote.path);
}

async function saveAs(ws, e) {
  const local = await window.__TAURI__.dialog.save({ defaultPath: e.name });
  if (local) transfer(ws, 'remote', e, local);
}

async function mkdir(ws, side) {
  const fs = ws.files;
  await miniForm({
    title: 'New folder', ok: 'Create',
    fields: [{ name: 'name', label: 'Name', placeholder: 'backups' }],
    submit: async ({ name }) => {
      if (!name || /[\\/]/.test(name)) throw new Error('Enter a folder name without slashes.');
      if (side === 'remote') await invoke('sftp_mkdir', { id: fs.id, path: rjoin(fs.remote.path, name) });
      else throw new Error('Create local folders in your file manager.');
      navigate(ws, side, fs[side].path);
    },
  });
}

async function rename(ws, side, e) {
  const fs = ws.files;
  if (side === 'local') return toast('Rename local files in your file manager', 'error');
  await miniForm({
    title: `Rename ${e.name}`, ok: 'Rename',
    fields: [{ name: 'name', label: 'New name', value: e.name }],
    submit: async ({ name }) => {
      if (!name || /\//.test(name)) throw new Error('Enter a name without slashes.');
      await invoke('sftp_rename', { id: fs.id, from: rjoin(fs.remote.path, e.name), to: rjoin(fs.remote.path, name) });
      navigate(ws, side, fs.remote.path);
    },
  });
}

async function remove(ws, side, e) {
  if (side !== 'remote') return;
  if (!await confirmDialog(`Delete ${e.name}?`, e.dir ? 'Only empty folders can be deleted.' : `This deletes the file on ${ws.alias}. It cannot be undone.`)) return;
  try {
    await invoke('sftp_remove', { id: ws.files.id, path: rjoin(ws.files.remote.path, e.name), dir: e.dir });
    navigate(ws, side, ws.files.remote.path);
  } catch (err) { toast(String(err), 'error'); }
}

// Files dropped from the OS file manager upload into the open remote folder.
window.__TAURI__.webview?.getCurrentWebview?.().onDragDropEvent?.((ev) => {
  const ws = active;
  if (ev.payload.type !== 'drop' || ws?.kind !== 'files' || ws.files.id == null) return;
  uploadPaths(ws, ev.payload.paths);
});

function pickFilesHost() {
  openPalette('');
  $('#palette-input').placeholder = 'Browse files on which host?';
  filesPick = true;
  renderPalette();
}
let filesPick = false;

// ================= sync =================
let syncUnlocked = false;
let syncTimer = null;
const SYNCED = ['snippets', 'tunnels', 'settings', 'fav', 'collapsedGroups'];
const syncDoc = () => ({ updatedAt: S.updatedAt ?? Date.now(), ...Object.fromEntries(SYNCED.map((k) => [k, S[k]])) });

function renderSync() {
  $('#sync-folder').textContent = S.sync.folder || 'No folder chosen';
  $('#sync-unlock-form').hidden = !S.sync.folder || syncUnlocked;
  $('#sync-actions').hidden = !syncUnlocked;
  $('#s-autosync').checked = S.sync.auto;
  $('#sync-status').textContent = S.sync.syncedAt ? `Last synced ${relTime(S.sync.syncedAt)}` : 'Not synced yet';
}

$('#sync-choose').addEventListener('click', async () => {
  const folder = await window.__TAURI__.dialog.open({ directory: true, title: 'Choose a sync folder' });
  if (!folder) return;
  S.sync.folder = folder;
  syncUnlocked = false;
  await invoke('sync_lock');
  persist(false);
  renderSync();
});

$('#sync-unlock-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  try {
    const existed = await invoke('sync_unlock', { folder: S.sync.folder, passphrase: $('#sync-pass').value });
    $('#sync-pass').value = '';
    syncUnlocked = true;
    if (existed) await syncPull(true); else await syncPush();
    toast(existed ? 'Sync unlocked' : 'Sync started: created an encrypted file in that folder');
  } catch (err) { toast(String(err), 'error'); }
  renderSync();
});

async function syncPush() {
  await invoke('sync_push', { folder: S.sync.folder, doc: syncDoc() });
  S.sync.syncedAt = Date.now();
  persist(false);
  renderSync();
}

// auto: take the remote copy only when it is newer than ours
async function syncPull(auto = false) {
  const doc = await invoke('sync_pull', { folder: S.sync.folder });
  if (!doc) return syncPush();
  if (auto && (doc.updatedAt ?? 0) <= (S.updatedAt ?? 0)) return syncPush();
  if (!auto && !await confirmDialog('Replace local data?', 'Snippets, tunnels, favorites and settings on this device will be replaced by the synced copy.', 'Replace')) return;
  for (const k of SYNCED) if (doc[k] !== undefined) S[k] = k === 'settings' ? { ...DEFAULTS.settings, ...doc[k] } : doc[k];
  S.updatedAt = doc.updatedAt;
  S.sync.syncedAt = Date.now();
  invoke('save_state', { state: S });
  applySettings();
  renderSnippets();
  renderTunnels();
  renderHosts();
  renderSync();
  toast('Pulled synced data');
}

function autoPush() {
  if (!syncUnlocked || !S.sync.auto || !S.sync.folder) return;
  clearTimeout(syncTimer);
  syncTimer = setTimeout(() => syncPush().catch((e) => toast(`Sync failed: ${e}`, 'error')), 1500);
}

$('#sync-push').addEventListener('click', () => syncPush().then(() => toast('Pushed')).catch((e) => toast(String(e), 'error')));
$('#sync-pull').addEventListener('click', () => syncPull(false).catch((e) => toast(String(e), 'error')));
$('#s-autosync').addEventListener('change', (e) => { S.sync.auto = e.target.checked; persist(false); });

// ================= AI agents (MCP) =================
let agentPoll = null;
const ACCESS = [['off', 'Off'], ['read', 'Read'], ['full', 'Full']];

function renderAgents() {
  const exe = paths.exe ?? 'hostdeck';
  $('#agents-enabled').checked = S.agents.enabled;
  $('#agents-interactive').checked = S.agents.interactive;
  $('#agents-interactive-row').hidden = !S.agents.enabled;
  $('#agent-cmd-claude').textContent = `claude mcp add hostdeck -- "${exe}" mcp`;
  $('#agent-cmd-json').textContent = JSON.stringify({ mcpServers: { hostdeck: { command: exe, args: ['mcp'] } } });
  $('#agent-folder').textContent = paths.agentFolder ?? '';
  $('[data-view="agents"]', $('.side-scroll')).classList.toggle('agents-off', !S.agents.enabled);
  $('#agent-hosts').replaceChildren(...hosts.map((x) => {
    const level = S.agents.hosts[x.alias] ?? 'off';
    const seg = h('div', { class: 'seg mini', role: 'radiogroup', 'aria-label': `Agent access for ${fullName(x.alias)}` },
      ...ACCESS.map(([v, l]) => h('button', {
        type: 'button', role: 'radio', 'data-v': v, 'aria-checked': String(v === level), class: `lvl-${v}`,
        onclick: () => setAgentAccess(x.alias, v),
      }, l)));
    return h('li', { class: 'item agent-host' },
      avatar(x.alias),
      h('div', { class: 'item-main' }, h('div', { class: 'item-title' }, nameOf(x.alias), wslTag(x.alias)), h('div', { class: 'item-sub mono' }, addr(x))),
      seg);
  }));
  loadAgentLog();
  updateStatus();
}

async function setAgentAccess(alias, level) {
  if (level === 'full' && S.agents.hosts[alias] !== 'full'
    && !await confirmDialog(`Give agents full access to ${alias}?`, 'They will be able to run any command as the configured user and change files. Every action is logged here.', 'Allow')) return;
  if (level === 'off') delete S.agents.hosts[alias]; else S.agents.hosts[alias] = level;
  persist(false);
  renderAgents();
}

$('#agents-enabled').addEventListener('change', (e) => {
  S.agents.enabled = e.target.checked;
  persist(false);
  renderAgents();
  toast(S.agents.enabled ? 'AI agents can now use the hosts you share' : 'AI agent access turned off');
});

$('#agents-interactive').addEventListener('change', async (e) => {
  if (e.target.checked && !await confirmDialog('Allow interactive commands?',
    'Agents can then ask you to run any command, including sudo, on hosts with Full access. Read each command before you approve it.', 'Allow')) {
    e.target.checked = false;
    return;
  }
  S.agents.interactive = e.target.checked;
  persist(false);
});

// Interactive requests: `hostdeck mcp` queues them in hostdeck.db; the user approves each one here.
let agentReq = null; // the request on screen
const plainLine = (s) => s.replace(/[\x00-\x1f\x7f-\x9f]/g, ' ');

async function pollAgentRequests() {
  if (!S.agents.enabled || !S.agents.interactive || agentReq) return;
  let list = [];
  try { list = await invoke('agent_requests'); } catch { return; }
  if (!list.length || agentReq) return;
  agentReq = list[0];
  $('#agent-req-who').textContent = `${agentReq.client} asks to run this on ${fullName(agentReq.host)}:`;
  $('#agent-req-cmd').textContent = agentReq.command;
  $('#agent-req').showModal();
  $('#agent-req-deny').focus(); // an Enter meant for a terminal must never approve
}
setInterval(pollAgentRequests, 1500);

function answerAgentRequest(run) {
  const r = agentReq;
  if (!r) return;
  agentReq = null;
  $('#agent-req').close();
  if (!run) {
    invoke('agent_request_deny', { id: r.id }).then(() => toast('Denied the agent request')).catch((e) => toast(String(e), 'error'));
    return;
  }
  const cmd = plainLine(r.command);
  const pane = openTool(`Agent: ${cmd.length > 40 ? `${cmd.slice(0, 40)}…` : cmd}`, 'agent_request_run', { id: r.id });
  pane?.term.write(`\x1b[90m[${plainLine(r.client)} on ${plainLine(fullName(r.host))}: ${cmd}]\x1b[0m\r\n`);
}
$('#agent-req-run').addEventListener('click', () => answerAgentRequest(true));
$('#agent-req-deny').addEventListener('click', () => answerAgentRequest(false));
$('#agent-req').addEventListener('close', () => answerAgentRequest(false)); // Esc denies

async function loadAgentLog() {
  let entries = [];
  try { entries = await invoke('agent_log', { limit: 40 }); } catch { /* no log yet */ }
  $('#agent-activity-empty').hidden = entries.length > 0;
  $('#agent-activity').replaceChildren(...entries.map((e) => h('li', { class: `item activity ${e.ok ? 'ok' : 'err'}`, title: e.summary || '' },
    h('span', { class: 'act-dot' }),
    h('div', { class: 'item-main' },
      h('div', { class: 'item-title' }, h('span', { class: 'mono' }, e.tool), e.host ? h('span', { class: 'tag' }, e.host) : null),
      e.detail ? h('div', { class: 'item-sub mono' }, e.detail) : null,
      h('div', { class: 'item-sub' }, `${e.client} · ${relTime(e.ts)}${e.ok ? '' : ` · ${e.summary}`}`)))));
}

for (const b of $$('[data-copy]')) b.addEventListener('click', () => copyText($(`#${b.dataset.copy}`).textContent, 'Copied'));
$('#agent-log-open').addEventListener('click', () => paths.database && opener.revealItemInDir(paths.database).catch(() => toast('No data yet')));
$('#agent-folder-open').addEventListener('click', () => paths.agentFolder && opener.revealItemInDir(paths.agentFolder));
$('#sb-agents').addEventListener('click', () => { toggleSidebar(false); showView('agents'); });

// ================= settings =================
function applySettings() {
  for (const ws of tabs) for (const p of ws.panes) {
    Object.assign(p.term.options, {
      fontSize: S.settings.fontSize, cursorStyle: S.settings.cursorStyle, cursorBlink: S.settings.cursorBlink, theme: themeFor(S.settings.theme),
    });
    p.el.style.background = THEMES[S.settings.theme].background;
    p.fit.fit();
  }
  persist();
  renderSettings();
}

function renderSettings() {
  const st = S.settings;
  $('#s-theme').replaceChildren(...Object.entries(THEMES).map(([key, t]) => h('button', {
    type: 'button', class: 'swatch', role: 'radio', 'aria-checked': String(st.theme === key), 'aria-label': t.name,
    style: `background:${t.background};color:${t.foreground}`,
    onclick: () => { st.theme = key; applySettings(); },
  }, t.name, h('span', {}, ...[t.red, t.green, t.yellow, t.blue].map((c) => h('i', { style: `background:${c}` }))))));
  $('#s-font').value = st.fontSize;
  $('#s-font-val').textContent = `${st.fontSize}px`;
  for (const b of $('#s-cursor').children) b.setAttribute('aria-checked', String(b.dataset.v === st.cursorStyle));
  $('#s-blink').checked = st.cursorBlink;
  $('#s-copysel').checked = st.copyOnSelect;
  $('#s-rclick').checked = st.rightClickPaste;
  $('#s-confirmpaste').checked = st.confirmPaste;
  $('#s-reconnect').checked = st.autoReconnect;
  $('#s-update').checked = st.updateCheck;
}
$('#s-font').addEventListener('input', (e) => { S.settings.fontSize = +e.target.value; applySettings(); });
$('#s-cursor').addEventListener('click', (e) => { const v = e.target.closest('button')?.dataset.v; if (v) { S.settings.cursorStyle = v; applySettings(); } });
for (const [id, key] of [['#s-blink', 'cursorBlink'], ['#s-copysel', 'copyOnSelect'], ['#s-rclick', 'rightClickPaste'], ['#s-confirmpaste', 'confirmPaste'], ['#s-reconnect', 'autoReconnect'], ['#s-update', 'updateCheck']]) {
  $(id).addEventListener('change', (e) => { S.settings[key] = e.target.checked; applySettings(); });
}
function openSettings() { renderSettings(); renderSync(); $('#settings').showModal(); }
$('#settings').addEventListener('close', () => focusedPane()?.term.focus());

function zoom(delta) {
  S.settings.fontSize = delta ? Math.min(24, Math.max(10, S.settings.fontSize + delta)) : 14;
  applySettings();
}

// ================= update check =================
const RELEASES = 'https://github.com/AkhlaqShaikh1/hostdeck/releases';
const newerVersion = (a, b) => {
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i];
  return false;
};
// Once per launch, only the latest release's tag is used; the link is built here, never taken from the response.
async function checkUpdate() {
  if (!S.settings.updateCheck) return;
  try {
    const r = await fetch('https://api.github.com/repos/AkhlaqShaikh1/hostdeck/releases/latest');
    if (!r.ok) return;
    const tag = /^v?(\d+\.\d+\.\d+)$/.exec(String((await r.json()).tag_name ?? ''))?.[1];
    if (tag && newerVersion(tag, await window.__TAURI__.app.getVersion())) {
      const mac = navigator.userAgent.includes('Mac');
      toast(`Hostdeck ${tag} is available`, 'ok', mac
        ? { label: 'Update', sticky: true, run: selfUpdate }
        : { label: 'Download', sticky: true, run: () => opener.openUrl(`${RELEASES}/tag/v${tag}`) });
    }
  } catch { /* offline: try again next launch */ }
}

// macOS: the backend picks the release itself; a file it downloads has no quarantine flag.
async function selfUpdate() {
  if (!await confirmDialog('Update Hostdeck', 'Hostdeck downloads the update, replaces the app and restarts. Open sessions and tunnels close.', 'Update and restart')) return;
  toast('Downloading update…');
  try {
    const v = await invoke('self_update');
    toast(`Updated to ${v}. Restarting…`);
    setTimeout(() => invoke('restart_app'), 800);
  } catch (e) {
    toast(`Update failed: ${e}`, 'error', { label: 'Download', sticky: true, run: () => opener.openUrl(`${RELEASES}/latest`) });
  }
}

// ================= command palette =================
const ACTIONS = [
  { label: 'New host', icon: 'plus', run: () => openForm(null) },
  { label: 'Local terminal', icon: 'terminal', keys: 'Ctrl Shift L', run: openLocal },
  { label: 'Browse files (SFTP)…', icon: 'folder-open', keys: 'Ctrl Shift S', run: () => (focusedPane()?.kind === 'ssh' ? openFiles(focusedPane().alias) : pickFilesHost()) },
  { label: 'Split right', icon: 'columns', keys: 'Ctrl Shift E', when: () => active, run: () => split('row') },
  { label: 'Split down', icon: 'rows', keys: 'Ctrl Shift O', when: () => active, run: () => split('col') },
  { label: 'Type in all panes (toggle)', icon: 'broadcast', keys: 'Ctrl Shift A', when: () => active?.panes.length > 1, run: toggleBroadcast },
  { label: 'Log output to file (toggle)', icon: 'record', when: () => focusedPane()?.session != null, run: () => toggleLog() },
  { label: 'Find in terminal', icon: 'magnifying-glass', keys: 'Ctrl Shift F', when: () => active, run: openFind },
  { label: 'Reconnect', icon: 'arrow-clockwise', keys: 'Ctrl Shift R', when: () => focusedPane()?.state === 'dead', run: () => reconnect(focusedPane()) },
  { label: 'Duplicate tab', icon: 'copy', keys: 'Ctrl Shift D', when: () => focusedPane()?.kind === 'ssh', run: () => connect(focusedPane().alias) },
  { label: 'Rename tab', icon: 'text-t', when: () => active, run: () => renameTab(active) },
  { label: 'Close pane or tab', icon: 'x', keys: 'Ctrl Shift W', when: () => active, run: () => closePane() },
  { label: 'New snippet', icon: 'code', run: () => editSnippet(null) },
  { label: 'New tunnel', icon: 'arrows-left-right', run: () => editTunnel(null) },
  { label: 'Generate SSH key', icon: 'key', run: generateKeyFlow },
  { label: 'AI agent access', icon: 'robot', run: () => { toggleSidebar(false); showView('agents'); } },
  { label: 'Install a public key on a host', icon: 'upload-simple', run: () => installKeyFlow(focusedPane()?.alias ?? null) },
  { label: 'Import hosts from PuTTY', icon: 'download-simple', run: importPutty },
  { label: 'Open logs folder', icon: 'folder-open', run: () => opener.revealItemInDir(paths.logs).catch(() => toast('No logs yet')) },
  { label: 'Open ~/.ssh folder', icon: 'folder-open', run: () => opener.revealItemInDir(paths.sshConfig) },
  { label: 'Settings', icon: 'gear-six', keys: 'Ctrl ,', run: openSettings },
  { label: 'Toggle sidebar', icon: 'sidebar-simple', keys: 'Ctrl Shift B', run: () => toggleSidebar() },
  { label: 'Reload hosts from ~/.ssh/config', icon: 'clock-counter-clockwise', run: () => loadHosts().then(() => toast('Hosts reloaded')) },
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
$('#palette').addEventListener('close', () => {
  filesPick = false;
  $('#palette-input').placeholder = 'Connect to host, run a snippet or a command';
  focusedPane()?.term.focus();
});

function renderPalette() {
  const q = $('#palette-input').value.trim();
  const hostOpts = hosts.map((x) => {
    const m = fuzzy(q, nameOf(x.alias)) ?? (q && (fuzzy(q, addr(x)) || fuzzy(q, x.group ?? '')) ? { score: 5, idx: [] } : null);
    return m && { kind: 'host', x, m, sort: m.score + (isFav(x.alias) ? 3 : 0) + (S.recent[x.alias] ? 2 : 0) };
  }).filter(Boolean).sort((a, b) => b.sort - a.sort || (S.recent[b.x.alias] ?? 0) - (S.recent[a.x.alias] ?? 0));
  const snipOpts = q && !filesPick ? S.snippets.map((s) => { const m = fuzzy(q, s.name); return m && { kind: 'snippet', s, m }; }).filter(Boolean) : [];
  const actOpts = (filesPick ? [] : ACTIONS).filter((a) => !a.when || a.when()).map((a) => {
    const m = fuzzy(q, a.label);
    return m && { kind: 'action', a, m };
  }).filter(Boolean).sort((a, b) => b.m.score - a.m.score);

  paletteItems = [...hostOpts, ...snipOpts, ...actOpts];
  const rows = [];
  let i = 0;
  const group = (label, list, render) => {
    if (!list.length) return;
    rows.push(h('li', { class: 'group', role: 'presentation' }, label));
    for (const o of list) rows.push(h('li', { class: 'opt', role: 'option', id: `opt-${i}`, 'data-i': i++ }, ...render(o)));
  };
  group(filesPick ? 'Browse files on' : 'Connect', hostOpts, (o) => [avatar(o.x.alias),
    h('div', { class: 'opt-main' }, h('div', {}, highlight(nameOf(o.x.alias), o.m.idx), wslTag(o.x.alias)), h('small', {}, addr(o.x) + (o.x.group ? `  ·  ${o.x.group}` : ''))),
    isFav(o.x.alias) ? icon('star-fill') : null]);
  group('Snippets', snipOpts, (o) => [h('span', { class: 'op-icon' }, icon('play')),
    h('div', { class: 'opt-main' }, h('div', {}, highlight(o.s.name, o.m.idx)), h('small', {}, o.s.command.split('\n')[0]))]);
  group('Actions', actOpts, (o) => [h('span', { class: 'op-icon' }, icon(o.a.icon)),
    h('div', { class: 'opt-main' }, highlight(o.a.label, o.m.idx)), o.a.keys ? h('kbd', {}, o.a.keys) : null]);
  $('#palette-list').replaceChildren(...rows);
  $('#palette-empty').hidden = paletteItems.length > 0;
  selectPalette(0);
}

function selectPalette(i) {
  if (!paletteItems.length) return;
  paletteSel = (i + paletteItems.length) % paletteItems.length;
  for (const el of $$('#palette-list .opt')) el.setAttribute('aria-selected', String(+el.dataset.i === paletteSel));
  $(`#opt-${paletteSel}`)?.scrollIntoView({ block: 'nearest' });
  $('#palette-input').setAttribute('aria-activedescendant', `opt-${paletteSel}`);
}

function runPalette(i = paletteSel) {
  const o = paletteItems[i];
  if (!o) return;
  $('#palette').close();
  if (o.kind === 'host') (filesPick ? openFiles : connect)(o.x.alias);
  else if (o.kind === 'snippet') runSnippet(o.s);
  else o.a.run();
}

$('#palette-input').addEventListener('input', renderPalette);
$('#palette-input').addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown') { e.preventDefault(); selectPalette(paletteSel + 1); }
  else if (e.key === 'ArrowUp') { e.preventDefault(); selectPalette(paletteSel - 1); }
  else if (e.key === 'Enter') { e.preventDefault(); runPalette(); }
});
$('#palette-list').addEventListener('mousemove', (e) => { const o = e.target.closest('.opt'); if (o && +o.dataset.i !== paletteSel) selectPalette(+o.dataset.i); });
$('#palette-list').addEventListener('click', (e) => { const o = e.target.closest('.opt'); if (o) runPalette(+o.dataset.i); });

// ================= sidebar =================
function toggleSidebar(force) {
  const collapsed = $('#app').classList.toggle('collapsed', force);
  $('#expand').hidden = !collapsed;
  S.sidebarCollapsed = collapsed;
  persist(false);
  setTimeout(() => active?.panes.forEach((p) => p.fit.fit()), 240);
}
$('#collapse').addEventListener('click', () => toggleSidebar(true));
$('#expand').addEventListener('click', () => toggleSidebar(false));

function showView(view) {
  S.view = view;
  persist(false);
  for (const b of $$('.side-nav button')) b.setAttribute('aria-selected', String(b.dataset.view === view));
  for (const v of $$('.view')) v.hidden = v.dataset.view !== view;
  if (view === 'keys') loadKeys();
  clearInterval(agentPoll);
  if (view === 'agents') { renderAgents(); agentPoll = setInterval(loadAgentLog, 3000); }
}
for (const b of $$('.side-nav button')) b.addEventListener('click', () => showView(b.dataset.view));

$('#search-trigger').addEventListener('click', () => openPalette());
$('#new-tab').addEventListener('click', () => openPalette());
$('#new-local').addEventListener('click', openLocal);
$('#add').addEventListener('click', () => openForm(null));
$('#open-settings').addEventListener('click', openSettings);

// ================= global shortcuts (capture phase so the terminal never sees them) =================
window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !$('#menu').hidden) { closeMenu(); return; }
  const ctrl = e.ctrlKey || e.metaKey;
  if (!ctrl || e.altKey) return;
  const inDialog = document.querySelector('dialog[open]');
  const typing = inDialog || e.target.matches?.('input:not(.xterm-helper-textarea), textarea:not(.xterm-helper-textarea)');
  const k = e.code;
  const p = focusedPane();
  let handled = true;
  if (e.shiftKey) {
    if (k === 'KeyP' || k === 'KeyT') inDialog ? (handled = false) : openPalette();
    else if (inDialog) handled = false;
    else if (k === 'KeyW') closePane();
    else if (k === 'KeyF') openFind();
    else if (k === 'KeyR') p && reconnect(p);
    else if (k === 'KeyD') p?.kind === 'ssh' && connect(p.alias);
    else if (k === 'KeyB') toggleSidebar();
    else if (k === 'KeyL') openLocal();
    else if (k === 'KeyS') (p?.kind === 'ssh' ? openFiles(p.alias) : pickFilesHost());
    else if (k === 'KeyE') split('row');
    else if (k === 'KeyO') split('col');
    else if (k === 'KeyA') active?.panes.length > 1 ? toggleBroadcast() : (handled = false);
    else if (k === 'BracketRight') cyclePane(1);
    else if (k === 'BracketLeft') cyclePane(-1);
    else if (k === 'KeyC' && p) { if (p.term.hasSelection()) copyText(p.term.getSelection()); }
    else if (k === 'KeyV' && p) pasteInto(p);
    else if (k === 'Tab') cycleTab(-1);
    else if (/^Digit[1-9]$/.test(k)) activate(tabs[+k.slice(5) - 1]);
    else handled = false;
  } else if (k === 'KeyC' && p && !typing && p.term.hasSelection()) {
    // Windows Terminal style: copy when text is selected, otherwise ^C reaches the shell.
    copyText(p.term.getSelection());
    p.term.clearSelection();
  } else if (k === 'KeyV' && p && !typing) pasteInto(p);
  else if (k === 'Tab' && !inDialog) cycleTab(1);
  else if (k === 'Comma') openSettings();
  else if ((k === 'Equal' || k === 'NumpadAdd') && !typing) zoom(1);
  else if ((k === 'Minus' || k === 'NumpadSubtract') && !typing) zoom(-1);
  else if ((k === 'Digit0' || k === 'Numpad0') && !typing) zoom(0);
  else handled = false;
  if (handled) { e.preventDefault(); e.stopPropagation(); }
}, true);

// ================= boot =================
(async () => {
  await loadState();
  try { paths = await invoke('paths'); } catch { paths = {}; }
  if (S.sidebarCollapsed) toggleSidebar(true);
  showView(S.view);
  renderSettings();
  renderSync();
  renderSnippets();
  renderTunnels();
  updateStatus();
  await loadHosts();
  loadKeys();
  for (const t of S.tunnels) if (t.autostart) startTunnel(t);
  checkUpdate();
})();
