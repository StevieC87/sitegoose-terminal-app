//! Connect (or disconnect) Claude Code, Codex, Gemini CLI and opencode: tab status, and Secret Guard.
//! The same job as the old app's `install-hooks.py`: keeps every other setting, backs files up first,
//! safe to rerun.
//!
//! Our hooks are recognised by `--hook` or `--guard` plus "sitegoose" in the command. The old GTK
//! app's hooks run `sitegoose-hook.sh` and `secret-guard.py`, so neither app ever removes the other's.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// (Claude event, matcher, status the hook reports)
const WANT: [(&str, Option<&str>, &str); 6] = [
    ("UserPromptSubmit", None, "working"),
    ("PostToolUse", None, "working"),
    ("Notification", Some("permission_prompt|elicitation_dialog"), "waiting"),
    ("Stop", None, "done"),
    ("StopFailure", None, "failed"),
    ("SessionEnd", None, "clear"),
];

type Guard = [(&'static str, Option<&'static str>, u32); 4];
/// Secret Guard's hooks: (event, matcher, timeout). Claude and Codex count in seconds, Gemini in milliseconds
const CLAUDE_GUARD: Guard = [
    ("SessionStart", None, 5),
    ("PreToolUse", Some("Bash|PowerShell|Monitor|Read|Grep|Write|Edit|MultiEdit|NotebookEdit|mcp__.*"), 15),
    ("PostToolUse", Some("Bash|PowerShell|Monitor|Read|Grep|WebFetch|mcp__.*"), 10),
    ("UserPromptSubmit", None, 5),
];
const CODEX_GUARD: Guard = [("SessionStart", None, 5), ("PreToolUse", Some("Bash|apply_patch|mcp__.*"), 15), ("PostToolUse", Some("Bash|mcp__.*"), 10), ("UserPromptSubmit", None, 5)];
const GEMINI_GUARD: Guard = [
    ("SessionStart", None, 5000),
    ("BeforeTool", Some("run_shell_command|read_file|read_many_files|grep_search|search_file_content|write_file|replace|mcp_.*"), 15000),
    ("AfterTool", Some("run_shell_command|read_file|read_many_files|grep_search|search_file_content|web_fetch|mcp_.*"), 10000),
    ("BeforeAgent", None, 5000),
];

/// One place to connect: your own home, or (on Windows) a WSL distro's.
#[derive(Clone, Debug)]
pub struct Target {
    pub label: String,
    pub home: PathBuf,
    /// How a hook command in this home calls the app
    pub caller: Caller,
    /// `sitegoose-key`, which runs Secret Guard, as this home reaches it
    pub helper: String,
    /// the WSL distro this home is in
    pub wsl: Option<String>,
}

#[derive(Clone, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Caller {
    /// sh on Linux / macOS: `test -x '<exe>' && '<exe>' --hook x`, silent if the app was removed
    Posix(String),
    /// Windows, `"C:/…/sitegoose-terminal.exe" --hook x`. `bash`: Git Bash is installed, so Claude Code
    /// runs its hooks there; without it they run in PowerShell, where that line is a syntax error, so
    /// Claude is told to start the program itself (`args`)
    Windows { exe: String, bash: bool },
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

impl Caller {
    fn exe(&self) -> &str {
        match self {
            Caller::Posix(e) | Caller::Windows { exe: e, .. } => e,
        }
    }
    /// Claude Code's hook for a status.
    pub fn status(&self, status: &str) -> Value {
        match self {
            Caller::Posix(e) => json!({ "type": "command", "command": format!("test -x {q} && {q} --hook {status}", q = quote(e)), "timeout": 3 }),
            Caller::Windows { exe, bash: true } => json!({ "type": "command", "command": format!("\"{exe}\" --hook {status}"), "timeout": 3 }),
            Caller::Windows { exe, bash: false } => json!({ "type": "command", "command": exe, "args": ["--hook", status], "timeout": 3 }),
        }
    }
}

impl Target {
    /// Secret Guard's hook for a tool. Each one runs hooks in a shell of its own choice on Windows:
    /// Claude Code in Git Bash (or see `Caller`), Codex in cmd, Gemini in PowerShell.
    pub fn guard(&self, agent: &str, timeout: u32) -> Value {
        let q = quote(&self.helper);
        let command = match (&self.caller, &self.wsl, agent) {
            // the guard is a Windows program: send it this distro's env variables ahead of the event
            (Caller::Posix(_), Some(d), _) => format!("if test -x {q}; then {{ env -0; printf '\\0'; cat; }} | {q} --guard {agent} --wsl {}; fi", quote(d)),
            (Caller::Posix(_), None, _) => format!("if test -x {q}; then {q} --guard {agent}; fi"),
            (Caller::Windows { bash: false, .. }, _, "claude") => return json!({ "type": "command", "command": self.helper, "args": ["--guard", "claude"], "timeout": timeout }),
            (Caller::Windows { .. }, _, "gemini") => format!("& \"{}\" --guard gemini", self.helper),
            (Caller::Windows { .. }, _, _) => format!("\"{}\" --guard {agent}", self.helper),
        };
        json!({ "type": "command", "command": command, "timeout": timeout })
    }

    fn guards(&self, agent: &str, want: &Guard) -> Vec<(&'static str, Value)> {
        want.iter().map(|(ev, m, t)| (*ev, group(*m, self.guard(agent, *t)))).collect()
    }
}

fn group(matcher: Option<&str>, hook: Value) -> Value {
    let mut g = Map::new();
    if let Some(m) = matcher {
        g.insert("matcher".into(), json!(m));
    }
    g.insert("hooks".into(), json!([hook]));
    Value::Object(g)
}

/// Ours: `--hook` or `--guard`, and "sitegoose", in the command. The old app's never has either.
fn ours(cmd: &str) -> bool {
    (cmd.contains("--hook") || cmd.contains("--guard")) && cmd.to_lowercase().contains("sitegoose")
}

fn our_hook(h: &Value) -> bool {
    let args = h["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    ours(&format!("{} {args}", h["command"].as_str().unwrap_or("")))
}

/// What happened, one line per tool, in plain words for the dialog.
pub type Report = Vec<String>;

/// `opencode`: add its plugin even if opencode has to download its plugin package first.
pub fn connect(t: &Target, remove: bool, opencode: bool) -> Report {
    let status = WANT.iter().map(|(ev, m, s)| (*ev, group(*m, t.caller.status(s))));
    let claude = status.chain(t.guards("claude", &CLAUDE_GUARD)).collect();
    let mut guard = edit_hooks(t, "Codex Secret Guard", ".codex", "hooks.json", t.guards("codex", &CODEX_GUARD), remove);
    if !remove && guard.contains("connected") {
        guard += ". Codex skips new hooks until you trust them: start codex, type /hooks and trust the Secret Guard ones";
    }
    vec![
        edit_hooks(t, "Claude Code", ".claude", "settings.json", claude, remove),
        codex(t, remove),
        guard,
        edit_hooks(t, "Gemini CLI", ".gemini", "settings.json", t.guards("gemini", &GEMINI_GUARD), remove),
        opencode_plugin(t, remove, opencode),
    ]
}

fn backup(path: &Path, name: &str) -> std::io::Result<()> {
    std::fs::copy(path, path.with_file_name(name)).map(|_| ())
}

/// Put our hooks in a tool's JSON settings, after your own.
fn edit_hooks(t: &Target, name: &str, folder: &str, file_name: &str, want: Vec<(&str, Value)>, remove: bool) -> String {
    let dir = t.home.join(folder);
    let file = dir.join(file_name);
    if !dir.is_dir() {
        return format!("{name}: not found in {}, skipped", t.label);
    }
    let file = file.canonicalize().unwrap_or(file); // a linked settings file stays a link
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut d: Value = if text.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(&text) {
            Ok(v @ Value::Object(_)) => v,
            // never rewrite a file we can't read: that could wipe your settings
            _ => return format!("{name}: {} isn't valid JSON, so it was left alone. Fix it and try again", file.display()),
        }
    };
    let changed_before = d.clone();
    let root = d.as_object_mut().unwrap();
    if !root.get("hooks").is_some_and(Value::is_object) {
        if root.contains_key("hooks") {
            return format!("{name}: \"hooks\" in {} isn't an object, so it was left alone", file.display());
        }
        root.insert("hooks".into(), json!({}));
    }
    let hooks = root.get_mut("hooks").unwrap().as_object_mut().unwrap();
    // always take ours out first, so a moved app gets its hooks re-pointed instead of doubled
    let events: Vec<String> = hooks.keys().cloned().collect();
    for ev in events {
        let Some(groups) = hooks.get_mut(&ev).and_then(Value::as_array_mut) else { continue };
        for g in groups.iter_mut() {
            if let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                list.retain(|h| !our_hook(h));
            }
        }
        groups.retain(|g| !g.get("hooks").and_then(Value::as_array).is_some_and(|l| l.is_empty()));
        if groups.is_empty() {
            hooks.remove(&ev);
        }
    }
    if !remove {
        for (ev, g) in want {
            if let Some(groups) = hooks.entry(ev).or_insert_with(|| json!([])).as_array_mut() {
                groups.push(g);
            }
        }
    }
    if root.get("hooks").and_then(Value::as_object).is_some_and(Map::is_empty) && changed_before.get("hooks").is_none() {
        root.remove("hooks");
    }
    if d == changed_before {
        return format!("{name}: {}", if remove { "nothing to remove" } else { "already connected" });
    }
    let bak = format!("{file_name}.bak-sitegoose-app");
    let had = file.exists();
    if had {
        if let Err(e) = backup(&file, &bak) {
            return format!("{name}: couldn't back up {} ({e}), so nothing was changed", file.display());
        }
    }
    let out = serde_json::to_string_pretty(&d).unwrap() + "\n";
    match crate::paths::write_atomic(&file, out.as_bytes()) {
        Ok(()) => format!("{name}: {}{}", if remove { "disconnected" } else { "connected" }, if had { format!(" (backup: {bak})") } else { String::new() }),
        Err(e) => format!("{name}: couldn't write {} ({e})", file.display()),
    }
}

/// opencode has no hooks in its settings: it loads a small plugin, which asks Secret Guard.
fn opencode_plugin(t: &Target, remove: bool, wanted: bool) -> String {
    let dir = t.home.join(".config").join("opencode");
    let plugin = dir.join("plugins").join("sitegoose-secret-guard-app.js"); // the old app has its own
    if remove {
        return match std::fs::remove_file(&plugin) {
            Ok(()) => "opencode: disconnected".into(),
            Err(_) => "opencode: nothing to remove".into(),
        };
    }
    if !dir.is_dir() {
        return format!("opencode: not found in {}, skipped", t.label);
    }
    // with its first plugin, opencode downloads a package at startup, which can take long or hang: only on request
    if !(wanted || plugin.exists() || dir.join("node_modules").join("@opencode-ai").join("plugin").is_dir()) {
        return "opencode: Secret Guard is off there. Turn it on from the tab ▾ menu (opencode then downloads its plugin package once)".into();
    }
    let text = include_str!("opencode-guard.js").replace("\"@HELPER@\"", &json!(t.helper).to_string()).replace("\"@WSL@\"", &json!(t.wsl).to_string());
    if std::fs::read_to_string(&plugin).is_ok_and(|x| x == text) {
        return "opencode: already connected".into();
    }
    match std::fs::create_dir_all(plugin.parent().unwrap()).and_then(|_| crate::paths::write_atomic(&plugin, text.as_bytes())) {
        Ok(()) => "opencode: connected".into(),
        Err(e) => format!("opencode: couldn't write {} ({e})", plugin.display()),
    }
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn codex(t: &Target, remove: bool) -> String {
    // Codex runs `notify` when a turn finishes and adds the event as a JSON argument
    let dir = t.home.join(".codex");
    let file = dir.join("config.toml");
    if !dir.is_dir() {
        return format!("Codex: not found in {}, skipped", t.label);
    }
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let is_notify = |l: &str| l.trim_start().starts_with("notify") && l.trim_start()[6..].trim_start().starts_with('=');
    let mine = |l: &str| is_notify(l) && ours(l);
    let want = format!("notify = [{}, \"--hook\", \"turn-done\"]\n", toml_str(t.caller.exe()));
    let has_mine = lines.iter().any(|l| mine(l));
    let new_text = if remove {
        if !has_mine {
            return "Codex: nothing to remove".into();
        }
        lines.iter().filter(|l| !mine(l)).copied().collect::<String>()
    } else if has_mine {
        if lines.iter().any(|l| **l == want || l.trim_end() == want.trim_end()) {
            return "Codex: already connected".into();
        }
        lines.iter().map(|l| if mine(l) { want.as_str() } else { l }).collect()
    } else if lines.iter().any(|l| is_notify(l)) {
        // one notify line only: the old app's or your own stays; Codex tabs then fall back to watching output
        return format!("Codex: {} already has a notify line (the old SiteGoose Terminal's or your own), so it was left alone. Codex tabs still show working and done from their output", file.display());
    } else {
        // a top-level key must come before any [table]
        format!("{want}{text}")
    };
    if file.exists() {
        if let Err(e) = backup(&file, "config.toml.bak-sitegoose-app") {
            return format!("Codex: couldn't back up {} ({e}), so nothing was changed", file.display());
        }
    }
    match crate::paths::write_atomic(&file, new_text.as_bytes()) {
        Ok(()) if remove => "Codex: disconnected".into(),
        Ok(()) => "Codex: connected (backup: config.toml.bak-sitegoose-app)".into(),
        Err(e) => format!("Codex: couldn't write {} ({e})", file.display()),
    }
}

/// Whether this home already has our Claude hooks, Secret Guard's included (for the first-run question).
pub fn is_connected(t: &Target) -> bool {
    let Ok(text) = std::fs::read_to_string(t.home.join(".claude").join("settings.json")) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    let has = |want: Value| v["hooks"]["UserPromptSubmit"].as_array().is_some_and(|groups| groups.iter().any(|g| g["hooks"].as_array().is_some_and(|l| l.contains(&want))));
    has(t.caller.status("working")) && has(t.guard("claude", CLAUDE_GUARD[3].2))
}

/// The app's own path, as the hooks will call it.
pub fn own_exe() -> Option<String> {
    // an AppImage runs from a new temporary mount each time; $APPIMAGE is the file itself
    let p = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())?;
    let p = p.canonicalize().unwrap_or(p);
    let s = p.to_string_lossy().to_string();
    #[cfg(windows)]
    let s = s.trim_start_matches(r"\\?\").replace('\\', "/");
    Some(s)
}

/// `sitegoose-key`, next to the app. An AppImage's insides move at every start, so there it's the
/// AppImage itself, which answers to the same words.
pub fn own_helper() -> Option<String> {
    let exe = own_exe()?;
    if std::env::var_os("APPIMAGE").is_some() {
        return Some(exe);
    }
    let (dir, _) = exe.rsplit_once('/')?;
    let helper = format!("{dir}/sitegoose-key{}", std::env::consts::EXE_SUFFIX);
    Some(if Path::new(&helper).is_file() { helper } else { exe })
}

/// Your own home, the only place looked at on start (WSL distros start only when you press Connect).
pub fn home_target() -> Option<Target> {
    let (exe, helper) = (own_exe()?, own_helper()?);
    #[cfg(windows)]
    let (label, caller) = ("Windows", Caller::Windows { exe, bash: crate::shells::shells().iter().any(|s| s.id == "gitbash") });
    #[cfg(not(windows))]
    let (label, caller) = ("your home folder", Caller::Posix(exe));
    Some(Target { label: label.into(), home: crate::paths::home(), caller, helper, wsl: None })
}

/// Every place to connect: your home, and on Windows each WSL distro with one of the AI tools in it.
pub fn targets() -> Vec<Target> {
    let Some(home) = home_target() else { return vec![] };
    #[cfg(windows)]
    let (exe, helper) = (home.caller.exe().to_string(), home.helper.clone());
    #[allow(unused_mut)]
    let mut out = vec![home];
    #[cfg(windows)]
    for (distro, home) in crate::shells::wsl_homes() {
        let unc = PathBuf::from(format!(r"\\wsl.localhost\{distro}{}", home.replace('/', "\\")));
        if unc.join(".claude").is_dir() || unc.join(".codex").is_dir() || unc.join(".gemini").is_dir() || unc.join(".config").join("opencode").is_dir() {
            // inside WSL the app is reached through /mnt/c/…; WSLENV carries the tab's id and folder
            let mnt = |p: &str| p.split_once(":/").map(|(drive, rest)| format!("/mnt/{}/{}", drive.to_lowercase(), rest));
            let (Some(exe), Some(helper)) = (mnt(&exe), mnt(&helper)) else { continue };
            out.push(Target { label: format!("WSL {distro}"), home: unc, caller: Caller::Posix(exe), helper, wsl: Some(distro) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(home: &Path) -> Target {
        Target { label: "test".into(), home: home.into(), caller: Caller::Posix("/opt/sitegoose-terminal/sitegoose-terminal".into()), helper: "/opt/sitegoose-terminal/sitegoose-key".into(), wsl: None }
    }

    fn settings(home: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap()
    }

    #[test]
    fn connect_keeps_others_and_old_app_and_reruns_cleanly() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join(".claude")).unwrap();
        let before = r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"/home/x/sitegoose-terminal/sitegoose-hook.sh done","timeout":3}]},{"hooks":[{"type":"command","command":"my-own-thing"}]}]},"zeta":1}"#;
        std::fs::write(d.path().join(".claude/settings.json"), before).unwrap();
        let t = target(d.path());
        let r = connect(&t, false, false);
        assert!(r[0].contains("connected"), "{r:?}");
        let s = settings(d.path());
        // key order kept
        let keys: Vec<_> = s.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["model", "hooks", "zeta"]);
        let stop = s["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 3, "old app's hook, own hook, ours");
        assert!(stop[0]["hooks"][0]["command"].as_str().unwrap().contains("sitegoose-hook.sh"));
        assert!(stop[2]["hooks"][0]["command"].as_str().unwrap().ends_with("--hook done"));
        assert_eq!(s["hooks"]["Notification"][0]["matcher"], "permission_prompt|elicitation_dialog");
        assert!(d.path().join(".claude/settings.json.bak-sitegoose-app").exists());
        // rerun: no duplicates
        assert!(connect(&t, false, false)[0].contains("already"));
        assert_eq!(settings(d.path())["hooks"]["Stop"].as_array().unwrap().len(), 3);
        // remove: only ours goes
        connect(&t, true, false);
        let s = settings(d.path());
        assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert!(s["hooks"].get("UserPromptSubmit").is_none());
        assert_eq!(s["model"], "opus");
    }

    #[test]
    fn broken_or_missing_files() {
        let d = tempfile::tempdir().unwrap();
        let t = target(d.path());
        assert!(connect(&t, false, false)[0].contains("not found"));
        std::fs::create_dir(d.path().join(".claude")).unwrap();
        std::fs::write(d.path().join(".claude/settings.json"), "{ \"model\": \"opus\", }").unwrap();
        assert!(connect(&t, false, false)[0].contains("isn't valid JSON"));
        assert_eq!(std::fs::read_to_string(d.path().join(".claude/settings.json")).unwrap(), "{ \"model\": \"opus\", }");
        std::fs::write(d.path().join(".claude/settings.json"), "").unwrap();
        assert!(connect(&t, false, false)[0].contains("connected"));
        assert!(settings(d.path())["hooks"]["Stop"].is_array());
    }

    #[test]
    fn codex_lines() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join(".codex")).unwrap();
        let cfg = d.path().join(".codex/config.toml");
        std::fs::write(&cfg, "model = \"o4\"\n[profiles.x]\nmodel = \"y\"\n").unwrap();
        let t = target(d.path());
        assert!(connect(&t, false, false)[1].contains("connected"));
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.starts_with("notify = [\"/opt/sitegoose-terminal/sitegoose-terminal\", \"--hook\", \"turn-done\"]\n"));
        assert!(connect(&t, false, false)[1].contains("already"));
        connect(&t, true, false);
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "model = \"o4\"\n[profiles.x]\nmodel = \"y\"\n");
        // someone else's notify line is left alone
        std::fs::write(&cfg, "notify = [\"/home/x/sitegoose-terminal/sitegoose-hook.sh\", \"turn-done\"]\n").unwrap();
        assert!(connect(&t, false, false)[1].contains("left alone"));
    }

    #[test]
    fn commands_for_each_shell() {
        assert_eq!(Caller::Posix("/a b/it's".into()).status("done")["command"], r"test -x '/a b/it'\''s' && '/a b/it'\''s' --hook done");
        let win = |bash| Target {
            label: "w".into(), home: "/x".into(), wsl: None, helper: "C:/A B/sitegoose-key.exe".into(),
            caller: Caller::Windows { exe: "C:/A B/sitegoose-terminal.exe".into(), bash },
        };
        assert_eq!(win(true).caller.status("working")["command"], "\"C:/A B/sitegoose-terminal.exe\" --hook working");
        // no Git Bash: started directly, since PowerShell can't run a line that begins with a quoted path
        let h = win(false).caller.status("working");
        assert_eq!((&h["command"], &h["args"]), (&json!("C:/A B/sitegoose-terminal.exe"), &json!(["--hook", "working"])));
        assert_eq!(win(false).guard("claude", 5)["args"], json!(["--guard", "claude"]));
        assert_eq!(win(false).guard("codex", 5)["command"], "\"C:/A B/sitegoose-key.exe\" --guard codex");
        assert_eq!(win(true).guard("gemini", 5)["command"], "& \"C:/A B/sitegoose-key.exe\" --guard gemini");
        for h in [win(true).caller.status("done"), win(false).caller.status("done"), win(false).guard("claude", 5), win(true).guard("gemini", 5)] {
            assert!(our_hook(&h), "{h}");
        }
        assert!(!ours("/home/x/sitegoose-terminal/sitegoose-hook.sh working") && !ours("/home/x/sitegoose-terminal/secret-guard.py codex"));
    }

    #[test]
    fn guard_hooks_come_and_go() {
        let d = tempfile::tempdir().unwrap();
        for f in [".claude", ".codex", ".gemini", ".config/opencode"] {
            std::fs::create_dir_all(d.path().join(f)).unwrap();
        }
        std::fs::write(d.path().join(".gemini/settings.json"), r#"{"hooks":{"disabled":["x"]},"theme":"a"}"#).unwrap();
        let t = target(d.path());
        assert!(!is_connected(&t));
        let r = connect(&t, false, false);
        assert!(is_connected(&t) && r[2].contains("/hooks") && r[3].contains("connected") && r[4].contains("off there"), "{r:?}");
        let g: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join(".gemini/settings.json")).unwrap()).unwrap();
        assert_eq!((&g["hooks"]["disabled"], &g["hooks"]["BeforeTool"][0]["hooks"][0]["timeout"]), (&json!(["x"]), &json!(15000)));
        let plugin = d.path().join(".config/opencode/plugins/sitegoose-secret-guard-app.js");
        assert!(!plugin.exists() && connect(&t, false, true)[4].ends_with("connected") && plugin.exists());
        let js = std::fs::read_to_string(&plugin).unwrap();
        assert!(js.contains(r#""/opt/sitegoose-terminal/sitegoose-key""#) && !js.contains("@HELPER@") && !js.contains("@WSL@"), "{js}");
        connect(&t, true, false);
        assert!(!is_connected(&t) && !plugin.exists());
        assert!(!std::fs::read_to_string(d.path().join(".codex/hooks.json")).unwrap().contains("sitegoose"));
        let g: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join(".gemini/settings.json")).unwrap()).unwrap();
        assert_eq!(g, json!({"hooks":{"disabled":["x"]},"theme":"a"}));
    }

    /// The WSL command, run by a real sh: the env variables arrive first, then an empty one, then the event.
    #[cfg(target_os = "linux")]
    #[test]
    fn wsl_command_sends_env_then_event() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("it's sitegoose-key");
        std::fs::write(&fake, "#!/bin/sh\necho \"$@\" > \"$OUT.args\"; cat > \"$OUT\"\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = Target { wsl: Some("Ubuntu".into()), helper: fake.to_string_lossy().into(), ..target(d.path()) };
        let out = d.path().join("out");
        let mut c = std::process::Command::new("sh").arg("-c").arg(t.guard("claude", 5)["command"].as_str().unwrap()).env("OUT", &out).env("MULTI", "a\nb").stdin(std::process::Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(b"{\"x\":1}").unwrap();
        assert!(c.wait().unwrap().success());
        let got = std::fs::read(&out).unwrap();
        let n = got.windows(2).position(|w| w == [0, 0]).unwrap();
        assert_eq!(&got[n + 2..], b"{\"x\":1}");
        assert!(got[..n].split(|b| *b == 0).any(|v| v == b"MULTI=a\nb"));
        assert_eq!(std::fs::read_to_string(d.path().join("out.args")).unwrap().trim(), "--guard claude --wsl Ubuntu");
    }
}
