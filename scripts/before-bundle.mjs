// A universal Mac build: Tauri joins the Intel and Apple halves of the app itself, but not of
// sitegoose-key, and then can't find it to bundle. Join that one here. Does nothing otherwise.
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

if (process.env.TAURI_ENV_TARGET_TRIPLE === 'universal-apple-darwin') {
  const bin = (target) => fileURLToPath(new URL(`../src-tauri/target/${target}/release/sitegoose-key`, import.meta.url))
  execFileSync('lipo', ['-create', '-output', bin('universal-apple-darwin'),
    bin('aarch64-apple-darwin'), bin('x86_64-apple-darwin')], { stdio: 'inherit' })
}
