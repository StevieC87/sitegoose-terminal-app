// Typing through the real xterm, for the keys macOS handles itself (keyCode 229): text already
// sent must never be sent again. xterm compares its hidden text box before and after such a key,
// and sent everything typed since Enter when the system had changed an earlier word.
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { Terminal } from '@xterm/xterm';
import { freshTextBox, optionSymbol } from '../src/typing.js';

const tick = () => new Promise((r) => setTimeout(r, 5));

describe('typing', () => {
  let term, box, sent;
  beforeEach(() => {
    window.matchMedia ??= () => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} });
    const parent = document.body.appendChild(document.createElement('div'));
    term = new Terminal();
    term.open(parent);
    freshTextBox(term);
    box = term.textarea;
    sent = '';
    term.onData((d) => (sent += d));
  });
  afterEach(() => { term.dispose(); document.body.innerHTML = ''; });

  const down = (key, keyCode) => box.dispatchEvent(new KeyboardEvent('keydown', { key, keyCode, bubbles: true, cancelable: true }));
  const up = (key, keyCode) => box.dispatchEvent(new KeyboardEvent('keyup', { key, keyCode, bubbles: true }));
  const insert = (data, inputType = 'insertText') => {
    if (inputType === 'insertText') box.value += data;
    box.dispatchEvent(new InputEvent('input', { data, inputType, bubbles: true, composed: true }));
  };
  // a normal key: a small letter is sent from keydown, a capital from keypress and stays in the box
  const type = (text) => {
    for (const c of text) {
      const code = c.toUpperCase().charCodeAt(0);
      if (down(c, code)) {
        const go = box.dispatchEvent(new KeyboardEvent('keypress', { key: c, charCode: c.charCodeAt(0), keyCode: c.charCodeAt(0), bubbles: true, cancelable: true }));
        if (go) insert(c);
      }
      up(c, code);
    }
  };
  // a key the system handles, after any change it made to earlier text
  const system = (key, before) => {
    down(key, 229);
    if (before) {
      box.value = before(box.value);
      insert(null, 'insertReplacementText');
    }
    insert(key);
    up(key, 229);
  };

  it('sends normal keys once', async () => {
    type('do u h DO U H');
    await tick();
    expect(sent).toBe('do u h DO U H');
  });

  it('does not repeat the line when the system changes an earlier word', async () => {
    for (const c of 'I SOMETIMSE TYPE') {
      system(c);
      await tick();
    }
    system(' ', (v) => v.replace('SOMETIMSE', 'SOMETIMES'));
    await tick();
    expect(sent).toBe('I SOMETIMSE TYPE ');
  });

  it('sends each letter once when system keys come faster than they are read', async () => {
    for (const c of 'abcdef') system(c);
    await tick();
    expect(sent).toBe('abcdef');
  });

  it('mixes normal and system keys, and deletes', async () => {
    type('AB');
    system('C');
    down('Backspace', 229);
    up('Backspace', 229);
    type('d');
    await tick();
    expect(sent).toBe('ABC\x7fd');
  });

  it('sends what comes with no key, such as the emoji picker, once', async () => {
    system('a');
    insert('🙂');
    await tick();
    expect(sent).toBe('a🙂');
  });

  it('types the symbols Option has on a Mac, and leaves other Option keys as shortcuts', () => {
    const e = (key, more) => ({ key, altKey: true, ...more });
    expect(['{', '[', '|', '\\', '@', '~'].map((k) => optionSymbol(e(k)))).toEqual(['{', '[', '|', '\\', '@', '~']);
    expect(['b', '5', '∫', 'Dead', 'Enter', 'ArrowLeft'].map((k) => optionSymbol(e(k)))).toEqual([null, null, null, null, null, null]);
    expect(optionSymbol(e('@', { ctrlKey: true }))).toBe(null);
    expect(optionSymbol({ key: '@', altKey: false })).toBe(null);
  });

  it('keeps composed letters (é, Chinese, Japanese) and what follows them', async () => {
    type('caf');
    await tick();
    box.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    down('´', 229);
    box.value += '´';
    box.dispatchEvent(new CompositionEvent('compositionupdate', { data: '´', bubbles: true }));
    await tick();
    down('e', 229);
    box.value = box.value.slice(0, -1) + 'é';
    box.dispatchEvent(new CompositionEvent('compositionend', { data: 'é', bubbles: true }));
    await tick();
    type('s');
    await tick();
    expect(sent).toBe('cafés');
  });
});
