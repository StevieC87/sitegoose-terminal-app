import { describe, expect, it } from 'vitest';
import { bareUrl, findLinks, gluedPaths, notesHtml, osc7Path, osc99Path, readSession, shortFolder, spacedPaths, joinLines, timeAgo, versionNewer } from '../src/text.js';

describe('findLinks', () => {
  it('finds web links without trailing punctuation', () => {
    const l = findLinks('see https://sitegoose.com/a?b=1. ok');
    expect(l).toEqual([{ start: 4, end: 31, text: 'https://sitegoose.com/a?b=1', url: true }]);
  });
  it('finds Linux, relative and home paths with :line:col', () => {
    const texts = findLinks('edit ~/x/y.js:12:3 and ./a/b and src/main.rs:9 and /etc/hosts').map((l) => l.text);
    expect(texts).toEqual(['~/x/y.js:12:3', './a/b', 'src/main.rs:9', '/etc/hosts']);
  });
  it('finds Windows paths', () => {
    const texts = findLinks('at C:\\Users\\a\\proj\\main.js:4, and .\\src\\x.ts').map((l) => l.text);
    expect(texts).toEqual(['C:\\Users\\a\\proj\\main.js:4', '.\\src\\x.ts']);
  });
  it('finds web addresses without https://', () => {
    const texts = findLinks('open claude.ai/settings/connectors, or github.com/login?a=1&b=2. See www.sitegoose.com!').map((l) => l.text);
    expect(texts).toEqual(['claude.ai/settings/connectors', 'github.com/login?a=1&b=2', 'www.sitegoose.com']);
    expect(texts.map(bareUrl)).toEqual(texts.map((t) => `https://${t}`));
  });
  it('does not take files for web addresses', () => {
    expect(['src/main.rs', '/etc/x.com/a', './a.b/c', '~/x.y/z', 'main.rs', 'node_modules/a.js'].map(bareUrl)).toEqual([null, null, null, null, null, null]);
    expect(findLinks('/Users/me/my.app/Contents/x and main.rs').map((l) => l.text)).toEqual(['/Users/me/my.app/Contents/x']);
  });
  it('does not take a path out of a link', () => {
    expect(findLinks('https://x.com/a/b').length).toBe(1);
  });
});

describe('spacedPaths', () => {
  const ways = (t) => spacedPaths(t).map((g) => g.map((w) => w.text));
  it('offers every end of a path with spaces, longest first', () => {
    expect(ways('/out/SiteGoose Terminal_0.1.1_x64-setup.exe')).toEqual([['/out/SiteGoose Terminal_0.1.1_x64-setup.exe']]);
    expect(ways('see C:\\Program Files\\Git now.')[0]).toEqual(['C:\\Program Files\\Git now', 'C:\\Program Files\\Git']);
    expect(ways('"/a/b c.txt" is it')[0]).toEqual(['/a/b c.txt']);
    expect(ways('/a/copy (1)')[0]).toEqual(['/a/copy (1)', '/a/copy (1']);
  });
  it('gives positions that match the text', () => {
    const t = 'see ~/My Files/x y.pdf, ok';
    for (const w of spacedPaths(t).flat()) expect(t.slice(w.start, w.end)).toBe(w.text);
  });
  it('leaves links and paths without spaces alone', () => {
    expect(ways('https://x.com/a b')).toEqual([]);
    expect(ways('/etc/hosts')).toEqual([]);
    expect(ways('/etc/hosts  two')).toEqual([]);
  });
  it('reads a path broken at its space', () => {
    const j = joinLines(['  /out/SiteGoose', '  Terminal_0.1.1.exe'], 1, ' ');
    const [w] = spacedPaths(j.text)[0];
    expect(w.text).toBe('/out/SiteGoose Terminal_0.1.1.exe');
    expect([j.from[w.start], j.from[w.end - 1]]).toEqual([{ line: 0, col: 2 }, { line: 1, col: 19 }]);
  });
});

describe('gluedPaths', () => {
  const lines = ['  Read /home/someone/Desktop/WEBDEVNEW/sitegoose-terminal-tauri/src-', '    tauri/src/main.rs', 'done'];
  it('glues a path Claude broke over two lines, from either half', () => {
    for (const here of [0, 1]) {
      const g = gluedPaths(lines, here);
      expect(g.length).toBe(1);
      expect(g[0].candidates[0]).toBe('/home/someone/Desktop/WEBDEVNEW/sitegoose-terminal-tauri/src-tauri/src/main.rs');
      expect(g[0].candidates).toContain('/home/someone/Desktop/WEBDEVNEW/sitegoose-terminal-tauri/src-');
      expect(g[0].ranges).toEqual([{ line: 0, start: 7, end: 68 }, { line: 1, start: 4, end: 21 }]);
    }
  });
  it('leaves lines alone that are not a broken path', () => {
    expect(gluedPaths(['hello.', 'world'], 0)).toEqual([]);
    expect(gluedPaths(['just one line /a/b'], 0)).toEqual([]);
  });
});

describe('folders', () => {
  it('reads OSC 7 and 9;9', () => {
    expect(osc7Path('file://box/home/a%20b', false)).toBe('/home/a b');
    expect(osc7Path('file:///c/Users/a', true)).toBe('C:\\Users\\a');
    expect(osc7Path('file:///c/Users/a', false)).toBe('/c/Users/a');
    expect(osc7Path('nope', false)).toBe(null);
    expect(osc99Path('9;C:\\Users\\a')).toBe('C:\\Users\\a');
    expect(osc99Path('4;1;50')).toBe(null);
  });
  it('shortens folders', () => {
    expect(shortFolder('/home/a/proj', '/home/a')).toBe('~/proj');
    expect(shortFolder('/home/ab', '/home/a')).toBe('/home/ab');
    expect(shortFolder('C:\\Users\\A\\proj', 'C:\\Users\\a')).toBe('~\\proj');
    expect(shortFolder('/home/a/very/long/folder/name/here/deep', '/home/a')).toBe('…/here/deep');
    expect(shortFolder('/home/a/very/long/folder/name/here/deep', '/home/a', true)).toBe('~/very/long/folder/name/here/deep');
  });
});

describe('small things', () => {
  it('times', () => {
    expect(timeAgo(1000, 1030)).toBe('just now');
    expect(timeAgo(1000, 1000 + 125)).toBe('2 min ago');
    expect(timeAgo(1000, 1000 + 7300)).toBe('2 h ago');
  });
  it('versions', () => {
    expect(versionNewer('v0.2.0', '0.1.9')).toBe(true);
    expect(versionNewer('0.1.0', '0.1.0')).toBe(false);
    expect(versionNewer('1.2', '1.10')).toBe(false);
  });
  it('notes', () => {
    expect(notesHtml('- **New** thing\n  more <b>')).toBe('<p>•&nbsp; <b>New</b> thing more &lt;b&gt;</p>');
  });
});

describe('readSession', () => {
  const shells = [{ id: 'pwsh' }, { id: 'cmd' }];
  it('survives junk', () => {
    for (const raw of ['', 'not json', '[]', 'null', '{"tabs": "x", "size": [1], "scale": "big"}']) {
      const s = readSession(raw, { shells });
      expect(s.tabs).toEqual([]);
      expect(s.scale).toBe(1);
      expect(s.shell).toBe('pwsh');
    }
  });
  it('keeps good values and drops bad ones', () => {
    const s = readSession(JSON.stringify({
      tabs: [
        { cwd: '/x', name: 'api', color: '#e5484d', shell: 'cmd', resume: { agent: 'claude', id: '0b7c6f2e-1234-4abc' }, grid: false },
        { color: 'red', resume: { agent: 'claude', id: 'x; rm -rf ~' }, shell: 'evil' },
      ],
      current: 1, scale: 9, favourites: ['/a', 3], favourite_colours: { '/a': '#12a594', '/b': '#12a594' },
      snippets: [{ title: 't', text: 'x' }, { title: 1 }], new_tab_agent: 'rm', connect: true,
    }), { shells, agents: [{ cmd: 'claude' }] });
    expect(s.tabs[0]).toMatchObject({ cwd: '/x', name: 'api', color: '#e5484d', shell: 'cmd', grid: false, resume: { agent: 'claude', id: '0b7c6f2e-1234-4abc' } });
    expect(s.tabs[1]).toMatchObject({ color: null, resume: null, shell: null, grid: true });
    expect(s.current).toBe(1);
    expect(s.scale).toBe(3);
    expect(s.favourites).toEqual(['/a']);
    expect(s.favColors).toEqual({ '/a': '#12a594' });
    expect(s.snippets).toEqual([{ title: 't', text: 'x' }]);
    expect(s.newTabAgent).toBe(null);
    expect(s.connect).toBe(true);
  });
  it('drops resumes when bringing sessions back is off', () => {
    const s = readSession(JSON.stringify({ resume_sessions: false, tabs: [{ resume: { agent: 'codex', id: '0b7c6f2e-1234-4abc' } }] }));
    expect(s.tabs[0].resume).toBe(null);
  });
});
