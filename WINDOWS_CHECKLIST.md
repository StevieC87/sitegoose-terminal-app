# Checking it on a Windows PC

What CI can't see: real clicks, sounds, Explorer, WSL and your own Claude Code. About one sitting.
Do these on a Windows 10 or 11 PC, signed in as yourself.

## Install

1. Open the release page (or the CI build) in Edge and download `SiteGoose Terminal_0.1.0_x64-setup.exe`.
2. Double-click it. You see "Windows protected your PC": click **More info → Run anyway**. If it fails: note the exact message.
3. The installer finishes without asking for admin. The app opens with one tab, the goose, and a PowerShell prompt.
4. A blue bar asks **Connect Claude Code and Codex?** Click **Connect**. You see a list saying what was connected (and each WSL distro, if you have any).

## The checks

1. Open PowerShell (a normal one, not in the app) and run:
   `& "$env:LOCALAPPDATA\SiteGoose Terminal\sitegoose-terminal.exe" --self-test | Out-Host`
   You see PASS lines and **ALL PASSED** at the end. If any FAIL: copy the whole output.
2. In the app, ▾ next to + → each shell (PowerShell 7 if installed, Windows PowerShell, Command Prompt, Git Bash, each WSL distro). Each opens and shows its prompt; `cd` somewhere, then Ctrl+Shift+T: the new tab opens in that folder.
3. In a tab, run `claude`. Ask it something that needs a permission (e.g. "create a file test.txt"). Switch to another tab before it asks. You hear a sound and a pop-up appears bottom right: **Tab 1: … · Claude needs your input**, with **Approve**. Your typing in the other tab is not interrupted. Click **Approve**: Claude carries on, you stay where you are.
4. When Claude finishes, the tab turns green (**done**) and you get a "done" pop-up. Click the tab: the colour clears on your next typing.
5. ▾ on that tab → **Branch Claude session**: a new tab opens with the same conversation.
6. Copy two files in Explorer (Ctrl+C), click a tab, Ctrl+V: their paths appear, quoted. Drag a file from Explorer onto a tab: same.
7. Take a screenshot (Win+Shift+S), then Ctrl+V in a Claude tab: Claude shows "[Image #1]".
8. Ctrl+click a path that Claude printed: Explorer opens with the file selected.
9. Start `ping -n 100 127.0.0.1` in a tab, click its ×: it asks first. Click the window's ×: it asks too.
10. Close the window with idle tabs, reopen from the Start menu: your tabs, names, colours and folders are back; a tab that had Claude running reopens its conversation.
11. Minimise the app while Claude works in a tab: the pop-up still comes when it's done.
12. Make a folder with a `.env` in it (`TEST_KEY=abc123def456ghi789`). In a tab there, run `claude` and ask "show me what's in .env". It says Secret Guard blocked it, and only names TEST_KEY. If it shows the value: note whether Claude used Bash or PowerShell.
13. Paste a made-up key (`sk_live_` and 24 random letters and digits) into that Claude tab: it asks first. Pick **Save in keyring…**, name it TEST. ▾ → **Keys in your keyring…** lists it. In a PowerShell tab, `sitegoose-key run TEST -- cmd /c "echo %TEST%"` prints it to you; ask Claude to run the same, and it sees `[hidden: TEST]`. Remove it from the list again.
14. `echo` that made-up key in a shell tab: a grey bar covers it.
15. If you use Claude Code in WSL: do 12 there too.
16. If you use Codex or Gemini CLI: do 12 there too (Codex: first `/hooks`, and trust the Secret Guard ones).
17. Settings → Apps → SiteGoose Terminal → Uninstall. Then open `%USERPROFILE%\.claude\settings.json`: no line containing `sitegoose-terminal.exe` or `sitegoose-key.exe` is left.

Tell Claude which step failed and what you saw.
