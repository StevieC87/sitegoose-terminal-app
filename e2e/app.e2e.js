// The real window: tabs, keys, grid, find, status, the pop-up, closing and snippets.
import { browser, $, $$, expect } from '@wdio/globals';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const win = process.platform === 'win32';
const shot = (name) => browser.saveScreenshot(join(process.env.SGT_SHOTS, `${name}.png`));
const app = (fn, ...args) => browser.execute(fn, ...args);
const screen = () => app(() => window.__sgt.cur.screenText());
// typed into the terminal's own input, as a person would (clicking it focuses it). One key per
// call: in one keys([...]) call WebdriverIO reads a repeated key as letting go of it ("ll" → "l").
const typeLine = async (text) => {
  await $('.pane.active .xterm-screen').click();
  for (const c of text) await browser.keys(c);
  await browser.keys('Enter');
};
const chord = (...keys) => browser.keys(keys);
const tabCount = async () => (await $$('[data-testid="tab"]')).length;
// a program that prints for ~6 s, in this system's shell
const busy = win ? 'ping -n 8 127.0.0.1' : "sh -c 'for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo tick $i; sleep 0.5; done'";
const longRun = win ? 'ping -n 60 127.0.0.1' : 'sleep 60';
const marker = win ? "echo ('hello_' + 42)" : 'echo hello_$((6*7))';

describe('SiteGoose Terminal', () => {
  before(async () => {
    await browser.waitUntil(() => app(() => Boolean(window.__sgt?.cur?.id)), { timeout: 30000, timeoutMsg: 'app never started a tab' });
    await app(() => (window.__marker = 'still here'));
  });

  it('opens one tab with the goose and a shell', async () => {
    expect(await tabCount()).toBe(1);
    await browser.waitUntil(async () => (await screen()).includes('S I T E G O O S E'), { timeout: 10000 });
    await shot('01-start');
  });

  it('runs a command and shows its output', async () => {
    await typeLine(marker);
    await browser.waitUntil(async () => (await screen()).includes('hello_42'), { timeout: 15000, timeoutMsg: 'no output' });
  });

  it('finds a path with spaces, from any word in it', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'sgt-'));
    const file = join(dir, 'My File (1) x.txt');
    writeFileSync(file, '');
    await typeLine(`echo "see ${file} now"`);
    const found = () => app(async () => {
      const t = window.__sgt.cur;
      const b = t.term.buffer.active;
      const out = [];
      for (let y = 1; y <= b.length; y++) out.push(...(await new Promise((cb) => t.provideLinks(y, cb))).map((l) => l.text));
      return out;
    });
    await browser.waitUntil(async () => (await found()).includes(file), { timeout: 15000, timeoutMsg: 'path with spaces not found' });
    rmSync(dir, { recursive: true });
  });

  it('Ctrl+click opens a path split over two lines, from either line, and one with spaces', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'sgt-'));
    const split = join(dir, 'split-name.txt');
    const spaced = join(dir, 'My File.txt');
    for (const f of [split, spaced]) writeFileSync(f, '');
    // what a click would open, without starting a file manager
    await app(() => {
      const t = window.__sgt.cur;
      window.__clicks = [];
      t.open = async (candidates) => window.__clicks.push(candidates);
    });
    await app((text) => window.__sgt.cur.term.write(text), `\r\n\r\n  ${split.slice(0, -8)}\r\n  ${split.slice(-8)}\r\n\r\n  ${spaced} ok\r\n`);
    const click = async (find, into) => {
      const at = await app((find, into) => {
        const { term } = window.__sgt.cur;
        const b = term.buffer.active;
        const r = document.querySelector('.pane.active .xterm-screen').getBoundingClientRect();
        for (let y = term.rows - 1; y >= 0; y--) {
          const x = (b.getLine(b.viewportY + y)?.translateToString(true) ?? '').indexOf(find);
          if (x >= 0) return { x: Math.round(r.x + ((x + into + 0.5) * r.width) / term.cols), y: Math.round(r.y + ((y + 0.5) * r.height) / term.rows) };
        }
        return null;
      }, find, into);
      await app(() => (window.__clicks.length = 0));
      await browser.action('pointer').move({ x: at.x - 9, y: at.y }).move(at).pause(400).perform(true);
      await browser.actions([browser.action('key').down('\uE009').pause(100).pause(100).pause(100).up('\uE009'),
        browser.action('pointer').move(at).down().up().pause(100)]);
      await browser.pause(300);
      return app(() => window.__clicks[0]?.[0] ?? null);
    };
    const got = [await click(split.slice(0, -8), 4), await click('name.txt', 2), await click(spaced, 4), await click('File.txt ok', 2)];
    await app(() => delete window.__sgt.cur.open);
    rmSync(dir, { recursive: true });
    expect(got).toEqual([split, split, spaced, spaced]);
  });

  it('Ctrl+Shift+T opens a tab, Ctrl+Tab and Alt+1 switch', async () => {
    await chord('Control', 'Shift', 't');
    await browser.waitUntil(async () => (await tabCount()) === 2, { timeout: 10000 });
    await browser.waitUntil(() => app(() => Boolean(window.__sgt.cur.id)));
    expect(await app(() => window.__sgt.tabs.indexOf(window.__sgt.cur))).toBe(1);
    await chord('Alt', '1');
    expect(await app(() => window.__sgt.tabs.indexOf(window.__sgt.cur))).toBe(0);
    await chord('Control', 'Tab');
    expect(await app(() => window.__sgt.tabs.indexOf(window.__sgt.cur))).toBe(1);
  });

  it('Ctrl+Shift+G shows the grid and back', async () => {
    await chord('Control', 'Shift', 'g');
    await expect($('[data-testid="view"].grid')).toBeExisting();
    await shot('02-grid');
    await chord('Control', 'Shift', 'g');
    await expect($('[data-testid="view"].grid')).not.toBeExisting();
  });

  it('Ctrl+Shift+F opens find, Esc closes it', async () => {
    await chord('Control', 'Shift', 'f');
    await expect($('.pane.active .findbar')).toBeDisplayed();
    await browser.keys(['Escape']);
    await expect($('.pane.active .findbar')).not.toBeDisplayed();
  });

  it('F5 and Ctrl+R do not reload the page', async () => {
    await chord('F5');
    await chord('Control', 'r'); // in the terminal it's the shell's history search…
    await browser.pause(800);
    await chord('Control', 'c'); // …so leave that again
    expect(await app(() => window.__marker)).toBe('still here');
  });

  it('Ctrl+= and Ctrl+0 zoom', async () => {
    await chord('Control', '=');
    expect(await app(() => window.__sgt.scale)).toBeGreaterThan(1);
    await chord('Control', '0');
    expect(await app(() => window.__sgt.scale)).toBe(1);
  });

  it('a program printing for a while goes working, then done, on a tab you are not looking at', async () => {
    await typeLine(busy);
    const id = await app(() => window.__sgt.cur.id);
    await chord('Alt', '1');
    await browser.waitUntil(() => app((i) => window.__sgt.tabs.find((t) => t.id === i).status, id).then((s) => s === 'working'), { timeout: 8000, timeoutMsg: 'never working' });
    await shot('03-working');
    await browser.waitUntil(() => app((i) => window.__sgt.tabs.find((t) => t.id === i).status, id).then((s) => s === 'done'), { timeout: 15000, timeoutMsg: 'never done' });
    await expect($$('[data-testid="tab"]')[1]).toHaveElementClass('ct-done');
    await shot('04-done');
  });

  it('a hook saying "needs you" shows the pop-up with Approve', async () => {
    // what Claude Code's hook does, run by hand in tab 2
    const exe = process.env.SGT_APP;
    await chord('Alt', '2');
    // 2 s later, so you've moved to tab 1 by then: a tab you're looking at doesn't pop up
    const hook = win
      ? `Start-Sleep 2; '{"notification_type":"permission_prompt"}' | & '${exe}' --hook waiting`
      : `sleep 2; echo '{"notification_type":"permission_prompt"}' | '${exe}' --hook waiting`;
    await typeLine(hook);
    await chord('Alt', '1');
    const id = await app(() => window.__sgt.tabs[1].id);
    await browser.waitUntil(() => app((i) => window.__sgt.tabs.find((t) => t.id === i).status, id).then((s) => s === 'waiting'), { timeout: 8000, timeoutMsg: 'never waiting' });
    let sent = null;
    for (let i = 0; i < 20 && sent?.status !== 'waiting'; i++) {
      sent = await app(() => window.__sgt.lastPopup);
      if (sent?.status !== 'waiting') await browser.pause(250);
    }
    expect(sent?.status).toBe('waiting');
    // the pop-up is its own window; the main window keeps the focus
    const main = await browser.getWindowHandle();
    const handles = await browser.getWindowHandles();
    const popup = handles.find((h) => h !== main);
    expect(popup).toBeTruthy();
    try {
      await browser.switchToWindow(popup);
      // read from the page: WebDriver's getText can't see into a window that never takes focus
      // (tab 2's "is done" from the test before may still be showing: wait for this one)
      const read = () => browser.execute(() => document.querySelector('.ptitle').textContent + ' · ' + document.querySelector('.pbody').textContent);
      let text = '';
      for (let i = 0; i < 20 && !text.includes('needs your input'); i++) {
        text = await read();
        if (!text.includes('needs your input')) await browser.pause(250);
      }
      expect(text).toContain('Tab 2');
      expect(text).toContain('needs your input');
      expect(await browser.execute(() => document.querySelector('.papprove').hidden)).toBe(false);
      await shot('05-popup');
    } finally {
      await browser.switchToWindow(main);
    }
    if (win) expect(await app(() => document.hasFocus())).toBe(true);
    await shot('06-waiting');
  });

  it('closing a tab with a program running asks first', async () => {
    await chord('Alt', '2');
    await typeLine(longRun);
    await browser.pause(1500);
    await chord('Control', 'Shift', 'w');
    await expect($('.backdrop')).toBeDisplayed();
    await shot('07-close-ask');
    await browser.keys(['Escape']);
    await expect($('.backdrop')).not.toBeExisting();
    expect(await tabCount()).toBe(2);
    await chord('Control', 'c');
  });

  it('a snippet pastes with Ctrl+Shift+1', async () => {
    await app(() => window.__sgt.snippets.push({ title: 'greet', text: 'echo snippet_ok' }));
    await app(() => window.__sgt.cur.focus());
    await browser.keys(['Control', 'Shift', '1']);
    await browser.keys(['Enter']);
    await browser.waitUntil(async () => (await screen()).includes('snippet_ok'), { timeout: 8000 });
  });

  // made up, and in pieces so no scanner takes it for a real one
  const key = ['sk_', 'live_', '4fKq82LmZx91TvBnQw73Rs'].join('');

  it('covers a key on screen, and uncovers it when turned off', async () => {
    await chord('Alt', '1');
    await typeLine(`echo ${key}`);
    const covers = () => app(() => [...document.querySelectorAll('.pane.active .cover')].map((c) => c.getBoundingClientRect().width));
    await browser.waitUntil(async () => (await covers()).length >= 2, { timeout: 8000, timeoutMsg: 'no covers' });
    const cell = await app(() => document.querySelector('.pane.active .xterm-screen').getBoundingClientRect().width / window.__sgt.cur.term.cols);
    expect(Math.round((await covers())[0] / cell)).toBe(key.length);
    await shot('09-covers');
    await app(() => window.__sgt.setCover(false));
    expect(await covers()).toEqual([]);
    await app(() => window.__sgt.setCover(true));
    await typeLine(win ? 'cls' : 'clear');
    await browser.waitUntil(async () => (await covers()).length === 0, { timeout: 8000, timeoutMsg: 'covers left behind' });
  });

  it('asks before pasting a key into an AI tool, not into a shell', async () => {
    if (win) return; // needs a stand-in for claude
    await app((k) => void window.__sgt.cur.paste(`echo ${k}`), key);
    await browser.waitUntil(async () => (await screen()).includes(key), { timeout: 5000 });
    await expect($('.backdrop')).not.toBeExisting();
    await chord('Control', 'c');
    await typeLine("bash -c 'exec -a claude cat'");
    await browser.waitUntil(() => app(() => window.__sgt.cur.running()).then((r) => r === 'Claude Code'), { timeout: 8000, timeoutMsg: 'stand-in never ran' });
    await app((k) => void window.__sgt.cur.paste(`use ${k} now`), key);
    await expect($('.backdrop')).toBeDisplayed();
    await shot('10-paste-key');
    await browser.keys('Enter');
    await browser.waitUntil(async () => (await screen()).includes('use [Stripe key left out] now'), { timeout: 5000 });
    // "Paste anyway" is remembered for this tab
    await app((k) => void window.__sgt.cur.paste(`A ${k}`), key);
    await $('.dbuttons').$('button=Paste anyway').click();
    await browser.waitUntil(async () => (await screen()).includes(`A ${key}`), { timeout: 5000 });
    await app((k) => void window.__sgt.cur.paste(`B ${k}`), key);
    await browser.waitUntil(async () => (await screen()).includes(`B ${key}`), { timeout: 5000 });
    await chord('Control', 'c');
  });

  it('the tab menu has Secret Guard, and it switches off and on', async () => {
    const guard = () => app(() => window.__TAURI_INTERNALS__.invoke('guard_get', { id: null }).then((g) => g.on));
    const toggle = async () => {
      await $$('[data-testid="tab"]')[0].click({ button: 'right' });
      await $('.menu').$('span*=Secret Guard: hide').click();
    };
    expect(await guard()).toBe(true);
    await toggle();
    await browser.waitUntil(async () => !(await guard()), { timeout: 5000 });
    await toggle();
    await browser.waitUntil(guard, { timeout: 5000 });
  });

  it('keeps the zoom when the page reloads', async () => {
    await chord('Control', '=');
    const zoom = await app(() => window.__sgt.scale);
    expect(zoom).toBeGreaterThan(1);
    await app(() => window.__sgt.save());
    await app(() => void (window.__old = true));
    await app(() => void setTimeout(() => location.reload(), 50));
    await browser.waitUntil(() => app(() => !window.__old && Boolean(window.__sgt?.cur)), { timeout: 10000, timeoutMsg: 'page never came back' });
    expect(await app(() => window.__sgt.scale)).toBe(zoom);
    await chord('Control', '0');
  });

  it('the tab menu opens and renames', async () => {
    await $$('[data-testid="tab"]')[0].click({ button: 'right' });
    await expect($('.menu')).toBeDisplayed();
    await shot('08-menu');
    await browser.keys(['Escape']);
    await $$('[data-testid="tab"]')[0].$('.ttitle').doubleClick();
    for (const c of 'api') await browser.keys(c);
    await browser.keys('Enter');
    expect(await app(() => window.__sgt.tabs[0].name)).toBe('api');
  });
});
