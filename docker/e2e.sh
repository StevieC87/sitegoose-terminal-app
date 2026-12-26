#!/bin/sh
# Build the page and the app, then run the end-to-end tests on a virtual screen, all in the build
# box. The app embeds the page when it's compiled, so both are built every time.
# Screenshots land in out/shots/. Usage: docker/e2e.sh
set -e
cd "$(dirname "$0")/.."
npx vite build >/dev/null
exec docker/run.sh sh -c 'cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml 2>&1 | grep -E "^(error|warning)" -A8; export SGT_APP=/target/release/sitegoose-terminal SGT_SHOTS=/src/out/shots; mkdir -p /src/out/shots; xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- npx wdio run e2e/wdio.conf.js 2>&1'
