# Changelog

## 0.1.2

For Mac (Intel and Apple chips): download the `.dmg` below, open it and drag the app into Applications. Windows is still being tested. On Linux, use the [Linux SiteGoose Terminal](https://github.com/StevieC87/sitegoose-terminal).

**First time you install it:** the Mac blocks it because Apple hasn't approved it yet. Close the warning, go to System Settings → Privacy & Security and click **Open Anyway**.

- Ctrl+click opens files and folders with spaces in their name, and a path split over two lines from either line

## 0.1.1

The first public version, for Mac (Intel and Apple chips). Windows is still being tested.

**First time you open it:** the Mac blocks it because Apple hasn't approved it yet. Close the warning, go to System Settings → Privacy & Security and click **Open Anyway**. You only do this once.

- Fixed: text you had already typed could come out again while typing, mostly on a Mac
- Fixed: a new or restored tab could draw for the wrong width, with lines wrapped over each other, mostly in the grid
- Drag the window by the logo or any button at the top right, not only by the empty space
- Web addresses without https:// (claude.ai/settings, www.example.com) open too
- Mac: Option types { [ | \ @ on keyboards that have them there; Ctrl+W deletes a word instead of closing the tab; Cmd+Q asks before closing running programs

## 0.1.0

The first version for Windows, Linux and Mac, rebuilt from the Linux-only SiteGoose Terminal 1.3.

- Everything the Linux app does, up to its version 1.5: status on every tab, the recap line, pop-ups with Approve, sounds, grid view, branching, favourite folders, snippets, find, clickable paths, names and colours, and tabs plus Claude / Codex sessions coming back after a restart
- **Secret Guard** keeps your keys out of what Claude Code, Codex, Gemini CLI and opencode read: `.env` files and private keys can't be opened, secret env variables are hidden, keys in a command's output become a tag, and commits and pushes with a key in them are stopped
- Pasting a key into an AI session asks first, and keys on screen are covered for screenshots and screen sharing
- `sitegoose-key` lets commands use keys from Windows Credential Manager, the Mac Keychain or your Linux keyring without showing them to the AI
- A second window starts fresh instead of copying the open window's tabs
- Windows: PowerShell 7, Windows PowerShell, Command Prompt, Git Bash and WSL tabs; pick one per tab or as the default
- Connecting Claude Code, Codex and Gemini CLI is one click on first start, and covers each WSL distro too
- Paste files copied in Explorer, or drop them on a tab, and their paths are typed in, quoted for that tab's shell
- Updates download and install themselves, signed, then the app restarts with your tabs
- `--self-test` checks the shells, hooks and connecting on your own machine
