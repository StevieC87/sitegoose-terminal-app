// A tab that changes size while its shell is still starting (a new tab going into the grid): the
// program has to hear the size it really has, or it draws for the old width and the lines overlap.
import { expect, it, vi } from 'vitest';

const calls = [];
let spawned;
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {},
  invoke: (cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'tab_spawn' ? new Promise((r) => (spawned = () => r({ id: 'abc', shell: 'default' }))) : Promise.resolve(null);
  },
}));

it('tells the program its size when it changed during the start', async () => {
  window.matchMedia ??= () => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} });
  globalThis.ResizeObserver ??= class { observe() {} disconnect() {} };
  const { Tab } = await import('../src/tab.js');
  const app = new Proxy({ scale: 1, platform: 'macos', tabs: [], termSize: () => ({ cols: 132, rows: 40 }) }, { get: (o, k) => (k in o ? o[k] : () => undefined) });
  const tab = new Tab(app, { shell: 'default' });
  document.body.append(tab.body);
  const starting = tab.start({});
  tab.term.resize(64, 23); // no id yet, so nobody could be told
  spawned();
  await starting;
  const last = calls.filter(([c]) => c === 'tab_resize').at(-1);
  expect(last?.[1]).toEqual({ id: 'abc', cols: 64, rows: 23 });
});
