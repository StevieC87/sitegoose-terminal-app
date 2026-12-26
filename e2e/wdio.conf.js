// End-to-end: drives the real app window through tauri-driver (WebKitWebDriver on Linux, Edge's
// driver on Windows). Everything runs in temporary folders: SGT_HOME, SGT_CONFIG_DIR and
// SGT_STATUS_DIR keep the app away from your real settings. `SGT_APP` points at the built app.
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const base = mkdtempSync(join(tmpdir(), 'sgt-e2e-'));
for (const d of ['home', 'config', 'status', 'shots']) mkdirSync(join(base, d));
process.env.SGT_E2E = '1';
process.env.SGT_HOME = join(base, 'home');
process.env.SGT_CONFIG_DIR = join(base, 'config');
process.env.SGT_STATUS_DIR = join(base, 'status');
process.env.SGT_SHOTS = process.env.SGT_SHOTS || join(base, 'shots');
let driver;

export const config = {
  runner: 'local',
  specs: [process.env.SGT_SPEC || './app.e2e.js'],
  maxInstances: 1,
  hostname: '127.0.0.1',
  port: 4444,
  capabilities: [{ maxInstances: 1, 'tauri:options': { application: process.env.SGT_APP } }],
  logLevel: 'warn',
  framework: 'mocha',
  reporters: ['spec'],
  mochaOpts: { ui: 'bdd', timeout: 120000 },
  beforeSession: () => {
    driver = spawn(process.env.TAURI_DRIVER || 'tauri-driver', [], { stdio: [null, process.stdout, process.stderr] });
    return new Promise((r) => setTimeout(r, 1500));
  },
  afterSession: () => driver?.kill(),
};
