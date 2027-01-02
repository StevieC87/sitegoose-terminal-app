// One tab: its terminal, the recap line above it, its find bar, and its button in the title bar.

import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { invoke, Channel } from '@tauri-apps/api/core';
import { openUrl, openPath, revealItemInDir } from '@tauri-apps/plugin-opener';
import { el } from './ui.js';
import { findCovers } from './secrets.js';
import { freshTextBox } from './typing.js';
import { bareUrl, escapeHtml, findLinks, gluedPaths, joinLines, osc7Path, osc99Path, shortFolder, spacedPaths, timeAgo } from './text.js';

const BG = '#1e1f22';
const STATUS_COLORS = { working: '#f5a623', waiting: '#3b8beb', done: '#2ecc71', failed: '#ff3b30', stuck: '#ff3b30' };
const BADGE = { working: 'working…', waiting: 'needs you', done: 'done', failed: 'stopped', stuck: 'stuck?' };
const WORD_MIN_WIDTH = 300; // px; narrower tabs show only the status dot
const FONT = '"JetBrains Mono", "Cascadia Mono", Consolas, "DejaVu Sans Mono", "Ubuntu Mono", monospace';
const FONT_PX = 14;
// black red green yellow blue magenta cyan white, then bright versions
const THEME = {
  background: BG, foreground: '#d4d4d4', cursor: '#d4d4d4', cursorAccent: BG, selectionBackground: '#3a3d44',
  black: '#1e1f22', red: '#e06c75', green: '#98c379', yellow: '#e5c07b', blue: '#61afef', magenta: '#c678dd', cyan: '#56b6c2', white: '#abb2bf',
  brightBlack: '#5c6370', brightRed: '#ff7b86', brightGreen: '#b5e890', brightYellow: '#ffd58a', brightBlue: '#7cc4ff', brightMagenta: '#de95f0', brightCyan: '#6fd3df', brightWhite: '#ffffff',
};

export class Tab {
  constructor(app, o) {
    this.app = app;
    this.id = null;
    this.shell = o.shell;
    this.status = null;
    this.pinged = new Set(); // what this tab has pinged you about since you last looked at it
    this.errorKind = null;
    this.wait = null;
    this.prompt = o.recap?.prompt || null;
    this.promptTime = o.recap?.time || 0;
    this.usage = null;
    this.session = null;
    this.agent = 'claude';
    this.resume = o.resume || null;
    this.name = o.name || null; // your own name; overrides the terminal title
    this.autoTitle = 'shell';
    this.note = o.note || null;
    this.color = o.color || null;
    this.inGrid = o.grid !== false;
    this.recapOpen = false;
    this.cwdNow = o.cwd || null; // last known folder (reported by the shell, or asked)
    this.wide = false;
    this.unacked = 0;
    this.closed = false;
    this.build();
    this.applyColor();
  }

  // ---- building ----

  build() {
    const t = (this.term = new Terminal({
      fontFamily: FONT,
      fontSize: Math.round(FONT_PX * this.app.scale * 10) / 10,
      theme: THEME,
      scrollback: 10000,
      cursorBlink: false,
      allowProposedApi: true,
      macOptionIsMeta: true,
      rightClickSelectsWord: false,
      windowsPty: this.app.platform === 'windows' ? { backend: 'conpty' } : undefined,
      // links programs mark themselves (OSC 8), e.g. Claude Code: Ctrl+click opens them
      linkHandler: { activate: (e, uri, range) => (e.ctrlKey || e.metaKey) && this.openMarked(uri, range), allowNonHttpProtocols: true },
    }));
    this.fit = new FitAddon();
    this.search = new SearchAddon();
    t.loadAddon(this.fit);
    t.loadAddon(this.search);
    t.loadAddon(new Unicode11Addon());
    t.unicode.activeVersion = '11';
    t.onData((d) => this.send(d));
    t.onBinary((d) => this.send(d, true));
    t.onTitleChange((title) => {
      if (title) {
        this.autoTitle = title;
        this.renderTitle();
        this.renderRecap();
      }
    });
    t.onResize(({ cols, rows }) => this.id && invoke('tab_resize', { id: this.id, cols, rows }));
    // the shell says where it is: OSC 7 (bash, zsh, fish, Git Bash, WSL), OSC 9;9 (PowerShell, cmd)
    t.parser.registerOscHandler(7, (data) => this.setCwd(osc7Path(data, this.app.platform === 'windows' && !String(this.shell).startsWith('wsl:'))));
    t.parser.registerOscHandler(9, (data) => {
      const p = osc99Path(data);
      if (!p) return false;
      this.setCwd(p);
      return true;
    });
    t.registerLinkProvider({ provideLinks: (y, cb) => this.provideLinks(y, cb) });
    // keys on screen are covered before the next redraw; scrolling and resizing move the covers
    t.onWriteParsed(() => this.placeCovers());
    t.onScroll(() => this.placeCovers());
    t.onRender(() => this.coverTop !== t.buffer.active.viewportY && this.placeCovers());
    this.search.onDidChangeResults?.(({ resultCount }) => {
      if (this.findInfo) this.findInfo.textContent = this.findEntry.value && !resultCount ? 'not found' : '';
    });

    // recap line: folder · your last request · when, plus a note you can type
    this.recapDot = el('span', { class: 'rdot' });
    this.recapText = el('span', { class: 'rtext' });
    this.noteEntry = el('input', { class: 'note', placeholder: '✎ add a note for this tab', value: this.note || '', spellcheck: 'false' });
    this.noteEntry.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        this.saveNote();
        this.focus();
      } else if (e.key === 'Escape') {
        this.noteEntry.value = this.note || '';
        this.focus();
      }
    });
    this.noteEntry.addEventListener('blur', () => this.saveNote());
    const paneClose = el('button', { class: 'pclose', title: 'Close this tab', html: '&#x2715;', onclick: (e) => (e.stopPropagation(), this.requestClose()) });
    this.recapRow = el('div', { class: 'recap' }, this.recapDot, this.recapText, this.noteEntry, paneClose);
    this.recapRow.addEventListener('pointerdown', (e) => this.app.paneDragStart(e, this));

    // find bar (Ctrl+Shift+F): Enter / Shift+Enter for next / previous, Esc closes
    this.findEntry = el('input', { class: 'find-entry', placeholder: 'Find in this tab', spellcheck: 'false' });
    this.findInfo = el('span', { class: 'find-info' });
    this.findEntry.addEventListener('input', () => this.find(1, true));
    this.findEntry.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') this.closeFind();
      else if (e.key === 'Enter') this.find(e.shiftKey ? -1 : 1);
      else return;
      e.preventDefault();
    });
    this.findRow = el('div', { class: 'findbar', hidden: true },
      this.findInfo,
      el('button', { class: 'ib', title: 'Next', html: '&#x2193;', onclick: () => this.find(1) }),
      el('button', { class: 'ib', title: 'Previous', html: '&#x2191;', onclick: () => this.find(-1) }),
      this.findEntry);

    this.body = el('div', { class: 'tbody' });
    this.el = el('div', { class: 'pane' }, this.recapRow, this.findRow, this.body);
    this.el.addEventListener('pointerdown', () => this.app.cur !== this && this.app.select(this, false), true);
    this.body.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      this.app.termMenu(e, this);
    });

    // the tab button in the title bar
    this.numEl = el('span', { class: 'num' });
    this.titleEl = el('span', { class: 'ttitle', text: this.label() });
    this.dot = el('span', { class: 'sdot', hidden: true, text: '●' });
    this.badge = el('span', { class: 'badge', hidden: true });
    this.more = el('button', { class: 'more', title: 'Tab options', html: '&#x25BE;', onclick: (e) => (e.stopPropagation(), this.app.tabMenu(this, this.more)) });
    this.closeBtn = el('button', { class: 'tclose', title: 'Close tab', html: '&#x2715;', onclick: (e) => (e.stopPropagation(), this.requestClose()) });
    this.btn = el('div', { class: 'tab', 'data-testid': 'tab' }, this.numEl, this.titleEl, this.dot, this.badge, this.more, this.closeBtn);
    this.btn.addEventListener('pointerdown', (e) => this.app.tabPointerDown(e, this));
    this.btn.addEventListener('dblclick', (e) => (e.target === this.titleEl || e.target === this.btn || e.target === this.numEl) && this.rename());
    this.btn.addEventListener('auxclick', (e) => e.button === 1 && this.requestClose());
    this.btn.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      this.app.tabMenu(this, null, e);
    });
    new ResizeObserver(() => this.onBtnSize()).observe(this.btn);
    this.renderRecap();
  }

  /** Put the terminal on the page and start the shell (or take over a live one after a reload). */
  async start({ cwd, launch, resume, greet, attachId }) {
    this.term.open(this.body);
    freshTextBox(this.term, this.app.platform === 'macos');
    // the covers lie on the terminal's own screen, so its padding and zoom are theirs too; clicks go through them
    this.covers = el('div', { class: 'covers' });
    this.body.querySelector('.xterm-screen').append(this.covers);
    // a paste that comes in on its own (Shift+Insert, middle click, the system's menu) is checked like ours
    this.body.addEventListener('paste', (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.paste(e.clipboardData?.getData('text/plain'));
    }, true);
    this.resizer = new ResizeObserver(() => this.refit());
    this.resizer.observe(this.body);
    const ch = new Channel();
    ch.onmessage = (buf) => this.output(buf);
    const size = this.app.termSize();
    if (attachId) {
      this.id = attachId;
      const kept = await invoke('tab_attach', { id: attachId, channel: ch });
      this.term.write(new Uint8Array(kept));
      // a full-screen program draws itself again on a size change
      const { cols, rows } = this.term;
      await invoke('tab_resize', { id: this.id, cols, rows: Math.max(2, rows - 1) });
      setTimeout(() => invoke('tab_resize', { id: this.id, cols: this.term.cols, rows: this.term.rows }), 60);
      return;
    }
    if (greet) this.term.write(this.app.banner());
    const r = await invoke('tab_spawn', { cwd: cwd || '', shell: this.shell, launch: launch || null, resume: resume || null, cols: size.cols, rows: size.rows, channel: ch });
    this.id = r.id;
    this.shell = r.shell;
    this.refit();
    // it may have changed size while the shell started, when there was no id to report it with
    invoke('tab_resize', { id: this.id, cols: this.term.cols, rows: this.term.rows });
  }

  output(buf) {
    const bytes = new Uint8Array(buf);
    this.term.write(bytes, () => {
      // tell the shell's side the page has caught up, in batches
      this.unacked += bytes.length;
      if (this.unacked > 65536) this.flushAck();
      else this.ackTimer ||= setTimeout(() => this.flushAck(), 50);
    });
  }

  flushAck() {
    clearTimeout(this.ackTimer);
    this.ackTimer = null;
    if (!this.unacked) return;
    if (!this.id) {
      // output can arrive before tab_spawn has told us the id: confirm it once we know
      this.ackTimer = setTimeout(() => this.flushAck(), 50);
      return;
    }
    invoke('tab_ack', { id: this.id, n: this.unacked });
    this.unacked = 0;
  }

  send(data, binary = false) {
    if (!this.id || this.closed) return;
    // binary (old-style mouse reports): one byte per character, sent as such
    invoke('tab_write', { id: this.id, data, binary });
  }

  /** Text goes in only after the question about keys, if there's one in it and an AI tool is running. */
  async paste(text) {
    const t = text && (await this.app.checkPaste(this, text));
    if (t && !this.closed) this.term.paste(t);
    this.focus();
  }

  /** Cover keys on screen, for screenshots and screen sharing. Only the picture: copying gives the real text. */
  placeCovers() {
    if (!this.covers) return;
    const buf = this.term.buffer.active;
    this.coverTop = buf.viewportY;
    const want = this.app.coverOn ? findCovers(buf, buf.viewportY, this.term.rows) : [];
    const key = want.map((c) => `${c.row},${c.col},${c.width}`).join(' ') + `/${this.term.cols}x${this.term.rows}`;
    if (key === this.coverKey) return;
    this.coverKey = key;
    // in parts of the screen's size, so zooming needs nothing here
    const pct = (n, of) => `${(n / of) * 100}%`;
    this.covers.replaceChildren(...want.map((c) => el('div', { class: 'cover', style: {
      left: pct(c.col, this.term.cols), width: pct(c.width, this.term.cols), top: pct(c.row, this.term.rows), height: pct(1, this.term.rows),
    } })));
  }

  refit() {
    if (!this.body.isConnected || this.body.offsetWidth < 20 || this.body.offsetHeight < 20) return;
    try {
      this.fit.fit();
    } catch {
      // not laid out yet
    }
    this.placeCovers();
  }

  focus() {
    this.term.focus();
  }

  setScale(scale) {
    this.term.options.fontSize = Math.round(FONT_PX * scale * 10) / 10;
    this.refit();
  }

  // ---- folder ----

  setCwd(p) {
    if (!p) return false;
    this.cwdNow = p;
    if (this.id) invoke('tab_set_cwd', { id: this.id, cwd: p });
    this.renderRecap();
    return true;
  }

  async cwd() {
    if (this.id && !this.closed) {
      const c = await invoke('tab_cwd', { id: this.id }).catch(() => null);
      if (c) this.cwdNow = c;
    }
    return this.cwdNow;
  }

  // ---- status ----

  update(u) {
    this.errorKind = u.errorKind;
    this.wait = u.wait;
    if (u.prompt && (u.prompt !== this.prompt || u.promptTime !== this.promptTime)) {
      this.prompt = u.prompt;
      this.promptTime = u.promptTime;
    }
    this.usage = u.usage;
    if (u.session !== this.session) {
      this.session = u.session;
      this.app.saveSoon(); // a new session: keep the session file up to date for a crash
    }
    this.agent = u.agent;
    if (u.status !== this.status) {
      this.status = u.status;
      this.renderStatus();
    }
    this.renderRecap();
  }

  renderStatus() {
    const s = this.status;
    const color = s ? STATUS_COLORS[s] : null;
    this.dot.hidden = !s || this.wide;
    this.dot.style.color = color;
    this.badge.hidden = !s || !this.wide;
    this.badge.textContent = s ? BADGE[s] : '';
    this.badge.className = `badge${s ? ' b-' + s : ''}`;
    this.recapDot.style.color = color;
    this.recapDot.textContent = s ? '●' : '';
    this.recapDot.title = s ? BADGE[s] : '';
    for (const e of [this.btn, this.el]) {
      for (const k of Object.keys(BADGE)) e.classList.toggle('ct-' + k, s === k);
    }
  }

  onBtnSize() {
    const wide = this.btn.offsetWidth >= WORD_MIN_WIDTH;
    if (wide !== this.wide) {
      this.wide = wide;
      this.renderStatus();
    }
  }

  label() {
    return this.name || this.autoTitle;
  }

  renderTitle() {
    this.titleEl.textContent = this.label();
  }

  renderRecap() {
    const where = shortFolder(this.cwdNow, this.app.home, this.recapOpen);
    const parts = [];
    if (where) parts.push(`<span class="dim">${escapeHtml(where)}</span>`);
    if (this.prompt) parts.push(`you asked: <b>${escapeHtml(this.prompt)}</b> <span class="dim">· ${timeAgo(this.promptTime)}</span>`);
    if (this.usage) parts.push(`<span class="dim">${escapeHtml(this.usage)}</span>`);
    this.recapText.innerHTML = parts.join('&nbsp;&nbsp;&nbsp;');
    const tip = [this.label()];
    if (this.name && ![this.name, 'shell'].includes(this.autoTitle)) tip.push(this.autoTitle); // your name hides the program's own title
    const full = shortFolder(this.cwdNow, this.app.home, true);
    if (full) tip.push(full);
    if (this.prompt) tip.push(`You asked (${timeAgo(this.promptTime)}): ${this.prompt.slice(0, 200)}`);
    if (this.usage) tip.push(`Context: ${this.usage.split(' ')[0]} used`);
    if (this.note) tip.push(`Note: ${this.note}`);
    this.btn.title = tip.join('\n');
  }

  toggleRecap() {
    this.recapOpen = !this.recapOpen;
    this.recapRow.classList.toggle('open', this.recapOpen);
    this.renderRecap();
  }

  saveNote() {
    const note = this.noteEntry.value.trim() || null;
    if (note !== this.note) {
      this.note = note;
      this.renderRecap();
      this.app.saveSoon();
    }
  }

  // ---- colour, number, name ----

  applyColor() {
    this.btn.style.setProperty('--tab-color', this.color || 'transparent');
    this.el.style.setProperty('--tab-color', this.color || 'transparent');
    this.el.classList.toggle('colored', Boolean(this.color));
    this.numEl.style.color = this.color || '';
    this.numEl.style.fontWeight = this.color ? 'bold' : '';
  }

  setColor(c) {
    this.color = c;
    this.applyColor();
  }

  setNum(n) {
    this.numEl.textContent = String(n);
  }

  /** Edit the name right in the tab: Enter saves (even unchanged: that pins it), Esc cancels,
   * clicking away saves only an edit, empty = automatic. */
  rename() {
    if (this.editing) return;
    this.editing = true;
    const start = this.label();
    const input = el('input', { class: 'tedit', value: start, spellcheck: 'false' });
    this.titleEl.replaceWith(input);
    input.focus();
    input.select();
    const finish = (commit, onlyIfChanged) => {
      if (!this.editing) return;
      this.editing = false;
      const text = input.value.trim();
      if (commit && !(onlyIfChanged && text === start)) {
        this.name = text || null;
        this.app.saveSoon();
      }
      input.replaceWith(this.titleEl);
      this.renderTitle();
      this.renderRecap();
      if (this.app.cur === this) this.focus();
    };
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') finish(true, false);
      else if (e.key === 'Escape') finish(false);
    });
    input.addEventListener('blur', () => finish(true, true));
    input.addEventListener('pointerdown', (e) => e.stopPropagation());
  }

  // ---- find ----

  openFind() {
    const sel = this.term.getSelection();
    this.findRow.hidden = false;
    if (sel && !sel.includes('\n')) this.findEntry.value = sel.trim();
    this.findEntry.focus();
    this.findEntry.select();
    this.refit();
  }

  closeFind() {
    this.findRow.hidden = true;
    this.search.clearDecorations();
    this.term.clearSelection();
    this.refit();
    this.focus();
  }

  /** Caseless unless you type capitals; a fresh search starts from the newest line. */
  find(step, fresh = false) {
    const text = this.findEntry.value;
    if (!text) {
      this.search.clearDecorations();
      this.findInfo.textContent = '';
      return;
    }
    const opts = { caseSensitive: /[A-Z]/.test(text), decorations: { matchOverviewRuler: '#e5c07b', activeMatchColorOverviewRuler: '#ffffff', matchBackground: '#4b3f1e', activeMatchBackground: '#7a6420' } };
    if (fresh) this.term.clearSelection();
    const found = step < 0 || fresh ? this.search.findPrevious(text, opts) : this.search.findNext(text, opts);
    this.findInfo.textContent = found ? '' : 'not found';
  }

  // ---- links ----

  async provideLinks(y, cb) {
    const asked = (this.linkAsk = (this.linkAsk || 0) + 1);
    const spaced = await this.spacedAt(y).catch(() => []);
    // the mouse is on another line by now: xterm would take these for that line's
    if (asked === this.linkAsk) cb([...spaced, ...this.linksAt(y)]);
  }

  /** The line on screen that row y belongs to: rows the terminal wrapped itself belong together. */
  lineAt(y) {
    const buf = this.term.buffer.active;
    const row = (i) => buf.getLine(i)?.translateToString(true) ?? null;
    let s = y - 1;
    while (s > 0 && buf.getLine(s)?.isWrapped) s--;
    let e = y - 1;
    while (buf.getLine(e + 1)?.isWrapped) e++;
    const cols = this.term.cols;
    let text = '';
    for (let i = s; i <= e; i++) text += i < e ? (buf.getLine(i)?.translateToString(false) ?? '') : row(i);
    const pos = (idx) => ({ x: (idx % cols) + 1, y: s + Math.floor(idx / cols) + 1 });
    // and the rows around it, for a path Claude broke onto the next line itself
    const first = Math.max(0, y - 4);
    const lines = [];
    for (let i = first; i < y + 3; i++) lines.push(row(i) ?? '');
    return { text, pos, first, lines };
  }

  /** Links to paths with spaces in them, which only the disk can tell the end of. */
  async spacedAt(y) {
    const { text, pos, first, lines } = this.lineAt(y);
    const found = spacedPaths(text).map((ways) => ({ ways, pos }));
    for (const sep of [' ', '']) {
      const j = joinLines(lines, y - 1 - first, sep);
      if (j) found.push(...spacedPaths(j.text).map((ways) => ({ ways, pos: (i) => ({ x: j.from[i].col + 1, y: first + j.from[i].line + 1 }) })));
    }
    if (!found.length) return [];
    const hits = await invoke('paths_first', { groups: found.map((f) => f.ways.map((w) => w.text)), cwd: await this.cwd(), shell: this.shell });
    return found.flatMap(({ ways, pos: at }, n) => {
      const w = ways[hits[n] ?? -1];
      if (!w) return [];
      const a = at(w.start);
      const b = at(w.end - 1);
      return a.y > y || b.y < y ? [] : [this.link(a, b, [w.text], false)];
    }).sort((a, b) => b.text.length - a.text.length);
  }

  /** Links and paths on screen line y (1-based) for Ctrl+click, including paths broken over lines. */
  linksAt(y) {
    const { text, pos, first, lines } = this.lineAt(y);
    const plain = [];
    for (const m of findLinks(text)) {
      const a = pos(m.start);
      const b = pos(m.end - 1);
      if (a.y > y || b.y < y) continue;
      plain.push(this.link(a, b, [m.text], m.url));
    }
    // a path Claude broke onto the next line itself. It comes before its own half on this line, which
    // xterm would open instead, but after web links
    const glued = gluedPaths(lines, y - 1 - first).map((g) => {
      const a = g.ranges[0];
      const b = g.ranges[g.ranges.length - 1];
      const halves = plain.filter((l) => !l.url && g.candidates.includes(l.text)).map((l) => l.text);
      return this.link({ x: a.start + 1, y: first + a.line + 1 }, { x: b.end, y: first + b.line + 1 }, g.candidates, false, halves);
    });
    return [...plain.filter((l) => l.url), ...glued, ...plain.filter((l) => !l.url)];
  }

  /** `web`: which of them may be a web address without https://, if none is on disk. */
  link(start, end, candidates, url, web = candidates) {
    return {
      range: { start, end },
      text: candidates[0],
      candidates,
      url,
      web,
      decorations: { underline: true, pointerCursor: true },
      activate: (e) => (e.ctrlKey || e.metaKey) && this.open(candidates, url, web),
    };
  }

  /** A link the program marked itself. One that doesn't open (e.g. half a path split over two lines) is read
   * off the screen instead. */
  async openMarked(uri, range) {
    if ((await this.open([uri], true)) || !range) return;
    const { x, y } = range.start;
    for (const l of [...(await this.spacedAt(y).catch(() => [])), ...this.linksAt(y)]) {
      const after = l.range.start.y < y || l.range.start.x <= x;
      const before = l.range.end.y > y || l.range.end.x >= x;
      if (after && before && (await this.open(l.candidates, l.url, l.web))) return;
    }
  }

  /** True if something was opened: a clicked link in the browser, a folder in the file manager, or show a file in its folder. */
  async open(candidates, url, web = candidates) {
    if (url || /^[a-z][a-z0-9+.-]*:\/\//i.test(candidates[0])) {
      if (/^(https?|ftp|mailto):/i.test(candidates[0])) return openUrl(candidates[0]).then(() => true);
      if (/^file:\/\//i.test(candidates[0])) candidates = [osc7Path(candidates[0], this.app.platform === 'windows')];
      else return false;
    }
    const cwd = await this.cwd();
    for (const c of candidates) {
      if (!c) continue;
      const info = await invoke('path_info', { text: c, cwd, shell: this.shell });
      if (info.kind === 'dir') return openPath(info.path).then(() => true);
      if (info.kind === 'file') return revealItemInDir(info.path).then(() => true);
    }
    const address = web.map((c) => c && bareUrl(c)).find(Boolean);
    if (address) return openUrl(address).then(() => true);
    return false;
  }

  // ---- closing ----

  async running() {
    if (!this.id || this.closed) return null;
    const r = await invoke('tab_running', { ids: [this.id] }).catch(() => ({}));
    return r[this.id] || null;
  }

  /** Close from the ×, middle-click, menu or Ctrl+Shift+W: ask first if something is running. */
  async requestClose() {
    const what = await this.running();
    if (what && !(await this.app.confirm(`${what} is still running in “${this.label()}”.`, 'Closing the tab will stop it.', 'Close tab'))) return;
    this.close();
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    if (this.id) invoke('tab_kill', { id: this.id });
    this.app.removeTab(this);
  }

  dispose() {
    this.resizer?.disconnect();
    clearTimeout(this.ackTimer);
    this.term.dispose();
  }

  /** The live screen's text (for "Waiting for N background…"), even if you scrolled up. */
  screenText() {
    const buf = this.term.buffer.active;
    const out = [];
    for (let i = buf.baseY; i < buf.baseY + this.term.rows; i++) out.push(buf.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  }
}
