// Plain logic with no window or terminal in it, so it can be tested on its own: links and paths
// in terminal text, folders reported by shells, short times, release notes, the saved session.

// Ctrl+click targets: web links, and file/folder paths (absolute, ~/..., ./..., a/b relative, and on
// Windows C:\... or .\...), with an optional :line:col
export const URL_RE = /\b(?:https?|ftp|file):\/\/[^\s<>"'`]*[^\s<>"'`.,;:!?)\]]/g;
export const PATH_RES = [
  // a web address without https:// (claude.ai/settings, www.x.com): a path until nothing by that name is on disk
  /\b(?:www\.[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,24}\b(?!\/)|(?:[a-z0-9-]+\.)+[a-z]{2,24}(?::\d+)?\/(?:[^\s<>"'`]*[^\s<>"'`.,;:!?)\]])?)/gi,
  /(?:~|\.{1,2})?\/[\w.\-@+%~/]*[\w\-@+%~/](?::\d+){0,2}/g,
  /\b[\w.\-@+]+(?:\/[\w.\-@+%]+)+(?::\d+){0,2}/g,
  /\b[A-Za-z]:[\\/][^\s<>"'`|*?]*[^\s<>"'`|*?.,;:!)\]](?::\d+){0,2}/g,
  /(?:~|\.{1,2})\\[^\s<>"'`|*?:]*[^\s<>"'`|*?.,;:!)\]](?::\d+){0,2}/g,
];
const PATHISH_END = /[\w.\-@+%~/\\]$/;
// a continuation line is indented (Claude indents the rest of a path it breaks)
const PATHISH_START = /^\s+[\w.\-@+%~/\\]/;

function matchesOf(re, text) {
  const out = [];
  for (const m of text.matchAll(new RegExp(re.source, re.flags))) out.push({ start: m.index, end: m.index + m[0].length, text: m[0] });
  return out;
}

/** "claude.ai/settings" as a web address, or null when it doesn't look like one. */
export function bareUrl(text) {
  return /^(?:www\.[a-z0-9.-]+\.[a-z]{2,24}|(?:[a-z0-9-]+\.)+[a-z]{2,24}(?::\d+)?\/)/i.test(text) ? `https://${text}` : null;
}

/** Every path match on a text, the longest kept where they overlap ("src/a.rs", not its "/a.rs"). */
function pathMatches(text, taken = []) {
  const all = PATH_RES.flatMap((re) => matchesOf(re, text)).sort((a, b) => b.end - b.start - (a.end - a.start));
  const kept = [];
  for (const m of all) if (![...taken, ...kept].some((f) => m.start < f.end && f.start < m.end)) kept.push(m);
  return kept;
}

/** Links and paths on one line: [{start, end, text, url}] without overlaps, links first. */
export function findLinks(text) {
  const urls = matchesOf(URL_RE, text).map((m) => ({ ...m, url: true }));
  const paths = pathMatches(text, urls).map((m) => ({ ...m, url: false }));
  return [...urls, ...paths].sort((a, b) => a.start - b.start);
}

/**
 * Paths with spaces in them ("C:\\Program Files\\Git", "/a/b c.pdf"). Only the disk knows where one ends,
 * so each comes as [{start, end, text}], the ways to read it, longest first.
 */
export function spacedPaths(text) {
  const urls = matchesOf(URL_RE, text);
  const out = [];
  for (const { start } of pathMatches(text, urls).sort((a, b) => a.start - b.start).slice(0, 8)) {
    const run = /^[^\s"`<>|]+(?: [^\s"`<>|]+){1,12}/.exec(text.slice(start));
    if (!run) continue;
    const ways = new Set();
    for (const w of run[0].matchAll(/ \S+/g)) {
      const whole = run[0].slice(0, w.index + w[0].length);
      if (/[)\]]$/.test(whole)) ways.add(whole);
      const bare = whole.replace(/[.,;:!?)\]']+$/, '');
      if (bare.trimEnd().includes(' ')) ways.add(bare.trimEnd());
    }
    out.push([...ways].sort((a, b) => b.length - a.length).map((t) => ({ start, end: start + t.length, text: t })));
  }
  return out.filter((ways) => ways.length);
}

/**
 * The lines around `here` that a program may have broken a path over, as one text: {text, from, joins},
 * with where each character came from ({line, col}, null for `sep`). Null when there's nothing to join.
 */
export function joinLines(lines, here, sep = '') {
  const at = (i) => (i >= 0 && i < lines.length ? lines[i].replace(/\s+$/, '') : null);
  if (!at(here)) return null;
  let first = here;
  let last = here;
  for (let k = 1; k <= 3; k++) {
    const up = at(here - k);
    if (!up || !PATHISH_END.test(up) || !PATHISH_START.test(at(first))) break;
    first = here - k;
  }
  for (let k = 1; k <= 3; k++) {
    const down = at(here + k);
    if (!down || !PATHISH_END.test(at(last)) || !PATHISH_START.test(down)) break;
    last = here + k;
  }
  if (first === last) return null;
  let joined = '';
  const from = [];
  const joins = [];
  for (let i = first; i <= last; i++) {
    const text = at(i);
    const lead = i === first ? 0 : text.length - text.replace(/^\s+/, '').length;
    if (i > first) {
      joined += sep;
      for (let c = 0; c < sep.length; c++) from.push(null);
      joins.push(joined.length);
    }
    for (let c = lead; c < text.length; c++) {
      joined += text[c];
      from.push({ line: i, col: c });
    }
  }
  return { text: joined, from, joins };
}

/**
 * Paths a program broke onto the next line itself (Claude Code puts a real newline, plus indent, in
 * long paths, so the terminal only sees half). `lines` are the screen lines around `here` (an index
 * into it). Returns [{ranges: [{line, start, end}], candidates}] for each path crossing a break
 * that touches line `here`; candidates are the ways to read it, longest first, since half a path
 * can be a real folder too.
 */
export function gluedPaths(lines, here) {
  const glued = joinLines(lines, here);
  if (!glued) return []; // nothing glued: the usual matching already covers it
  const { text: joined, from, joins } = glued;
  const out = [];
  {
    for (const m of pathMatches(joined)) {
      const inner = joins.filter((j) => m.start < j && j < m.end);
      if (!inner.length) continue;
      const lineSet = new Set(from.slice(m.start, m.end).map((f) => f.line));
      if (!lineSet.has(here)) continue;
      const ranges = [];
      for (let i = m.start; i < m.end; i++) {
        const f = from[i];
        const r = ranges[ranges.length - 1];
        if (r && r.line === f.line && r.end === f.col) r.end++;
        else ranges.push({ line: f.line, start: f.col, end: f.col + 1 });
      }
      const starts = [m.start, ...inner];
      const ends = [m.end, ...inner];
      const cands = new Set();
      for (const a of starts) for (const b of ends) if (b > a) cands.add(joined.slice(a, b));
      out.push({ ranges, candidates: [...cands].sort((x, y) => y.length - x.length) });
    }
  }
  return out;
}

/**
 * The folder a shell reported: OSC 7 (`file://host/path`, bash, zsh, fish, Git Bash, WSL) or the
 * body of OSC 9;9 (PowerShell, cmd). Git Bash's /c/Users/… becomes C:\Users\… on Windows.
 */
export function osc7Path(data, windows) {
  const m = /^file:\/\/[^/]*(\/.*)$/.exec(data);
  if (!m) return null;
  let p;
  try {
    p = decodeURIComponent(m[1]);
  } catch {
    p = m[1];
  }
  const drive = /^\/([A-Za-z])(\/.*)?$/.exec(p);
  if (windows && drive) return `${drive[1].toUpperCase()}:${(drive[2] || '/').replace(/\//g, '\\')}`;
  return p;
}

export function osc99Path(data) {
  if (!data.startsWith('9;')) return null;
  const p = data.slice(2).replace(/^"|"$/g, '');
  return p || null;
}

/** A folder shown short: home as ~, and (unless `full`) only its last two parts when long. */
export function shortFolder(cwd, home, full = false) {
  if (!cwd) return '';
  const sep = cwd.includes('\\') && !cwd.includes('/') ? '\\' : '/';
  const h = (home || '').replace(/[\\/]+$/, '');
  const same = (a, b) => (sep === '\\' ? a.toLowerCase() === b.toLowerCase() : a === b);
  let where = cwd;
  if (h && (same(cwd, h) || same(cwd.slice(0, h.length + 1), h + sep))) where = '~' + cwd.slice(h.length);
  if (full || where.length <= 32) return where;
  return '…' + sep + where.split(sep).filter(Boolean).slice(-2).join(sep);
}

export function timeAgo(t, now = Date.now() / 1000) {
  const s = Math.max(0, now - (t || 0));
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}

export function escapeHtml(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
}

/** Release notes (CHANGELOG markdown) as HTML: wrapped lines joined, **bold**, • bullets. */
export function notesHtml(md) {
  const lines = [];
  for (const line of String(md || '').trim().split('\n')) {
    const s = line.trim();
    if (line.startsWith(' ') && lines.length && s) lines[lines.length - 1] += ' ' + s;
    else lines.push(s);
  }
  return lines
    .map((l) => escapeHtml(l).replace(/`/g, '').replace(/\*\*(.+?)\*\*/g, '<b>$1</b>').replace(/^- /, '•&nbsp; '))
    .map((l) => (l ? `<p>${l}</p>` : ''))
    .join('');
}

/** "1.2.3" or "v1.2" → [1, 2, 3]; compares newest first. */
export function versionNewer(a, b) {
  const v = (s) => (String(s || '').match(/\d+/g) || []).slice(0, 3).map(Number);
  const [x, y] = [v(a), v(b)];
  for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0);
  return false;
}

// tab colours you can pick (kept away from the status orange/blue/green)
export const TAB_COLORS = [
  ['Red', '#e5484d'], ['Pink', '#e93d82'], ['Purple', '#8e4ec6'], ['Indigo', '#5b5bd6'], ['Cyan', '#00a2c7'],
  ['Teal', '#12a594'], ['Lime', '#99d52a'], ['Yellow', '#ffe629'], ['Brown', '#ad7f58'], ['White', '#eeeeee'],
];
const COLOR_SET = new Set(TAB_COLORS.map((c) => c[1]));
const SESSION_ID = /^[A-Za-z0-9-]{8,64}$/;
const str = (v, max) => (typeof v === 'string' && v ? v.slice(0, max) : null);

/**
 * The saved session, checked field by field: a broken or hand-edited file can't break start-up,
 * and nothing in it reaches a command line unchecked.
 */
export function readSession(raw, { agents = [], shells = [] } = {}) {
  let d = {};
  try {
    d = JSON.parse(raw || '{}');
  } catch {
    d = {};
  }
  if (!d || typeof d !== 'object' || Array.isArray(d)) d = {};
  const on = (v) => v !== false;
  const resumeOn = on(d.resume_sessions);
  const shellIds = new Set(shells.map((s) => s.id));
  const tabs = (Array.isArray(d.tabs) ? d.tabs : []).filter((t) => t && typeof t === 'object').slice(0, 50).map((t) => {
    const r = t.resume;
    const resume = resumeOn && r && ['claude', 'codex'].includes(r.agent) && SESSION_ID.test(String(r.id)) ? { agent: r.agent, id: String(r.id) } : null;
    const recap = t.recap && typeof t.recap === 'object' ? t.recap : {};
    return {
      cwd: str(t.cwd, 4096),
      name: str(t.name, 200),
      note: str(t.note, 300),
      color: COLOR_SET.has(t.color) ? t.color : null,
      grid: on(t.grid),
      shell: shellIds.has(t.shell) ? t.shell : null,
      recap: { prompt: str(recap.prompt, 400), time: typeof recap.time === 'number' ? recap.time : 0 },
      resume,
    };
  });
  const favourites = (Array.isArray(d.favourites) ? d.favourites : []).filter((f) => typeof f === 'string' && f).slice(0, 50);
  const favColors = {};
  if (d.favourite_colours && typeof d.favourite_colours === 'object') {
    for (const [f, c] of Object.entries(d.favourite_colours)) if (favourites.includes(f) && COLOR_SET.has(c)) favColors[f] = c;
  }
  const snippets = (Array.isArray(d.snippets) ? d.snippets : [])
    .filter((s) => s && typeof s.title === 'string' && typeof s.text === 'string')
    .slice(0, 100)
    .map((s) => ({ title: s.title, text: s.text }));
  const size = Array.isArray(d.size) && d.size.length === 2 && d.size.every((n) => Number.isFinite(n)) ? d.size.map((n, i) => Math.min(Math.max(n, i ? 240 : 360), 10000)) : null;
  const scale = Number.isFinite(d.scale) ? Math.min(3, Math.max(0.5, d.scale)) : 1;
  const current = Number.isInteger(d.current) && d.current >= 0 && d.current < tabs.length ? d.current : 0;
  return {
    size, scale, tabs, current, favourites, favColors, snippets,
    grid: Boolean(d.grid),
    recap: on(d.recap),
    notifications: on(d.notifications),
    sounds: on(d.sounds),
    updateCheck: on(d.update_check),
    coverKeys: on(d.cover_keys),
    resumeSessions: resumeOn,
    newTabAgent: agents.some((a) => a.cmd === d.new_tab_agent) ? d.new_tab_agent : null,
    shell: shellIds.has(d.shell) ? d.shell : (shells[0]?.id ?? null),
    connect: d.connect === true ? true : d.connect === false ? false : null,
  };
}
