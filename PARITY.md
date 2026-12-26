# Parity with the Linux app (SiteGoose Terminal 1.5)

Every feature and key from the old README, where it lives now, and how it's checked.
**e2e** = `e2e/app.e2e.js` (drives the real window), **self** = `--self-test`, **unit** = `cargo test` / `npm test`, **hand** = the Windows checklist.

| Feature | Where | Checked by |
|---|---|---|
| Status dot / word on every tab (working, needs you, done, stopped, stuck?) | `src/tab.js` renderStatus, `src-tauri/src/status.rs` | e2e (working → done, needs you), unit (stuck, ping rules), self |
| Word when the tab is ≥300 px wide, dot when narrower | `tab.js` onBtnSize | hand |
| Recap line: folder, last request + time, context use, note | `tab.js` renderRecap, `status.rs` read_prompt / usage_from_log | unit (usage), hand |
| Tab tooltip, with the program's own title when you named the tab | `tab.js` renderRecap | hand |
| Pop-up + sound when a tab you're not looking at needs you / is done / stopped / stuck | `src/main.js` notify, `src/popup.js`, `src/sound.js` | e2e (needs you) |
| Approve button for a permission prompt | `popup.js`, `main.rs` tab_approve | e2e (shown), hand (approves) |
| Pop-up never takes focus | `main.rs` make_popup (focusable false) | e2e (Windows: main keeps focus), hand |
| Pings once until you've looked at the tab | `main.js` pinged | hand |
| Done pings only once no "Waiting for N background…" is on screen (1.2 s later) | `main.js` onUpdate | hand |
| Errors in words ("stopped: you hit a usage or rate limit") | `main.js` ERROR_WORDS, `hook.rs` | unit (hook writes .error) |
| Grid view, drag borders, drag a square to swap, Show in grid | `main.js` layout / splitter / paneDragStart / setInGrid | e2e (grid on/off), hand |
| Branch a Claude / Codex session; asks first while background work runs | `main.js` branch, `shells.rs` launch_words | unit (commands), hand |
| New tab with an AI tool; "+ opens" default | `main.js` newMenu / setDefaultAgent | hand |
| Favourite folders with tool buttons, colours, (missing) | `main.js` favMenu | hand |
| New tabs open in the current tab's folder and take its colour | `main.js` newTab, `procs.rs` cwd, OSC 7 / 9;9 | self (folder after cd), hand |
| Ctrl+click URLs, folders, files; paths split over two lines | `tab.js` linksAt / open, `text.js` findLinks / gluedPaths | unit, hand |
| Snippets: click, Ctrl+Shift+1…9, ▲ ▼, Sort A–Z, edit | `main.js` snipMenu / onKey | e2e (Ctrl+Shift+1), hand |
| Find (Enter / Shift+Enter / Esc) | `tab.js` openFind / find | e2e (open / close), hand |
| Asks before closing a tab or the window while something runs | `tab.js` requestClose, `main.js` confirmRunning / onCloseRequested | e2e (tab), self (what's running), hand (window) |
| Name and colour per tab; double-click to rename | `tab.js` rename, `main.js` tabMenu | e2e (rename) |
| Session restore: tabs, names, colours, folders, grid, zoom, size, Claude / Codex sessions | `main.js` restore / snapshot, `text.js` readSession | unit (readSession), hand |
| Update check once a day; Update button with what's new | `main.js` checkUpdate / showUpdate (signed updater) | hand (after the first release) |
| Feedback link | `main.js` feedback | hand |
| Connect / disconnect Claude Code and Codex, keeping settings with a backup | `connect.rs`, `main.js` firstRunConnect / runConnect | unit, self |
| Hooks ignore background wake-up prompts | `hook.rs` | unit |
| Secret Guard for Claude Code, Codex, Gemini CLI, opencode: files, env variables, output, messages, AI commits | `guard.rs`, `guard_cmd.rs`, `guard_files.rs`, `secrets.rs`, `host.rs`, `opencode-guard.js` | unit, self; same answers as the Python one on 558 events (26 Dec 2026) |
| PowerShell commands, and Windows and WSL paths (new here) | `guard_cmd.rs` check_powershell, `host.rs` | unit, self (Windows CI), hand |
| Paste question, Save in keyring | `main.js` checkPaste | e2e (Linux), hand |
| Covers over keys on screen | `tab.js` placeCovers, `secrets.js` | unit, e2e |
| Repo check in git hooks | `githooks.rs`, `secrets.rs` check_repo | unit, hand |
| `sitegoose-key` | `keys.rs`, `bin/sitegoose-key.rs` | unit, hand |
| A second window starts fresh; settings shared | `session.rs`, `main.js` syncSettings | unit, hand |
| Goose greeting in the first tab | `main.js` banner, `goose-art.js` | e2e |
| Compact tabs when narrow | `main.js` fitTabs, `styles.css` | hand |
| Copy / paste, right-click menu, smart Ctrl+C / Ctrl+V | `main.js` copy / paste / termMenu / onKey | hand |
| Paste copied files as paths; paste a screenshot to Claude / Codex | `clipboard.rs`, `main.js` paste | hand |

| Key | Where | Checked by |
|---|---|---|
| Ctrl+Shift+T, Ctrl+Tab, Alt+1…9 | `main.js` onKey | e2e |
| Ctrl+Shift+G | onKey | e2e |
| Ctrl+Shift+F | onKey | e2e |
| Ctrl+= / Ctrl+0 (and Ctrl+−) | onKey / zoom | e2e |
| Ctrl+Shift+W | onKey | e2e |
| Ctrl+Shift+1…9 | onKey (reads `e.code`, since Shift turns 1 into !) | e2e |
| F5, Ctrl+R etc. never reload the page | browserKey | e2e |
| Ctrl+Shift+A, Ctrl+W, Ctrl+Shift+Q, Ctrl+Shift+Tab, Ctrl+PgUp / PgDn, Ctrl+Shift+PgUp / PgDn, F11, Ctrl+Shift+C / V, Ctrl+C / V | onKey | hand |
| Double-click / middle-click / drag a tab; drag with one tab moves the window | `tab.js`, `main.js` tabPointerDown | e2e (double-click), hand |

## Not the same

- **Right-click + drag anywhere to move the window** is not there: the system only lets a window start a move from the left button. Drag the logo at the top left, the space beside the window buttons, or the tab when there's only one.
- **WSL tabs** show working / done from their output alone, and closing one doesn't say which program is still running (those programs aren't Windows processes). Claude Code inside WSL still reports exactly, through its hooks.
- **PowerShell commands** keep their env variables (hiding them there would skip your permission prompt); commands that print them are stopped, and their values are taken out of output.
- **WSL tabs** have no repo check or `sitegoose-key` yet.
- **Mac:** pasting copied files from Finder isn't there yet (text and screenshots paste as usual).
- **A crash takes all tabs**, where each tab in the GTK app was its own process. The tabs live in the app's core, not its window, so a page reload keeps them.
