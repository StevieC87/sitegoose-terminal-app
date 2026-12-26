// Finds keys, tokens and passwords in text, for the covers over keys on screen and the question
// before a paste. The same finder as src-tauri/src/secrets.rs, with the same patterns; kept here too
// because a cover has to be in place before the screen is next drawn. test/secret-cases.json checks both.

import P from './secret-patterns.json';

const KINDS = P.kinds.map((k) => ({ kind: k.kind, re: new RegExp(k.re, `g${k.flags || ''}`) }));
const ASSIGN = new RegExp(P.assign, 'gi');
const NOT_KEYS = new RegExp(P.notKeys, 'i');
const PLACEHOLDER = new RegExp(P.placeholder, 'i');
const CODE = new RegExp(P.code);

function entropy(s) {
  const n = new Map();
  for (const c of s) n.set(c, (n.get(c) || 0) + 1);
  const len = [...s].length;
  let e = 0;
  for (const c of n.values()) e -= (c / len) * Math.log2(c / len);
  return e;
}

const randomLooking = (s) => /\d/.test(s) && /[A-Za-z]/.test(s) && entropy(s) >= 2.8 && !PLACEHOLDER.test(s);

/** [{start, end, kind}] of the secrets in the text, in order, not overlapping. */
export function findSecrets(text) {
  const hits = [];
  for (const { kind, re } of KINDS) {
    for (const m of text.matchAll(re)) {
      const s = m[1] ?? m[0];
      const start = m.index + m[0].lastIndexOf(s);
      const end = start + s.length;
      if (kind === 'private key') {
        if (s.replace(/\\n|\s/g, '').length < 80 || s.includes('...')) continue;
      } else if (kind === 'password in a URL') {
        const user = text.slice(m.index + 3, start - 1);
        if (PLACEHOLDER.test(s) || CODE.test(s) || s === user || ['password', 'postgres'].includes(s.toLowerCase())) continue;
      } else if (kind === 'Slack token' ? PLACEHOLDER.test(s) : !randomLooking(s)) continue;
      hits.push({ start, end, kind });
    }
  }
  for (const m of text.matchAll(ASSIGN)) {
    const g = [3, 4, 5].find((n) => m[n] !== undefined);
    const s = m[g];
    const word = m[1].toLowerCase();
    if (NOT_KEYS.test(text.slice(Math.max(0, m.index - 40), m.index)) || CODE.test(s) || !randomLooking(s)) continue;
    const password = word.startsWith('pass');
    if (s.includes(' ') || s.length < (password ? 8 : 16)) continue;
    if (g === 5 && m[2].includes(' ') && s.length < 20) continue; // unquoted, with spaces: more likely code than a value
    const start = m.index + m[0].lastIndexOf(s);
    hits.push({ start, end: start + s.length, kind: password ? 'password' : word.includes('key') ? `secret ${word}` : word });
  }
  hits.sort((a, b) => a.start - b.start || b.end - a.end);
  const out = [];
  for (const h of hits) {
    const last = out[out.length - 1];
    if (!last || h.start >= last.end) out.push(h);
    else last.end = Math.max(last.end, h.end);
  }
  return out;
}

/** The kinds in some hits, each once: "Stripe key, password". */
export const kindsOf = (hits) => [...new Set(hits.map((h) => h.kind))].join(', ');

/**
 * Where the keys on screen are: [{row, col, width}] in cells, row 0 at the top. `buf` is xterm's
 * buffer. A line the terminal wrapped is read whole, also when it starts above the screen.
 */
export function findCovers(buf, top, rows) {
  let first = top;
  while (first > 0 && top - first < 50 && buf.getLine(first)?.isWrapped) first--;
  let text = '';
  const starts = []; // where each row's text begins
  for (let y = first; y < top + rows; y++) {
    const line = buf.getLine(y);
    if (!line) break;
    if (y > first && !line.isWrapped) text += '\n';
    starts.push(text.length);
    text += line.translateToString(!buf.getLine(y + 1)?.isWrapped);
  }
  const out = [];
  for (const h of findSecrets(text)) {
    for (let i = 0; i < starts.length; i++) {
      const y = first + i;
      const rowEnd = i + 1 < starts.length ? starts[i + 1] : text.length;
      if (y < top || rowEnd <= h.start || starts[i] >= h.end) continue;
      // characters to cells: a wide one takes two, a combined one is several characters in one
      const line = buf.getLine(y);
      let at = starts[i];
      let from = -1;
      let to = -1;
      for (let x = 0; x < line.length && at < h.end; x++) {
        const cell = line.getCell(x);
        const w = cell.getWidth();
        if (!w) continue;
        const next = at + (cell.getChars().length || 1);
        if (next > h.start) {
          if (from < 0) from = x;
          to = x + w;
        }
        at = next;
      }
      if (from >= 0) out.push({ row: y - top, col: from, width: to - from });
    }
  }
  return out;
}
