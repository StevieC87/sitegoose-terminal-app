// SiteGoose Terminal's window: tabs in the title bar, one tab or all of them in a grid, menus,
// keys, pop-ups, saving the session, updates, Secret Guard, and connecting the AI tools.

import { moveByDrag } from './drag.js';
import { optionSymbol } from './typing.js';
import '@xterm/xterm/css/xterm.css';
import './styles.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow, LogicalSize, UserAttentionType } from '@tauri-apps/api/window';
import { readText, writeText, readImage } from '@tauri-apps/plugin-clipboard-manager';
import { openUrl } from '@tauri-apps/plugin-opener';
import { check as checkUpdate } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import { Tab } from './tab.js';
import { GOOSE } from './goose-art.js';
import { play } from './sound.js';
import { el, menu, menuAt, popover, dialog, confirm as askConfirm } from './ui.js';
import { findSecrets, kindsOf } from './secrets.js';
import { escapeHtml, notesHtml, readSession, shortFolder, TAB_COLORS } from './text.js';

const REPO = 'StevieC87/sitegoose-terminal-app';
const UPDATE_EVERY_MS = 86400000; // once a day, and 15 s after start
const AUTOSAVE_MS = 30000;
const NOTIFY = {
  waiting: ['needs your input', 'message'],
  done: ['is done', 'complete'],
  failed: ['stopped with an error. Type to carry on', 'warning'],
  stuck: ['has shown nothing new for 5 minutes. It may be stuck', 'warning'],
};
// the StopFailure hook's "error" field, in words for the pop-up
const ERROR_WORDS = {
  rate_limit: 'you hit a usage or rate limit', overloaded: 'the API is overloaded', authentication_failed: 'it needs you to log in again',
  billing_error: 'a billing problem', server_error: 'an API server error', max_output_tokens: 'its reply got too long', unknown: 'an API error, e.g. the connection was lost',
};
// as the core names them (procs.rs), also when this machine's list of installed ones missed it
const AI_TOOLS = ['Claude Code', 'Codex', 'Gemini', 'opencode', 'Aider'];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const win = getCurrentWindow();

class App {
  constructor(info) {
    this.platform = info.platform;
    this.version = info.version;
    this.home = info.home;
    this.shells = info.shells;
    this.agents = info.agents;
    this.tabs = [];
    this.cur = null;
    this.gridMode = false;
    this.single = true;
    this.scale = 1;
    this.favourites = [];
    this.favColors = {};
    this.snippets = [];
    this.showRecap = true;
    this.notifyOn = this.soundOn = true;
    this.resumeOn = true;
    this.updateOn = true;
    this.coverOn = true; // cover keys on screen
    this.primary = info.primary; // this window's tabs are the saved ones; one opened while it's running starts fresh
    this.update = null;
    this.defaultAgent = null;
    this.defaultShell = this.shells[0]?.id;
    this.connect = null; // you chose to connect Claude Code / Codex (true), or not (false)
    this.greeted = false;
    this.closing = false;
    this.compact = false;
    this.fractions = new Map(); // grid split sizes, per layout
    this.buildChrome();
  }

  // ---- chrome ----

  buildChrome() {
    const btn = (cls, title, html, onclick, testid) => el('button', { class: `tb ${cls}`, title, html, onclick, 'data-testid': testid });
    this.strip = el('div', { class: 'strip', 'data-testid': 'strip' });
    this.addBtn = btn('add', 'New tab (Ctrl+Shift+T)', icon('plus'), () => this.newTab({ launch: this.agentLaunch(this.defaultAgent) }), 'add');
    this.newBtn = btn('split', 'New tab with Claude, Codex… / choose what + opens', '&#x25BE;', () => this.newMenu());
    this.favBtn = btn('', 'Favourite folders: open a new tab there', icon('folder'), () => this.favMenu());
    this.snipBtn = btn('', 'Snippets: paste saved text into this tab', icon('paste'), () => this.snipMenu());
    this.gridBtn = btn('', 'Show all tabs side by side (Ctrl+Shift+G)', icon('grid'), () => this.toggleGrid(), 'grid');
    this.updateBtn = el('button', { class: 'tb update', text: 'Update', hidden: true, onclick: () => this.showUpdate() });
    // the logo is a handle to move the window too, so the empty space can go to the tabs
    const logo = el('img', { class: 'logo', src: '/icon.png', alt: '', title: `SiteGoose Terminal ${this.version} · sitegoose.com · drag to move the window`, draggable: 'false' });
    const grip = el('div', { class: 'grip' }); // keeps the buttons off the window controls
    const controls = el('div', { class: 'wctl' },
      btn('wbtn', 'Minimise', icon('min'), () => win.minimize()),
      btn('wbtn', 'Maximise', icon('max'), () => win.toggleMaximize()),
      btn('wbtn wclose', 'Close', icon('close'), () => this.requestQuit()));
    this.bar = el('div', { class: 'titlebar' }, logo, this.strip, this.addBtn, this.newBtn, this.favBtn, this.snipBtn, this.gridBtn, this.updateBtn, grip, controls);
    this.connectBar = el('div', { class: 'connectbar', hidden: true });
    this.view = el('div', { class: 'view', 'data-testid': 'view' });
    // tabs not on screen wait here, off-screen at full size: a terminal must stay on the page to
    // measure its font, and its program then keeps the right size
    this.stage = el('div', { class: 'stage', 'aria-hidden': 'true' });
    document.body.append(this.bar, this.connectBar, this.view, this.stage);
    new ResizeObserver(() => this.fitTabs()).observe(this.strip);
    this.bar.addEventListener('dblclick', (e) => !e.target.closest('button, .tab') && win.toggleMaximize());
    moveByDrag(this.bar, () => win.startDragging());
  }

  banner() {
    // the goose greeting shown in the first tab at start-up
    const W = '\x1b[97m', O = '\x1b[38;5;214m', B = '\x1b[1m', D = '\x1b[2m', R = '\x1b[0m';
    const text = { 6: `${B}${W}S I T E G O O S E`, 7: `${B}${O}T E R M I N A L`, 9: `${D}free from sitegoose.com`, 10: `${D}Ctrl+Shift+T tab · Ctrl+Shift+G grid` };
    return '\r\n' + GOOSE.map((g, i) => `  ${g}${' '.repeat(Math.max(0, 34 - visibleLen(g)))}    ${text[i] || ''}${R}\r\n`).join('') + '\r\n';
  }

  termSize() {
    const t = this.cur?.term;
    if (t && t.cols > 10) return { cols: t.cols, rows: t.rows };
    const px = 14 * this.scale;
    return { cols: Math.max(20, Math.floor((window.innerWidth - 30) / (px * 0.6))), rows: Math.max(5, Math.floor((window.innerHeight - 70) / (px * 1.2))) };
  }

  // ---- tabs ----

  agentLaunch(cmd) {
    return cmd && this.agents.some((a) => a.cmd === cmd) ? { kind: 'agent', tool: cmd } : null;
  }

  /** inherit: a tab opened from the current one gets its colour and folder (not restored or favourite tabs). */
  async newTab({ cwd, name, color, note, recap, grid, shell, launch, resume, inherit = true, select = true, attachId } = {}) {
    if (color === undefined && inherit && this.cur) color = this.cur.color;
    if (cwd === undefined && this.cur) cwd = await this.cur.cwd();
    // a folder from a WSL tab means nothing to a Windows shell, and the other way round
    shell = shell || (inherit && this.cur?.shell?.startsWith('wsl:') ? this.cur.shell : this.defaultShell);
    if (cwd && shell?.startsWith('wsl:') !== cwd.startsWith('/') && this.platform === 'windows') cwd = '';
    const tab = new Tab(this, { cwd, name, color, note, recap, grid, shell, resume });
    tab.recapRow.hidden = !this.showRecap;
    this.tabs.push(tab);
    this.strip.append(tab.btn);
    this.stage.append(tab.el);
    const greet = !this.greeted;
    this.greeted = true;
    if (select || !this.cur) this.cur = tab;
    this.renumber();
    this.layout();
    try {
      await tab.start({ cwd, launch, resume, greet, attachId });
    } catch (e) {
      tab.term.write(`\r\n\x1b[31mCouldn't start this tab: ${String(e)}\x1b[0m\r\n`);
    }
    if (select) this.select(tab);
    this.saveSoon();
    return tab;
  }

  select(tab, focus = true) {
    if (this.closing || !this.tabs.includes(tab)) return;
    const changed = tab !== this.cur;
    this.cur = tab;
    tab.pinged.clear(); // you're looking at it: its next "done" or "needs you" pings again
    if (changed && (!this.gridMode || this.single || !tab.inGrid)) this.layout();
    this.renumber();
    if (focus) setTimeout(() => !tab.editing && tab.focus());
  }

  renumber() {
    this.tabs.forEach((t, i) => {
      t.setNum(i + 1);
      t.btn.classList.toggle('active', t === this.cur);
      t.el.classList.toggle('active', t === this.cur);
    });
    this.strip.classList.toggle('compact', this.compact);
  }

  /** Narrow tabs: no ▾ (right-click has the menu), × only on the active tab, a shorter title. */
  fitTabs() {
    if (!this.tabs.length) return;
    const per = this.strip.clientWidth / this.tabs.length;
    const compact = per < (this.compact ? 190 : 182); // a gap so it doesn't flicker
    if (compact !== this.compact) {
      this.compact = compact;
      this.renumber();
    }
  }

  gridTabs() {
    return this.tabs.filter((t) => t.inGrid);
  }

  /** One tab, or every tab in the grid: rows of ceil(√n) squares with draggable borders. */
  layout() {
    const shown = this.gridTabs();
    this.single = !(this.gridMode && shown.includes(this.cur) && shown.length > 1);
    this.view.classList.toggle('grid', !this.single);
    this.gridBtn.classList.toggle('on', this.gridMode);
    this.view.replaceChildren();
    for (const t of this.tabs) this.stage.append(t.el);
    if (this.single) {
      if (this.cur) this.view.append(this.cur.el);
    } else {
      const cols = Math.ceil(Math.sqrt(shown.length));
      const rows = [];
      for (let i = 0; i < shown.length; i += cols) rows.push(shown.slice(i, i + cols));
      const key = rows.map((r) => r.length).join(',');
      const fr = this.fractions.get(key) || { rows: rows.map(() => 1), cols: rows.map((r) => r.map(() => 1)) };
      this.fractions.set(key, fr);
      rows.forEach((r, ri) => {
        if (ri) this.view.append(this.splitter('h', fr.rows, ri - 1));
        const rowEl = el('div', { class: 'grow', style: { flexGrow: fr.rows[ri] } });
        r.forEach((t, ci) => {
          if (ci) rowEl.append(this.splitter('v', fr.cols[ri], ci - 1));
          t.el.style.flexGrow = fr.cols[ri][ci];
          rowEl.append(t.el);
        });
        this.view.append(rowEl);
      });
    }
    for (const t of this.tabs) {
      t.el.classList.toggle('in-grid', !this.single);
      requestAnimationFrame(() => t.refit());
    }
  }

  /** A border between two squares (v) or rows (h): drag to share the space differently. */
  splitter(dir, sizes, i) {
    const s = el('div', { class: `split ${dir}` });
    s.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      s.setPointerCapture(e.pointerId);
      const a = s.previousElementSibling;
      const b = s.nextElementSibling;
      const prop = dir === 'v' ? 'width' : 'height';
      const total = a.getBoundingClientRect()[prop] + b.getBoundingClientRect()[prop];
      const sum = sizes[i] + sizes[i + 1];
      const start = dir === 'v' ? e.clientX : e.clientY;
      const a0 = a.getBoundingClientRect()[prop];
      const move = (ev) => {
        const d = (dir === 'v' ? ev.clientX : ev.clientY) - start;
        const share = Math.min(0.92, Math.max(0.08, (a0 + d) / total));
        sizes[i] = sum * share;
        sizes[i + 1] = sum * (1 - share);
        a.style.flexGrow = sizes[i];
        b.style.flexGrow = sizes[i + 1];
      };
      const up = () => {
        s.removeEventListener('pointermove', move);
        s.removeEventListener('pointerup', up);
        this.tabs.forEach((t) => t.refit());
      };
      s.addEventListener('pointermove', move);
      s.addEventListener('pointerup', up);
    });
    return s;
  }

  toggleGrid() {
    this.gridMode = !this.gridMode;
    this.layout();
    this.cur?.focus();
    this.saveSoon();
  }

  setInGrid(tab, on) {
    // a tab left out of the grid opens on its own when you pick it; the others stay in the grid
    tab.inGrid = on;
    if (this.gridMode) this.layout();
    this.saveSoon();
  }

  moveBy(tab, step) {
    const i = this.tabs.indexOf(tab) + step;
    if (i < 0 || i >= this.tabs.length) return;
    this.tabs.splice(this.tabs.indexOf(tab), 1);
    this.tabs.splice(i, 0, tab);
    this.restrip();
  }

  swap(a, b) {
    const i = this.tabs.indexOf(a);
    const j = this.tabs.indexOf(b);
    [this.tabs[i], this.tabs[j]] = [b, a];
    this.restrip();
  }

  restrip() {
    for (const t of this.tabs) this.strip.append(t.btn);
    if (this.gridMode) this.layout();
    this.renumber();
    this.saveSoon();
  }

  removeTab(tab) {
    if (this.closing || !this.tabs.includes(tab)) return;
    const i = this.tabs.indexOf(tab);
    this.tabs.splice(i, 1);
    tab.btn.remove();
    tab.el.remove(); // from the view or the stage
    setTimeout(() => tab.dispose());
    if (!this.tabs.length) {
      this.quit();
      return;
    }
    if (tab === this.cur) this.cur = this.tabs[Math.min(i, this.tabs.length - 1)];
    this.layout();
    this.select(this.cur);
    this.saveSoon();
  }

  async closeOthers(keep) {
    const others = this.tabs.filter((t) => t !== keep);
    if (await this.confirmRunning(others, 'Close them')) others.forEach((t) => t.close());
  }

  /** One question for several tabs; true if nothing is running or you said yes. */
  async confirmRunning(tabs, action) {
    const ids = tabs.map((t) => t.id).filter(Boolean);
    const r = ids.length ? await invoke('tab_running', { ids }).catch(() => ({})) : {};
    const names = ids.map((id) => r[id]).filter(Boolean);
    if (!names.length) return true;
    const counts = {};
    for (const n of names) counts[n] = (counts[n] || 0) + 1;
    const what = Object.entries(counts).map(([n, c]) => (c > 1 ? `${n} ×${c}` : n)).join(', ');
    return this.confirm(`${names.length} ${names.length === 1 ? 'tab still has a program' : 'tabs still have programs'} running (${what}).`, 'Closing will stop them.', action);
  }

  confirm(title, detail, action) {
    return askConfirm(title, detail, action);
  }

  async branch(tab) {
    const sid = tab.session;
    if (!sid) return;
    // the copy sees agents that were started but never reported back, and may start the job again
    if (/Waiting for \d+ background/.test(tab.screenText()) &&
      !(await this.confirm(`“${tab.label()}” still has background work running (agents or shells).`, 'A branch may start that work again. Branching after they finish is safer.', 'Branch anyway'))) return;
    const codex = tab.agent === 'codex';
    const base = tab.label().replace(/^\W+/, '') || (codex ? 'codex' : 'claude'); // drop Claude's spinner glyph
    this.newTab({ cwd: await tab.cwd(), name: `${base} (branch)`.slice(0, 60), color: tab.color, shell: tab.shell, launch: { kind: 'branch', agent: codex ? 'codex' : 'claude', id: sid } });
  }

  // ---- pointer: dragging tabs and squares ----

  tabPointerDown(e, tab) {
    if (e.button !== 0 || e.target.closest('button, input')) return;
    this.select(tab);
    const x0 = e.clientX;
    const y0 = e.clientY;
    let dragging = false;
    const move = (ev) => {
      if (!dragging) {
        if (Math.abs(ev.clientX - x0) < 8 && Math.abs(ev.clientY - y0) < 8) return;
        dragging = true;
        if (this.tabs.length === 1) {
          up();
          win.startDragging(); // with one tab, dragging it moves the window
          return;
        }
      }
      // live reorder: the dragged tab goes to the slot under the pointer
      const r = this.strip.getBoundingClientRect();
      const slot = Math.min(this.tabs.length - 1, Math.max(0, Math.floor((ev.clientX - r.left) / (r.width / this.tabs.length))));
      if (this.tabs.indexOf(tab) !== slot) {
        this.tabs.splice(this.tabs.indexOf(tab), 1);
        this.tabs.splice(slot, 0, tab);
        for (const t of this.tabs) this.strip.append(t.btn);
        if (this.gridMode) this.layout();
        this.renumber();
      }
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      if (dragging) this.saveSoon();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  /** In the grid, drag a square by its top line onto another to swap them; a click opens the line. */
  paneDragStart(e, tab) {
    if (e.button !== 0 || e.target.closest('input, button')) return;
    const x0 = e.clientX;
    const y0 = e.clientY;
    let dragged = false;
    let target = null;
    const move = (ev) => {
      if (!this.gridMode || this.single) return;
      if (!dragged && Math.abs(ev.clientX - x0) + Math.abs(ev.clientY - y0) < 10) return;
      dragged = true;
      document.body.classList.add('grabbing');
      const under = document.elementFromPoint(ev.clientX, ev.clientY)?.closest('.pane');
      const t = this.tabs.find((x) => x.el === under && x !== tab) || null;
      if (t !== target) {
        target?.el.classList.remove('drop');
        t?.el.classList.add('drop');
        target = t;
      }
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      document.body.classList.remove('grabbing');
      if (target) {
        target.el.classList.remove('drop');
        this.swap(tab, target);
      } else if (!dragged) tab.toggleRecap();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  // ---- menus ----

  colorItems(current, pick) {
    return [...TAB_COLORS, ['No colour', null]].map(([n, c]) => ({
      html: `${c ? `<span style="color:${c}">●</span>` : '○'}&nbsp; ${n}`,
      radio: current === c,
      action: () => pick(c),
    }));
  }

  async tabMenu(tab, anchor, ev) {
    const cwd = (await tab.cwd()) || this.home;
    const [guard, git] = await Promise.all([
      invoke('guard_get', { id: tab.id }).catch(() => ({ on: true, keep: [], hidden: [] })),
      invoke('git_check', { cwd, shell: tab.shell || '' }).catch(() => ({ problem: 'Could not ask git' })),
    ]);
    const seen = [...new Set([...guard.hidden, ...guard.keep])].sort();
    const setGuard = (on, keep) => invoke('guard_set', { on, keep }).catch((e) => this.tell("Couldn't save that.", String(e)));
    const n = this.tabs.length;
    const i = this.tabs.indexOf(tab);
    const agent = tab.agent === 'codex' ? 'Codex' : 'Claude';
    const items = [
      { label: 'Rename', action: () => tab.rename() },
      { label: 'Colour', sub: this.colorItems(tab.color, (c) => (tab.setColor(c), this.saveSoon())) },
      'sep',
      { label: 'New tab in this folder', action: async () => this.newTab({ cwd: await tab.cwd(), color: tab.color, shell: tab.shell }) },
      { label: `Branch ${agent} session (copy with full context)`, disabled: !tab.session, tip: tab.session ? null : 'Start Claude Code or Codex in this tab first (needs Claude Code / Codex connected)', action: () => this.branch(tab) },
      { label: 'Show in grid', check: tab.inGrid, action: () => this.setInGrid(tab, !tab.inGrid) },
      { label: 'Move left', disabled: i === 0, action: () => this.moveBy(tab, -1) },
      { label: 'Move right', disabled: i === n - 1, action: () => this.moveBy(tab, 1) },
      'sep',
      { label: 'Close other tabs', disabled: n < 2, action: () => this.closeOthers(tab) },
      { label: 'Close tab', action: () => tab.requestClose() },
      'sep',
      { label: 'Show recap line (last request + note)', check: this.showRecap, action: () => this.setShowRecap(!this.showRecap) },
      { label: 'Pop-up notifications', check: this.notifyOn, action: () => ((this.notifyOn = !this.notifyOn), this.saveSoon()) },
      { label: 'Sounds', check: this.soundOn, action: () => ((this.soundOn = !this.soundOn), this.saveSoon()) },
      { label: 'Bring back Claude / Codex sessions on restart', check: this.resumeOn, action: () => ((this.resumeOn = !this.resumeOn), this.saveSoon()) },
      { label: `Check for updates  (you have ${this.version})`, check: this.updateOn, action: () => this.setUpdateOn(!this.updateOn) },
    ];
    items.push('sep', { label: 'Secret Guard: hide keys and .env files from AI tools', check: guard.on, action: () => setGuard(!guard.on, guard.keep) });
    if (guard.on && seen.length) {
      items.push({ label: 'Variables AI tools may see (from their next session)', sub: seen.map((n) => ({
        label: n, check: guard.keep.includes(n), action: () => setGuard(guard.on, guard.keep.includes(n) ? guard.keep.filter((k) => k !== n) : [...guard.keep, n]),
      })) });
    }
    items.push(
      { label: 'Cover keys on screen', check: this.coverOn, tip: 'Hides them in screenshots and screen sharing. Copying still gives the real text', action: () => this.setCover(!this.coverOn) },
      { label: "Check this repo's commits and pushes for keys", check: Boolean(git.on), disabled: Boolean(git.problem), tip: git.problem || "Adds a check to this repo's git hooks, for your own commits too",
        action: () => invoke('git_check_set', { cwd, on: !git.on }).catch((e) => this.tell("Couldn't change this repo's git hooks.", String(e))) },
      { label: 'Keys in your keyring…', action: () => this.showKeys() }, 'sep');
    if (this.update) items.push({ label: `Update to ${this.update.version} (what's new)…`, action: () => this.showUpdate() });
    if (this.connected) items.push({ label: 'Add Secret Guard to opencode…', tip: 'opencode then downloads its plugin package once, which can be slow', action: () => this.runConnect(false, true) });
    items.push(
      { label: this.connected ? 'Disconnect Claude Code, Codex and Gemini…' : 'Connect Claude Code, Codex and Gemini…', action: () => this.runConnect(this.connected) },
      { label: 'Ideas or problems? Tell us on GitHub…', action: () => this.feedback() });
    if (ev) menu(items, ev.clientX, ev.clientY);
    else menuAt(anchor || tab.btn, items);
  }

  termMenu(e, tab) {
    const sel = tab.term.hasSelection();
    menu([
      { label: 'Copy', disabled: !sel, action: () => this.copy(tab) },
      { label: 'Paste', action: () => this.paste(tab) },
      { label: 'Select all', action: () => (tab.term.selectAll(), tab.focus()) },
    ], e.clientX, e.clientY);
  }

  agentName(cmd) {
    return this.agents.find((a) => a.cmd === cmd)?.name || 'Shell';
  }

  newMenu() {
    const items = [{ label: 'New shell tab', action: () => this.newTab() }];
    for (const a of this.agents) items.push({ label: `New ${a.name} tab`, action: () => this.newTab({ launch: this.agentLaunch(a.cmd) }) });
    if (!this.agents.length) items.push({ label: 'No AI tools found (Claude Code, Codex, Gemini…)', disabled: true });
    if (this.shells.length > 1) {
      items.push('sep');
      for (const s of this.shells) items.push({ label: `New ${s.label} tab`, action: () => this.newTab({ shell: s.id, inherit: false, cwd: '' }) });
      items.push({ label: 'Shell for new tabs', sub: this.shells.map((s) => ({ label: s.label, radio: s.id === this.defaultShell, action: () => ((this.defaultShell = s.id), this.saveSoon()) })) });
    }
    items.push('sep', {
      label: '+ opens',
      sub: [{ label: 'Shell', radio: !this.defaultAgent, action: () => this.setDefaultAgent(null) },
        ...this.agents.map((a) => ({ label: a.name, radio: this.defaultAgent === a.cmd, action: () => this.setDefaultAgent(a.cmd) }))],
    });
    menuAt(this.newBtn, items);
  }

  setDefaultAgent(cmd) {
    this.defaultAgent = cmd;
    this.addBtn.title = `${cmd ? `New ${this.agentName(cmd)} tab` : 'New tab'} (Ctrl+Shift+T) · ▾ for more`;
    this.saveSoon();
  }

  /** Favourite folders: click one for a shell there, or a tool button beside it for that tool. */
  async favMenu() {
    const dot = (c) => (c ? `<span style="color:${c}">●</span>&nbsp; ` : '○&nbsp; ');
    const name = (f) => escapeHtml(f.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || f);
    const short = (f) => escapeHtml(shortFolder(f, this.home, true));
    const exists = await Promise.all(this.favourites.map((f) => invoke('path_info', { text: f, cwd: null }).then((i) => i.kind === 'dir').catch(() => false)));
    const items = this.favourites.map((f, i) => {
      const color = this.favColors[f];
      const markup = `${dot(color)}${name(f)}&nbsp;&nbsp; <span class="dim">${short(f)}</span>`;
      if (!exists[i]) return { html: `${markup} <i>(missing)</i>`, disabled: true };
      return {
        row: (close) => {
          const r = el('div', { class: 'mi favrow', tabindex: '-1', title: f });
          r.append(el('span', { class: 'ml', html: markup }));
          for (const a of this.agents) {
            r.append(el('span', { class: 'chip', text: a.name.split(' ')[0], title: `Open with ${a.name}`, onclick: (e) => {
              e.stopPropagation();
              close();
              this.newTab({ cwd: f, color: color || null, launch: this.agentLaunch(a.cmd), inherit: false });
            } }));
          }
          r.addEventListener('click', () => (close(), this.newTab({ cwd: f, color: color || null, inherit: false })));
          return r;
        },
      };
    });
    if (!this.favourites.length) items.push({ html: '<span class="dim">No favourites yet</span>', disabled: true });
    const cwd = this.cur ? await this.cur.cwd() : null;
    items.push('sep', { html: `Add this tab's folder&nbsp; <span class="dim">${escapeHtml(shortFolder(cwd, this.home, true))}</span>`, disabled: !cwd || this.favourites.includes(cwd), action: () => this.addFavourite(cwd) });
    if (this.favourites.length) {
      items.push({ label: 'Colour', sub: this.favourites.map((f) => ({ html: dot(this.favColors[f]) + short(f), sub: this.colorItems(this.favColors[f] || null, (c) => this.setFavColor(f, c)) })) });
      items.push({ label: 'Remove', sub: this.favourites.map((f) => ({ html: short(f), action: () => this.removeFavourite(f) })) });
    }
    menuAt(this.favBtn, items);
  }

  addFavourite(path) {
    if (path && !this.favourites.includes(path)) {
      this.favourites.push(path);
      if (this.cur?.color) this.favColors[path] = this.cur.color; // it keeps the colour of the tab it was added from
      this.saveSoon();
    }
  }

  setFavColor(path, c) {
    if (c) this.favColors[path] = c;
    else delete this.favColors[path];
    this.saveSoon();
  }

  removeFavourite(path) {
    this.favourites = this.favourites.filter((f) => f !== path);
    delete this.favColors[path];
    this.saveSoon();
  }

  /** Snippets: click one to paste it into the current tab (no Enter, so you can check it first).
   * A panel, not a menu, so it stays open while you reorder with the arrows. */
  snipMenu() {
    const pop = popover(this.snipBtn, (p, close) => {
      const refill = (fn) => () => (fn(), pop.refill());
      const then = (fn) => () => (close(), fn());
      const ib = (html, title, fn, ok = true) => el('button', { class: 'ib', html, title, disabled: !ok, onclick: fn });
      p.append(el('div', { class: 'hint', text: 'Click one, or press Ctrl+Shift+1…9, to paste it into this tab (no Enter, so you can check it first). The arrows set the numbers.' }));
      const n = this.snippets.length;
      this.snippets.forEach((s, i) => {
        p.append(el('div', { class: 'sniprow' },
          el('button', { class: 'snip', title: s.text, disabled: !this.cur, onclick: then(() => this.pasteSnippet(s)), html: `${escapeHtml(s.title)}${i < 9 ? `&nbsp;&nbsp; <span class="dim">Ctrl+Shift+${i + 1}</span>` : ''}` }),
          ib('&#x25B2;', 'Move up', refill(() => this.moveSnippet(s, -1)), i > 0),
          ib('&#x25BC;', 'Move down', refill(() => this.moveSnippet(s, 1)), i < n - 1),
          ib('&#x270E;', 'Edit', then(() => this.editSnippet(s))),
          ib('&#x2715;', 'Remove', refill(() => this.removeSnippet(s)))));
      });
      if (!n) p.append(el('div', { class: 'dim pad', text: 'No snippets yet' }));
      p.append(el('div', { class: 'msep' }), el('button', { class: 'snip', text: 'Add snippet…', onclick: then(() => this.editSnippet(null)) }));
      if (n > 1) p.append(el('button', { class: 'snip', text: 'Sort A–Z', onclick: refill(() => this.sortSnippets()) }));
    });
  }

  pasteSnippet(s) {
    this.cur?.paste(s.text);
  }

  // ---- Secret Guard ----

  /** Text about to be pasted: if it has a key in it and an AI tool is running in the tab, ask what to do.
   * Resolves to what to paste, or null for nothing. */
  async checkPaste(tab, text) {
    let hits = findSecrets(text);
    if (!hits.length || !tab.id) return text;
    const [guard, what] = await Promise.all([invoke('guard_get', { id: tab.id }).catch(() => ({ on: true })), tab.running()]);
    // programs in WSL can't be seen from here, so there it asks whatever is running
    const wsl = tab.shell?.startsWith('wsl:');
    if (!guard.on || !(wsl || this.agents.some((a) => a.name === what) || AI_TOOLS.includes(what))) return text;
    const secrets = hits.map((h) => text.slice(h.start, h.end));
    const fresh = await invoke('guard_unknown', { id: tab.id, secrets }).catch(() => hits.map(() => true));
    hits = hits.filter((_, i) => fresh[i]);
    if (!hits.length) return text;
    const { problem } = await invoke('keys_list').catch(() => ({ problem: 'no answer' }));
    const answer = await dialog({
      title: `This looks like it has a key in it (${kindsOf(hits)}).`, wide: true,
      body: `<p>What you paste into ${escapeHtml(what || 'an AI tool')} is sent to its AI provider.</p>`,
      buttons: [{ label: 'Cancel', value: null }, { label: 'Paste anyway', value: 'yes' },
        ...(hits.length === 1 && !problem ? [{ label: 'Save in keyring…', value: 'save' }] : []),
        { label: `Paste without the key${hits.length > 1 ? 's' : ''}`, value: 'without', primary: true }],
    });
    if (answer === 'yes') {
      await invoke('guard_allow', { id: tab.id, secrets: hits.map((h) => text.slice(h.start, h.end)) }).catch(() => {});
      return text;
    }
    if (answer === 'without') return hits.reduceRight((t, h) => `${t.slice(0, h.start)}[${h.kind} left out]${t.slice(h.end)}`, text);
    if (answer === 'save') {
      const [h] = hits;
      const name = await this.saveKey(text.slice(h.start, h.end));
      if (name) return `${text.slice(0, h.start)}[key saved as ${name}; to use it, run: sitegoose-key run ${name} -- your-command, which gets it as the env variable ${name}]${text.slice(h.end)}`;
    }
    return null;
  }

  setCover(on) {
    this.coverOn = on;
    for (const t of this.tabs) t.placeCovers();
    this.saveSoon();
  }

  tell(title, detail) {
    return dialog({ title, body: `<p>${escapeHtml(detail)}</p>`, buttons: [{ label: 'OK', value: true, primary: true }] });
  }

  /** Ask for a name (and the key, if not given) and save it in the keyring. The name, or null. */
  async saveKey(value) {
    const name = el('input', { placeholder: 'e.g. STRIPE_KEY', spellcheck: 'false', autocomplete: 'off' });
    const key = value ? null : el('input', { type: 'password', autocomplete: 'off' });
    const hint = el('p', { class: 'dim', text: 'The name is also the env variable commands get it as.' });
    const body = el('div', { class: 'form' }, el('label', { text: 'Name' }), name, key && el('label', { text: 'The key' }), key, hint);
    let saved = null;
    await dialog({
      title: 'Save a key in your keyring', body,
      buttons: [{ label: 'Cancel', value: null }, { label: 'Save', value: 'save', primary: true }],
      onButton: async (b) => {
        if (b !== 'save') return true;
        const n = name.value.trim();
        const v = value || key.value.trim();
        if (!n || !v) return (n ? key : name).focus(), false;
        const { names } = await invoke('keys_list');
        if (names.includes(n) && hint.dataset.replace !== n) {
          hint.dataset.replace = n;
          hint.textContent = `${n} is already in your keyring. Press Save again to replace the key it has now.`;
          return false;
        }
        try {
          await invoke('key_save', { name: n, value: v });
          saved = n;
          return true;
        } catch (e) {
          hint.textContent = `Not saved: ${e}`;
          return false;
        }
      },
    });
    return saved;
  }

  /** The keys saved in the keyring (names only): add, remove, and how to use them. */
  async showKeys() {
    for (;;) {
      const { names, problem } = await invoke('keys_list').catch((e) => ({ names: [], problem: String(e) }));
      const rows = el('div', {});
      let drop = null;
      for (const n of names) rows.append(el('div', { class: 'keyrow' }, el('span', { text: n }), el('button', { class: 'ib', title: 'Remove from the keyring', html: '&#x2715;', onclick: (e) => {
        drop = n;
        e.target.closest('.dialog').querySelector('.dbuttons .btn').click(); // closes this one; the question comes next
      } })));
      if (!names.length) rows.append(el('p', { class: 'dim', text: problem || 'No keys saved yet' }));
      const v = await dialog({
        title: 'Keys in your keyring',
        body: el('div', {}, el('p', { html: 'Commands, and AI tools, can use these without seeing them:<br><code>sitegoose-key run NAME -- your-command</code>' }), rows),
        buttons: [{ label: 'Close', value: 'close' }, ...(problem ? [] : [{ label: 'Add key…', value: 'add', primary: true }])],
      });
      if (drop) {
        if (await this.confirm(`Remove ${drop} from your keyring?`, "This can't be undone.", 'Remove')) await invoke('key_remove', { name: drop }).catch((e) => this.tell('Not removed.', String(e)));
      } else if (v === 'add') await this.saveKey();
      else return;
    }
  }

  async editSnippet(s) {
    const title = el('input', { placeholder: 'Title, e.g. Push to GitHub', value: s?.title || '' });
    const text = el('textarea', { rows: 6, spellcheck: 'false' });
    text.value = s?.text || '';
    const body = el('div', { class: 'form' }, el('label', { text: 'Title' }), title, el('label', { text: 'Text to paste' }), text);
    const v = await dialog({
      title: s ? 'Edit snippet' : 'Add snippet', body, wide: true,
      buttons: [{ label: 'Cancel', value: null }, { label: 'Save', value: 'save', primary: true }],
      onButton: (b) => b !== 'save' || (title.value.trim() && text.value.trim() ? true : (title.focus(), false)), // both are needed
    });
    if (v !== 'save') return;
    if (s) Object.assign(s, { title: title.value.trim(), text: text.value });
    else this.snippets.push({ title: title.value.trim(), text: text.value });
    this.saveSoon();
  }

  removeSnippet(s) {
    this.snippets = this.snippets.filter((x) => x !== s);
    this.saveSoon();
  }

  moveSnippet(s, step) {
    const i = this.snippets.indexOf(s) + step;
    if (i < 0 || i >= this.snippets.length) return;
    this.snippets.splice(this.snippets.indexOf(s), 1);
    this.snippets.splice(i, 0, s);
    this.saveSoon();
  }

  sortSnippets() {
    this.snippets.sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' }));
    this.saveSoon();
  }

  setShowRecap(on) {
    this.showRecap = on;
    for (const t of this.tabs) {
      t.recapRow.hidden = !on;
      t.refit();
    }
    this.saveSoon();
  }

  // ---- clipboard ----

  async copy(tab) {
    const s = tab.term.getSelection();
    if (s) await writeText(s).catch(() => {});
    tab.focus();
  }

  /** Paste: copied files as their paths, a screenshot as Ctrl+V for Claude / Codex, else text. */
  async paste(tab) {
    const files = await invoke('paste_files', { shell: tab.shell }).catch(() => '');
    if (files) return tab.paste(files);
    const text = await readText().catch(() => '');
    if (text) return tab.paste(text);
    const img = await readImage().catch(() => null);
    if (img) {
      tab.send('\x16'); // Claude / Codex read the picture from the clipboard themselves
      img.close?.();
    }
    tab.focus();
  }

  // ---- keys ----

  /** The app's keys, before the terminal sees them. True if one was used. */
  onKey(e) {
    if (e.type !== 'keydown' || e.isComposing) return false;
    const mac = this.platform === 'macos';
    const ctrl = e.ctrlKey || (mac && e.metaKey);
    const plainCtrl = ctrl && !e.shiftKey && !e.altKey;
    const cs = ctrl && e.shiftKey && !e.altKey;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const cur = this.cur;
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement && !e.target.classList.contains('xterm-helper-textarea');
    if (document.querySelector('.backdrop')) return false; // a dialog has the keys
    if (ctrl && !e.altKey && !typing) {
      // zoom, with or without Shift (Ctrl++ needs Shift on most layouts)
      if (['+', '=', 'Add'].includes(k) || e.code === 'NumpadAdd') return this.zoom(this.scale + 0.1);
      if (['-', '_', 'Subtract'].includes(k) || e.code === 'NumpadSubtract') return this.zoom(this.scale - 0.1);
      if (k === '0' && !e.shiftKey || e.code === 'Numpad0') return this.zoom(1);
    }
    if (cs) {
      // Ctrl+Shift+1…9 pastes that snippet; Shift turns the key into ! @ #…, so read the key itself
      const digit = /^Digit([1-9])$/.exec(e.code);
      if (digit && !typing) {
        const s = this.snippets[+digit[1] - 1];
        if (s) this.pasteSnippet(s);
        return true;
      }
      if (k === 't') return this.newTab({ launch: this.agentLaunch(this.defaultAgent) }), true;
      if (k === 'a') return this.newTab({ launch: this.agentLaunch(this.defaultAgent || this.agents[0]?.cmd) }), true;
      if (k === 'w' && cur) return cur.requestClose(), true;
      if (k === 'g') return this.toggleGrid(), true;
      if (k === 'c' && cur && !typing) return this.copy(cur), true;
      if (k === 'v' && cur && !typing) return this.paste(cur), true;
      if (k === 'f' && cur) return cur.openFind(), true;
      if (k === 'q') return this.requestQuit(), true;
      if (k === 'PageUp' && cur) return this.moveBy(cur, -1), true;
      if (k === 'PageDown' && cur) return this.moveBy(cur, 1), true;
      if (k === 'Tab') return this.cycle(-1), true;
    }
    if (k === 'F11' && !ctrl && !e.altKey && !e.shiftKey) {
      win.isFullscreen().then((f) => win.setFullscreen(!f));
      return true;
    }
    if (plainCtrl && !typing) {
      // Ctrl+C copies when text is selected (and clears it, so the next one interrupts); else it goes to the program
      if (k === 'c' && cur?.term.hasSelection()) {
        this.copy(cur).then(() => cur.term.clearSelection());
        return true;
      }
      if (k === 'v' && cur) return this.paste(cur), true;
    }
    if (plainCtrl) {
      // on a Mac, Ctrl+W deletes a word in the shell; Cmd+W closes the tab
      if (k === 'w' && cur && !(mac && e.ctrlKey)) return cur.requestClose(), true;
      if (k === 'q' && mac && e.metaKey) return this.requestQuit(), true; // the menu's own Quit wouldn't ask
      if (k === 'Tab') return this.cycle(1), true;
      if (k === 'PageDown') return this.cycle(1), true;
      if (k === 'PageUp') return this.cycle(-1), true;
    }
    if (e.altKey && !ctrl && !e.shiftKey && !(mac && optionSymbol(e))) {
      const digit = /^Digit([1-9])$/.exec(e.code);
      if (digit && this.tabs[+digit[1] - 1]) return this.select(this.tabs[+digit[1] - 1]), true;
    }
    return false;
  }

  /** Keys the web view would act on itself (reload, print, find, back…): never in a terminal. */
  browserKey(e) {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (['F5', 'F7', 'F12', 'BrowserBack', 'BrowserForward', 'BrowserRefresh'].includes(k)) return true;
    if (ctrl && ['r', 'p', 'u', 's', 'o', 'j', 'h', 'g', 'f', 'n'].includes(k) && !(e.target.classList?.contains('xterm-helper-textarea'))) return true;
    if (ctrl && e.shiftKey && ['i', 'j', 'c', 'r', 'delete'].includes(k)) return true;
    if (e.altKey && ['ArrowLeft', 'ArrowRight', 'Home'].includes(k)) return true;
    return false;
  }

  zoom(scale) {
    this.scale = Math.round(Math.min(3, Math.max(0.5, scale)) * 100) / 100;
    for (const t of this.tabs) t.setScale(this.scale);
    this.saveSoon();
    return true;
  }

  cycle(step) {
    const i = this.tabs.indexOf(this.cur);
    this.select(this.tabs[(i + step + this.tabs.length) % this.tabs.length]);
  }

  // ---- status and pop-ups ----

  onUpdate(u) {
    const tab = this.tabs.find((t) => t.id === u.id);
    if (!tab) return;
    tab.update(u);
    if (!u.ping) return;
    if (u.status === 'done' && u.session && u.agent === 'claude') {
      // once Claude has drawn its "Waiting for…" line: a session still waiting on background agents
      // or shells isn't done; each one finishing wakes it for a short turn of its own
      setTimeout(() => tab.status === 'done' && !/Waiting for \d+ background/.test(tab.screenText()) && this.notify(tab, 'done'), 1200);
    } else this.notify(tab, u.status);
  }

  notify(tab, status) {
    const visible = tab === this.cur || (this.gridMode && !this.single && tab.inGrid);
    if (document.hasFocus() && visible) return; // you're already looking at it
    if (tab.pinged.has(status)) return; // told you once already; again only after you've looked at the tab
    tab.pinged.add(status);
    let [text, sound] = NOTIFY[status] || NOTIFY.done;
    if (status === 'failed') text = `stopped: ${ERROR_WORDS[tab.errorKind] || 'an API error'}. Type to carry on`;
    const who = tab.session ? (tab.agent === 'codex' ? 'Codex' : 'Claude') : 'It';
    // Approve only for a permission prompt; a question from Claude needs you to read it
    const approve = status === 'waiting' && tab.wait?.kind === 'permission_prompt' && tab.agent === 'claude';
    if (this.notifyOn) {
      this.lastPopup = { id: tab.id, title: `Tab ${this.tabs.indexOf(tab) + 1}: ${tab.label()}`, text: `${who} ${text}`, approve, wait: tab.wait, status };
      invoke('popup_show', { data: this.lastPopup }).catch(() => {});
    }
    if (this.soundOn) play(sound);
    win.requestUserAttention(UserAttentionType.Informational).catch(() => {}); // the taskbar still highlights the window
  }

  onPopupAction(a) {
    const tab = this.tabs.find((t) => t.id === a.id);
    if (!tab || this.closing) return;
    if (a.action === 'approve' && a.wait) {
      invoke('tab_approve', { id: tab.id, kind: a.wait.kind, stamp: a.wait.stamp }); // stays where you are
      return;
    }
    if (a.action === 'show') {
      this.select(tab);
      this.flash(tab);
    }
  }

  /** Light up a tab's square and button for a few seconds so you can see which one it was. */
  flash(tab) {
    for (const e of [tab.btn, tab.el]) e.classList.add('flash');
    clearTimeout(tab.flashTimer);
    tab.flashTimer = setTimeout(() => [tab.btn, tab.el].forEach((e) => e.classList.remove('flash')), 3000);
  }

  /** Back at the window: every tab on screen counts as seen (in the grid, all its squares). */
  onFocus() {
    this.syncSettings();
    win.requestUserAttention(null).catch(() => {});
    for (const t of this.gridMode && !this.single ? this.gridTabs() : [this.cur]) t?.pinged.clear();
  }

  // ---- session ----

  async restore(info) {
    const live = info.liveTabs || [];
    // a reloaded page: take the tabs over from the app, as they were
    if (live.length && info.uiState) {
      const s = JSON.parse(info.uiState);
      const was = readSession(info.uiState, this);
      this.applySettings(was);
      this.scale = was.scale;
      this.gridMode = Boolean(s.grid);
      this.knownSettings = this.settings();
      this.greeted = true;
      const ids = Array.isArray(s.ids) ? s.ids : [];
      const saved = was.tabs;
      for (let i = 0; i < saved.length; i++) {
        if (!live.includes(ids[i])) continue;
        await this.newTab({ ...saved[i], inherit: false, select: false, attachId: ids[i] });
      }
      for (const id of live.filter((x) => !ids.includes(x))) await this.newTab({ inherit: false, select: false, attachId: id });
      this.cur = this.tabs[Math.min(s.current || 0, this.tabs.length - 1)] || this.tabs[0];
    } else {
      const s = readSession(await invoke('session_load').catch(() => null), this);
      this.applySettings(s);
      this.scale = s.scale;
      this.gridMode = this.primary && s.grid;
      this.knownSettings = this.settings();
      if (!this.primary) Object.assign(s, { tabs: [], current: 0 });
      if (s.size) await win.setSize(new LogicalSize(s.size[0], s.size[1])).catch(() => {});
      for (const t of s.tabs) {
        const cwdOk = t.cwd && (await invoke('path_info', { text: t.cwd, cwd: null }).catch(() => ({}))).kind === 'dir' || t.shell?.startsWith('wsl:');
        // its Claude / Codex conversation comes back; quitting it leaves you in the shell
        const launch = t.resume ? { kind: 'resume', agent: t.resume.agent, id: t.resume.id } : null;
        await this.newTab({ ...t, cwd: cwdOk ? t.cwd : '', launch, inherit: false, select: false });
      }
      if (!this.tabs.length) await this.newTab({ inherit: false, cwd: '' });
      this.cur = this.tabs[s.current] || this.tabs[0];
    }
    this.layout();
    this.select(this.cur);
  }

  /** The settings all windows share. */
  applySettings(s) {
    this.favourites = s.favourites;
    this.favColors = s.favColors;
    this.snippets = s.snippets;
    this.showRecap = s.recap;
    this.notifyOn = s.notifications;
    this.soundOn = s.sounds;
    this.resumeOn = s.resumeSessions;
    this.updateOn = s.updateCheck;
    this.coverOn = s.coverKeys;
    this.defaultShell = s.shell || this.defaultShell;
    this.connect = s.connect;
    this.setDefaultAgent(s.newTabAgent);
  }

  async snapshot() {
    const tabs = [];
    for (const t of this.tabs) {
      // what to reopen this tab with next time: only while Claude or Codex is running in it
      const running = await t.running();
      const resume = t.session && running === (t.agent === 'codex' ? 'Codex' : 'Claude Code') ? { agent: t.agent, id: t.session } : null;
      tabs.push({ name: t.name, color: t.color, cwd: await t.cwd(), note: t.note, grid: t.inGrid, shell: t.shell, recap: { prompt: t.prompt, time: t.promptTime }, resume });
    }
    const size = await win.innerSize().then(async (s) => {
      const f = await win.scaleFactor();
      return [Math.round(s.width / f), Math.round(s.height / f)];
    }).catch(() => null);
    return {
      size, scale: this.scale, grid: this.gridMode, current: Math.max(0, this.tabs.indexOf(this.cur)), tabs,
    };
  }

  settings() {
    return JSON.parse(JSON.stringify({ // a copy, to compare with later
      recap: this.showRecap, notifications: this.notifyOn, sounds: this.soundOn, update_check: this.updateOn,
      resume_sessions: this.resumeOn, cover_keys: this.coverOn, favourites: this.favourites, favourite_colours: this.favColors, snippets: this.snippets,
      new_tab_agent: this.defaultAgent, shell: this.defaultShell, connect: this.connect,
    }));
  }

  /** Pick up settings changed in another window. */
  async syncSettings() {
    if (this.saveTimer || this.closing || !this.knownSettings) return; // our own change isn't saved yet
    const raw = await invoke('session_load').catch(() => null);
    let d;
    try {
      d = JSON.parse(raw || '{}');
    } catch {
      return;
    }
    if (this.saveTimer || !Object.entries(this.knownSettings).some(([k, v]) => k in d && !same(d[k], v))) return;
    this.applySettings(readSession(raw, this));
    clearTimeout(this.saveTimer); // applying them isn't a change of ours
    this.saveTimer = null;
    this.knownSettings = this.settings();
    this.updateBtn.hidden = !(this.update && this.updateOn);
    for (const t of this.tabs) {
      t.recapRow.hidden = !this.showRecap;
      t.refit();
    }
  }

  async save() {
    clearTimeout(this.saveTimer);
    this.saveTimer = null;
    if (!this.tabs.length) return;
    const data = await this.snapshot();
    const settings = this.settings();
    // only what changed here goes over what's saved, so another window's favourites and snippets aren't undone
    const changed = Object.fromEntries(Object.entries(settings).filter(([k, v]) => !same(v, this.knownSettings?.[k])));
    await invoke('session_save', { settings, changed, window: data }).then(() => (this.knownSettings = settings)).catch(() => {});
    // the same for a reloaded page, with the live tabs' ids
    await invoke('ui_state_set', { data: JSON.stringify({ ...settings, ...data, ids: this.tabs.map((t) => t.id) }) }).catch(() => {});
  }

  saveSoon() {
    if (!this.closing && !this.saveTimer) this.saveTimer = setTimeout(() => this.save(), 1000);
  }

  /** Window ×, Alt+F4, Ctrl+Shift+Q: ask if anything is running. */
  async requestQuit() {
    if (await this.confirmRunning(this.tabs, 'Close window')) this.quit();
  }

  async quit() {
    if (this.closing) return;
    await this.save(); // before the shells go, so their folders are still readable
    this.closing = true;
    invoke('app_exit');
  }

  // ---- updates ----

  setUpdateOn(on) {
    this.updateOn = on;
    this.updateBtn.hidden = !(this.update && on);
    this.saveSoon();
    if (on) this.checkUpdate();
  }

  /** Ask GitHub for the newest release. Nothing else is sent. */
  async checkUpdate() {
    if (!this.updateOn || this.closing) return;
    try {
      const u = await checkUpdate();
      this.update = u || null;
    } catch {
      return; // offline, GitHub down, no release yet: try again tomorrow
    }
    this.updateBtn.hidden = !(this.update && this.updateOn);
    if (this.update) this.updateBtn.title = `SiteGoose Terminal ${this.update.version} is out (you have ${this.version}). Click to see what's new`;
  }

  async showUpdate() {
    const u = this.update;
    if (!u) return;
    const result = el('p', { class: 'result' });
    const body = el('div', {},
      el('p', { html: `<b>Version ${escapeHtml(u.version)} is out.</b> You have ${escapeHtml(this.version)}. What's new:` }),
      el('div', { class: 'notes', html: notesHtml(u.body) || '<p>See the release page.</p>' }),
      result);
    await dialog({
      title: `SiteGoose Terminal ${u.version}`, body, wide: true,
      buttons: [{ label: 'Later', value: null }, { label: 'Open on GitHub', value: 'page' }, { label: 'Update now', value: 'update', primary: true }],
      onButton: async (v, box) => {
        if (v === 'page') {
          openUrl(`https://github.com/${REPO}/releases`);
          return false;
        }
        if (v !== 'update') return true;
        box.querySelectorAll('button').forEach((b) => (b.disabled = true));
        result.textContent = 'Downloading…';
        try {
          await u.downloadAndInstall();
          result.innerHTML = '<b>Updated.</b> Restarting… your tabs and Claude / Codex sessions come back.';
          await this.save();
          await invoke('session_release'); // so the new copy finds the tabs free to take
          await relaunch();
        } catch (e) {
          result.textContent = `Couldn't update: ${e}. Download it from the release page instead.`;
          box.querySelectorAll('button').forEach((b) => (b.disabled = false));
        }
        return false;
      },
    });
  }

  feedback() {
    // a new GitHub issue in the browser, with this copy's version filled in. Nothing is sent from here.
    openUrl(`https://github.com/${REPO}/issues/new?body=${encodeURIComponent(`\n\n---\nSiteGoose Terminal ${this.version} on ${this.platform}`)}`);
  }

  // ---- connecting Claude Code / Codex ----

  async firstRunConnect(info) {
    this.connected = info.connected;
    if (info.connected || this.connect === false) return;
    if (this.connect === true) {
      // connected before, but the hooks are gone (an update, or a moved app): put them back quietly
      const r = await invoke('connect_run', { remove: false }).catch(() => []);
      this.connected = r.some((l) => /connected/.test(l));
      return;
    }
    this.connectBar.replaceChildren(
      el('span', { html: '<b>Connect Claude Code, Codex and Gemini?</b> Then tabs show exactly when they need you, sessions can be branched and come back after a restart, and Secret Guard keeps your keys out of what the AI reads. Your other settings are kept, with a backup.' }),
      el('button', { class: 'btn primary', text: 'Connect', 'data-testid': 'connect', onclick: () => this.runConnect(false) }),
      el('button', { class: 'btn', text: 'Not now', onclick: () => {
        this.connect = false;
        this.connectBar.hidden = true;
        this.saveSoon();
        this.tabs.forEach((t) => t.refit());
      } }));
    this.connectBar.hidden = false;
  }

  async runConnect(remove, opencode = false) {
    this.connectBar.hidden = true;
    const lines = await invoke('connect_run', { remove, opencode }).catch((e) => [String(e)]);
    this.connect = !remove;
    this.connected = !remove && lines.some((l) => /connected/.test(l));
    this.saveSoon();
    this.tabs.forEach((t) => t.refit());
    await dialog({
      title: remove ? 'Disconnected' : 'Connected',
      body: `<ul>${lines.map((l) => `<li>${escapeHtml(l)}</li>`).join('')}</ul>${remove ? '' : '<p>Restart any AI sessions that are already running, so they pick it up.</p>'}`,
      buttons: [{ label: 'OK', value: true, primary: true }],
    });
  }
}

function visibleLen(s) {
  return s.replace(/\x1b\[[0-9;]*m/g, '').length;
}

/** Small line icons for the title bar (drawn here, so they look the same everywhere). */
function icon(name) {
  const p = {
    plus: '<path d="M8 3v10M3 8h10"/>',
    folder: '<path d="M2 4.5h4l1.5 1.5H14v6.5H2z"/>',
    paste: '<rect x="3.5" y="3" width="9" height="11" rx="1"/><path d="M6 3V2h4v1"/><path d="M5.5 7h5M5.5 9.5h5M5.5 12h3"/>',
    grid: '<rect x="2.5" y="2.5" width="4.5" height="4.5"/><rect x="9" y="2.5" width="4.5" height="4.5"/><rect x="2.5" y="9" width="4.5" height="4.5"/><rect x="9" y="9" width="4.5" height="4.5"/>',
    min: '<path d="M4 8.5h8"/>',
    max: '<rect x="4" y="4" width="8" height="8"/>',
    close: '<path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/>',
  }[name];
  return `<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round">${p}</svg>`;
}

async function main() {
  const info = await invoke('init');
  document.body.classList.add(`os-${info.platform}`);
  const app = new App(info);
  window.addEventListener('keydown', (e) => {
    if (app.onKey(e)) {
      e.preventDefault();
      e.stopPropagation();
    } else if (app.browserKey(e)) e.preventDefault(); // the terminal still gets it (F5 in Midnight Commander)
  }, true);
  window.addEventListener('focus', () => app.onFocus());
  window.addEventListener('contextmenu', (e) => !e.target.closest('input, textarea, .pane') && e.preventDefault());
  await listen('tab-update', (e) => app.onUpdate(e.payload));
  await listen('tab-exit', (e) => app.tabs.find((t) => t.id === e.payload)?.close());
  await listen('popup-action', (e) => app.onPopupAction(e.payload));
  await win.onCloseRequested(async (e) => {
    e.preventDefault();
    await app.requestQuit();
  });
  // drop files on a tab: their paths are typed in (Claude Code reads PDFs, pictures etc. from a path)
  await win.onDragDropEvent(async (e) => {
    if (e.payload.type !== 'drop' || !e.payload.paths?.length) return;
    const f = await win.scaleFactor();
    const at = document.elementFromPoint(e.payload.position.x / f, e.payload.position.y / f)?.closest('.pane');
    const tab = app.tabs.find((t) => t.el === at) || app.cur;
    if (tab) tab.paste(await invoke('quote_paths', { shell: tab.shell, paths: e.payload.paths }));
  });
  await app.restore(info);
  await app.firstRunConnect(info);
  setInterval(() => !app.closing && app.save(), AUTOSAVE_MS); // catches folder changes
  setInterval(() => app.tabs.forEach((t) => t.renderRecap()), 10000); // "x min ago"
  setTimeout(() => app.checkUpdate(), 15000);
  setInterval(() => app.checkUpdate(), UPDATE_EVERY_MS);
  if (info.e2e) window.__sgt = app; // the end-to-end tests look inside
}

main();
