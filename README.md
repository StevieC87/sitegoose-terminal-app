# SiteGoose Terminal

**See at a glance which AI coding session needs you.** A light terminal for Windows, Linux and Mac whose tabs show whether your agent is *working*, *needs you* or is *done*. Free, from [SiteGoose](https://sitegoose.com).

Running several Claude Code, Codex, Gemini or opencode sessions means clicking through windows to find the one that finished or is stuck waiting for a "yes". This terminal shows it on the tab.

## What it does

- **Status on every tab:** a small dot (or the word, when the tab is wide): orange **working…** · blue **needs you** · green **done** · red **stopped** when an API error ended Claude's turn · red **stuck?** when Claude is meant to be working but nothing has changed on screen for 5 minutes
- **Recap line:** above each terminal, the folder, your last request to Claude and when you sent it, how full the session's context is (e.g. *110k context*, or *45% context* for Codex), plus a note you can type. Hover a tab to see it too
- **A pop-up and a sound** when a tab you're not looking at needs you, finishes, stops or looks stuck. When Claude asks permission, the pop-up has an **Approve** button, so you can say yes without leaving what you're doing. The pop-up never takes the keyboard from what you're typing in. Each tab pings once until you've looked at it
- **Grid view** (Ctrl+Shift+G): all sessions at once; drag the borders to resize, drag a square by its top line onto another to swap them, untick ▾ → *Show in grid* to keep a tab out of it
- **Branch a Claude Code or Codex session:** ▾ → *Branch … session* opens a new tab with a copy of the conversation. If Claude still has background agents or shells running, it asks first, since a branch may start that work again
- **Start a tab with your AI already running:** the ▾ next to + opens a new tab with Claude Code, Codex, Gemini… (whichever you have installed), and you can make + do that by default
- **Pick the shell** on Windows: PowerShell 7, Windows PowerShell, Command Prompt, Git Bash or any WSL distro, per tab or as the default
- **Favourite folders:** open a new tab straight in a project, with a shell or with Claude / Codex / Gemini already running. New tabs also open in the folder of the tab you're in
- **Clickable links and paths:** Ctrl+click a URL to open it, a folder to open it, or a file to see it selected in its folder, even when the path is split over two lines
- **Paste and drop files:** copy files in Explorer (or your file manager) and paste, or drop them on a tab: their paths are typed in, quoted for the shell. Paste a screenshot and Claude Code or Codex picks it up
- **Snippets:** saved text you paste often; click one or press Ctrl+Shift+1…9, reorder with ▲ ▼
- **Find** (Ctrl+Shift+F) in a tab's text
- **Asks before closing** a tab or the window while a program is still running in it
- **Your own name and colour per tab** (double-click to rename, ▾ for the menu)
- **Picks up where you left off:** tabs, names, colours, folders, grid and zoom come back on restart, and so do the Claude Code and Codex conversations that were running in them
- **Secret Guard:** keeps your keys and `.env` files out of what AI tools read (see below)
- **Light:** about 3 MB to download, uses the web engine already in your system (WebView2 on Windows), no accounts, no telemetry

## Works with

| Tool | Working | Needs you | Done | Recap | Branch | Back after restart |
|---|---|---|---|---|---|---|
| Claude Code (hooks) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Codex CLI (notify) | ✓ | | ✓ | ✓ | ✓ | ✓ |
| Anything else: Gemini CLI, opencode, Aider, long builds… | ✓ | | ✓ | | | |

"Anything else" works by watching the tab: a program running with its output moving means working, output stopping means done. Only Claude Code reports a permission prompt, so only it can show **needs you**.

## Install

**Windows:** download `SiteGoose Terminal_<version>_x64-setup.exe` from the [latest release](https://github.com/StevieC87/sitegoose-terminal-app/releases/latest) and run it. It installs for your user only (no admin). Windows may show "Windows protected your PC" because the installer isn't code-signed yet: click **More info → Run anyway**.

**Linux:** the `.AppImage` (make it executable and run it) or the `.deb` from the same page. Needs WebKitGTK 4.1, which Ubuntu 22.04+, Debian 12+ and Fedora 39+ have.

**Mac:** the `.dmg`. It isn't notarised yet: right-click the app → **Open** the first time.

On first start the app offers to **connect Claude Code, Codex and Gemini CLI**. That adds its hooks to `~/.claude/settings.json`, `~/.codex/hooks.json` and `~/.gemini/settings.json`, and a `notify` line to `~/.codex/config.toml`, keeping your other settings and backing them up first (`*.bak-sitegoose-app`). The hooks do nothing outside SiteGoose Terminal. On Windows it also connects the ones inside each WSL distro. Restart running AI sessions afterwards. Disconnect any time from a tab's ▾ menu; uninstalling disconnects too.

If you already use the Linux-only SiteGoose Terminal (the GTK one), both can be installed at once: each has its own hooks, settings and status folder.

## Secret Guard

AI tools read files and command output freely, and whatever they read is sent to the AI provider. In SiteGoose Terminal tabs, Secret Guard keeps the usual secrets out of their view. It's on by default:

- **Env variables** that look secret (`*_KEY`, `*_TOKEN`, `*_SECRET`, `*_PASSWORD`, `DATABASE_URL`…) are hidden from the commands the AI runs. The tool itself and your own shell keep them. Need the AI to use one? Tick it in the tab ▾ menu → *Variables AI tools may see*, then start a new session.
- **Secret files** can't be read: `.env` files, private keys, `~/.ssh`, `~/.aws` and other login files. The AI gets the variable names in a `.env`, never the values. `.env.example` files stay readable.
- **Keys in output** are replaced by a tag before the AI sees what a command printed or a file holds.
- **Pasting a key** into an AI session asks first: leave the key out, save it in your keyring, or paste it anyway. A message with a key in it is stopped too; send it again to send it anyway.
- **Commits and pushes** the AI makes are checked for keys. For your own, tick ▾ → *Check this repo's commits and pushes for keys* (once per repo; it adds a line to its git hooks).
- **On screen**, keys are covered by a grey bar, for screenshots and screen sharing. Copying still gives the real text.
- **Keys in your keyring** (Windows Credential Manager, the Mac Keychain, or the Linux keyring, which needs `libsecret-tools`): save one with ▾ → *Keys in your keyring…* or `sitegoose-key add STRIPE_KEY`. Then you or the AI can run `sitegoose-key run STRIPE_KEY -- your-command` in any tab: the command gets the key, the AI doesn't see it.

**Codex skips new hooks until you trust them:** after connecting, start `codex`, type `/hooks` and trust the Secret Guard ones.

**opencode** downloads a package the first time it loads any plugin, which can be slow. So it's off there until you pick ▾ → *Add Secret Guard to opencode…*. Aider has no hooks to do this with; the paste question and the covers work with it.

**PowerShell:** env variables can't be taken away from the PowerShell commands an AI runs without also skipping your permission prompt. There, commands that would print them are stopped instead, and their values are taken out of any output.

**WSL:** the repo check in the ▾ menu and `sitegoose-key` aren't there for WSL tabs yet.

It stops accidental leaks; it is not a sandbox. It knows the common kinds of key, not every kind, and a script the AI runs can still read your `.env` and send it somewhere. Turn it off in any tab's ▾ menu.

## Updates

Once a day the app asks GitHub for the latest release. That one request is all it sends. When a newer version is out, an **Update** button appears in the title bar: it shows what's new, downloads the signed update, and restarts with your tabs and Claude / Codex sessions brought back. Turn the check off in any tab's ▾ menu → *Check for updates*.

## Keys

| Keys | Action |
|---|---|
| Ctrl+Shift+T | New tab (in the current folder; opens your AI tool if you set + to) |
| Ctrl+Shift+A | New tab with your AI tool running |
| Ctrl+W or Ctrl+Shift+W | Close tab (asks first if something is running) |
| Ctrl+Shift+Q | Close the window |
| Ctrl+Shift+G | Grid view on/off |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+PgUp / PgDn, Alt+1…9 | Switch tabs |
| Ctrl+Shift+PgUp / PgDn | Move the tab left / right |
| Ctrl+Shift+F | Find in the tab (Enter / Shift+Enter: next / previous, Esc: close) |
| F11 | Full screen |
| Ctrl+Shift+C / V, or right-click | Copy / paste |
| Ctrl+C / Ctrl+V | Copy when text is selected (otherwise Ctrl+C stops the program) / paste |
| Ctrl+Shift+1…9 | Paste snippet 1…9 |
| Ctrl + / − / 0 | Zoom in / out / reset |
| Ctrl+click a link / path | Open link in browser · open folder · show file in its folder |
| Double-click tab | Rename |
| Middle-click tab | Close |
| Drag the logo or any button at the top right | Move the window |
| Drag tab | Reorder (with one tab: move the window) |
| Drag a grid square by its top line | Swap it with another square |

On a Mac, Cmd works wherever Ctrl is listed. Click links with Cmd, and close a tab with Cmd+W: Ctrl+W deletes a word there, as in other Mac terminals. Cmd+Q closes the window, and asks first if something is running.

## How it works

Each tab sets `SITEGOOSE_TAB_ID` and `SITEGOOSE_TAB_DIR`. Claude Code's hooks and Codex's `notify` run the app itself with `--hook <status>`, which writes the status to a small file in that folder (`%LOCALAPPDATA%\sitegoose-terminal-app\status` on Windows, `$XDG_RUNTIME_DIR/sitegoose-terminal-app` on Linux); the app checks those files a few times a second. Any tool can report status the same way:

```sh
printf working > "$SITEGOOSE_TAB_DIR/$SITEGOOSE_TAB_ID"   # or waiting / done
```

Secret Guard's hooks run `sitegoose-key --guard <tool>`, a small console program installed beside the app.

The tabs belong to the app's core (Rust), not the window, so they keep running and timing while the window is minimised, and the page can reload without losing them.

## Checking it on your machine

`sitegoose-terminal --self-test` runs every shell it finds and checks each one starts, runs a command, reports its folder, shows what's running and goes working → done; then the hooks, Secret Guard, connecting and disconnecting (in a temporary folder, never your real settings), and that 8 idle tabs use under 3% of one core. On Windows, run it piped so you see the output:

```powershell
& "$env:LOCALAPPDATA\SiteGoose Terminal\sitegoose-terminal.exe" --self-test | Out-Host
```

## Building

Needs Node 22 and Rust (see `src-tauri/Cargo.toml`). `npm ci`, then `npm run tauri dev` to run it, `npm run tauri build` for an installer.

On Linux, `docker/` has a build box with everything, including the Windows cross-build:

| Command | Does |
|---|---|
| `docker build -t sgt-build docker` | Make the build box (once) |
| `docker/run.sh cargo test --manifest-path src-tauri/Cargo.toml` | Unit tests of the core |
| `npm test` | Unit tests of the page |
| `docker/e2e.sh` | Build the app and drive its real window (screenshots in `out/shots/`) |
| `docker/run.sh npx tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis --no-sign` | The Windows installer |

CI (`.github/workflows/ci.yml`) runs the unit tests and the self-test on Windows, Linux and Mac, and the end-to-end tests on Windows and Linux, on every push.

## Releasing a new version

1. Raise `version` in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (0.1.0 → 0.1.1).
2. Add its section at the top of `CHANGELOG.md` (`## 0.1.1`), in plain words: it becomes the release notes the Update dialog shows.
3. Commit, push, then tag: `git tag v0.1.1 && git push origin v0.1.1`.
4. The Release workflow builds and signs everything into a **draft** release. Look it over, then **Publish**. Every copy with update checks on shows the Update button within a day.

The workflow needs the repository secret `TAURI_SIGNING_PRIVATE_KEY` (the contents of the update signing key). Lose that key and existing copies can't take updates any more, so keep a backup.

## License

MIT. SiteGoose name and logo © SiteGoose.
