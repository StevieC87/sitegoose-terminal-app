import { describe, expect, it } from 'vitest';
import { findCovers, findSecrets, kindsOf } from '../src/secrets.js';
import cases from './secret-cases.json';

describe('findSecrets', () => {
  for (const [raw, kinds] of cases.cases) {
    const text = raw.replaceAll('¦', '');
    it(raw, () => expect(findSecrets(text).map((h) => h.kind)).toEqual(kinds));
  }
  it('gives the place of the value only', () => {
    const [h] = findSecrets('PASSWORD=hJ8k2Lm9Qz end');
    expect([h.start, h.end]).toEqual([9, 19]);
    expect(kindsOf([h, h])).toBe('password');
  });
});

// enough of xterm's buffer for findCovers: rows of [character, width], and whether each is wrapped
function buffer(rows) {
  const lines = rows.map(([s, isWrapped]) => {
    const cells = [];
    for (const c of s) {
      const wide = c.codePointAt(0) > 0x2e80;
      cells.push([c, wide ? 2 : 1]);
      if (wide) cells.push(['', 0]);
    }
    return {
      isWrapped: Boolean(isWrapped), length: cells.length,
      getCell: (x) => ({ getWidth: () => cells[x][1], getChars: () => (cells[x][0] === ' ' ? '' : cells[x][0]) }),
      translateToString: (trim) => (trim ? s.trimEnd() : s),
    };
  });
  return { getLine: (y) => lines[y] };
}
const key = ['sk_', 'live_', '4fKq82LmZx91TvBnQw73Rs'].join('');

describe('findCovers', () => {
  it('covers a key after wide characters', () => {
    expect(findCovers(buffer([['hello'], [`日本 ${key} x`]]), 0, 2)).toEqual([{ row: 1, col: 5, width: key.length }]);
  });
  it('covers both halves of a wrapped key, also when it starts above the screen', () => {
    const buf = buffer([[`a ${key.slice(0, 18)}`], [`${key.slice(18)} rest`, true]]);
    expect(findCovers(buf, 0, 2)).toEqual([{ row: 0, col: 2, width: 18 }, { row: 1, col: 0, width: key.length - 18 }]);
    expect(findCovers(buf, 1, 1)).toEqual([{ row: 0, col: 0, width: key.length - 18 }]);
  });
  it('leaves everything else alone', () => expect(findCovers(buffer([['ls -la'], ['total 4']]), 0, 2)).toEqual([]));
});
