//! The shells a tab can run and the AI tools a tab can start, as found on this machine, and how
//! to start each one so the tab can follow its folder.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// AI tools a new tab can start with (only installed ones are offered): (name, command)
pub const AGENTS: [(&str, &str); 5] = [("Claude Code", "claude"), ("Codex", "codex"), ("Gemini", "gemini"), ("opencode", "opencode"), ("Aider", "aider")];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Shell {
    /// "default" on Linux / macOS; on Windows "pwsh", "powershell", "cmd", "gitbash" or "wsl:<distro>"
    pub id: String,
    pub label: String,
    #[serde(skip)]
    pub path: PathBuf,
}

/// What a tab starts with, besides the shell. Built from fixed words and checked ids only, so
/// nothing typed by a person or written by another program reaches a command line.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Launch {
    Agent { tool: String },
    Resume { agent: String, id: String },
    Branch { agent: String, id: String },
}

#[cfg(windows)]
pub const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW: helpers we run don't flash a console

fn which_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into()).split(';').map(|e| e.to_lowercase()).collect();
    for d in dirs {
        #[cfg(windows)]
        for e in &exts {
            let p = d.join(format!("{name}{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = d.join(name);
            if p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
                return Some(p);
            }
        }
    }
    None
}

/// PATH plus the usual per-user install folders: the app may be started from a launcher whose
/// PATH lacks ~/.local/bin, nvm, npm's global folder and friends.
fn search_dirs() -> Vec<PathBuf> {
    let home = crate::paths::home();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    #[cfg(windows)]
    {
        if let Some(a) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(a).join("npm"));
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(&l).join("Programs").join("claude"));
            dirs.push(PathBuf::from(l).join("Microsoft").join("WindowsApps"));
        }
        for d in [".local\\bin", ".bun\\bin", ".cargo\\bin", ".opencode\\bin"] {
            dirs.push(home.join(d));
        }
    }
    #[cfg(not(windows))]
    {
        for d in [".local/bin", ".npm-global/bin", ".bun/bin", ".cargo/bin", ".opencode/bin"] {
            dirs.push(home.join(d));
        }
        dirs.push("/usr/local/bin".into());
        dirs.push("/opt/homebrew/bin".into());
        if let Ok(rd) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("bin")).collect();
            v.sort();
            dirs.extend(v);
        }
    }
    dirs
}

/// A program on your PATH (on Windows also a .cmd one, such as npm).
pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains(['/', '\\']) {
        return None;
    }
    let dirs = search_dirs();
    // "tool.exe" as it is, too
    which_in(name, &dirs).or_else(|| dirs.iter().map(|d| d.join(name)).find(|p| cfg!(windows) && p.is_file()))
}

/// Installed AI tools: (name, command, full path)
pub fn agents() -> Vec<(String, String, PathBuf)> {
    let dirs = search_dirs();
    AGENTS.iter().filter_map(|(n, c)| which_in(c, &dirs).map(|p| (n.to_string(), c.to_string(), p))).collect()
}

/// The shells this machine has, the default first. Looked for once: on Windows that means asking
/// `wsl -l`, too slow to repeat for every new tab.
pub fn shells() -> Vec<Shell> {
    static FOUND: std::sync::OnceLock<Vec<Shell>> = std::sync::OnceLock::new();
    FOUND.get_or_init(find_shells).clone()
}

fn find_shells() -> Vec<Shell> {
    #[cfg(not(windows))]
    {
        let path = std::env::var_os("SHELL").map(PathBuf::from).filter(|p| p.is_file()).unwrap_or_else(|| "/bin/bash".into());
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "shell".into());
        vec![Shell { id: "default".into(), label: name, path }]
    }
    #[cfg(windows)]
    {
        let dirs = search_dirs();
        let mut out = vec![];
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| r"C:\Program Files".into());
        if let Some(p) = which_in("pwsh", &dirs).or_else(|| Some(pf.join("PowerShell").join("7").join("pwsh.exe")).filter(|p| p.is_file())) {
            out.push(Shell { id: "pwsh".into(), label: "PowerShell 7".into(), path: p });
        }
        let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("System32");
        out.push(Shell { id: "powershell".into(), label: "Windows PowerShell".into(), path: sys.join("WindowsPowerShell").join("v1.0").join("powershell.exe") });
        out.push(Shell { id: "cmd".into(), label: "Command Prompt".into(), path: sys.join("cmd.exe") });
        let mut git = vec![pf.join("Git").join("bin").join("bash.exe")];
        if let Some(x) = std::env::var_os("ProgramFiles(x86)") {
            git.push(PathBuf::from(x).join("Git").join("bin").join("bash.exe"));
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            git.push(PathBuf::from(l).join("Programs").join("Git").join("bin").join("bash.exe"));
        }
        if let Some(p) = git.into_iter().find(|p| p.is_file()) {
            out.push(Shell { id: "gitbash".into(), label: "Git Bash".into(), path: p });
        }
        let wsl = sys.join("wsl.exe");
        if wsl.is_file() {
            for d in wsl_distros(&wsl) {
                out.push(Shell { id: format!("wsl:{d}"), label: format!("WSL {d}"), path: wsl.clone() });
            }
        }
        out
    }
}

#[cfg(windows)]
fn run_hidden(exe: &Path, args: &[&str]) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(exe).args(args).creation_flags(NO_WINDOW).stdin(std::process::Stdio::null()).output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// `wsl -l -q` prints UTF-16; it lists distros without starting them.
#[cfg(windows)]
fn wsl_distros(wsl: &Path) -> Vec<String> {
    let Some(raw) = run_hidden(wsl, &["-l", "-q"]) else { return vec![] };
    let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&wide)
        .lines()
        .map(|l| l.trim().trim_matches('\0').to_string())
        .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)) && !l.starts_with("docker-desktop"))
        .collect()
}

/// Each WSL distro's home folder (this starts the distros, so only when you press Connect).
#[cfg(windows)]
pub fn wsl_homes() -> Vec<(String, String)> {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("System32");
    let wsl = sys.join("wsl.exe");
    wsl_distros(&wsl)
        .into_iter()
        .filter_map(|d| {
            let out = run_hidden(&wsl, &["-d", &d, "-e", "sh", "-c", "printf %s \"$HOME\""])?;
            let home = String::from_utf8(out).ok()?.trim().to_string();
            home.starts_with('/').then_some((d, home))
        })
        .collect()
}

/// A path a WSL or Git Bash tab printed, as Windows reaches it: /mnt/c/x and /c/x → C:\x, and in
/// WSL anything else → \\wsl.localhost\<distro>\… . None for other shells and other paths.
pub fn host_path(shell_id: &str, p: &str, cwd: Option<&str>) -> Option<String> {
    let distro = shell_id.strip_prefix("wsl:");
    if distro.is_none() && shell_id != "gitbash" {
        return None;
    }
    let abs = if p.starts_with('/') {
        p.to_string()
    } else {
        // relative: only against a folder in the same kind of path (a WSL tab reports /home/…)
        let c = cwd.filter(|c| c.starts_with('/') && !p.starts_with('~'))?;
        format!("{}/{}", c.trim_end_matches('/'), p.trim_start_matches("./"))
    };
    let drive = |rest: &str| -> Option<String> {
        let (d, tail) = rest.split_once('/').unwrap_or((rest, ""));
        (d.len() == 1 && d.as_bytes()[0].is_ascii_alphabetic()).then(|| format!("{}:\\{}", d.to_ascii_uppercase(), tail.replace('/', "\\")))
    };
    match distro {
        Some(d) => Some(abs.strip_prefix("/mnt/").and_then(drive).unwrap_or_else(|| format!(r"\\wsl.localhost\{d}{}", abs.replace('/', "\\")))),
        None => drive(abs.strip_prefix('/')?),
    }
}

pub fn shell_by_id(id: &str) -> Shell {
    let all = shells();
    all.iter().find(|s| s.id == id).cloned().unwrap_or_else(|| all.into_iter().next().unwrap())
}

/// The command line for a launch, in this shell's words. Session ids are checked again here.
fn launch_words(l: &Launch, posix: bool) -> Option<String> {
    let tool = |name: &str| -> Option<String> {
        AGENTS.iter().any(|(_, c)| *c == name).then_some(())?;
        // Linux / macOS: by full path, so a tab starts it even if its PATH lacks the folder
        #[cfg(not(windows))]
        if posix {
            if let Some((_, _, p)) = agents().into_iter().find(|(_, c, _)| c == name) {
                return Some(format!("'{}'", p.to_string_lossy().replace('\'', r"'\''")));
            }
        }
        let _ = posix;
        Some(name.to_string())
    };
    match l {
        Launch::Agent { tool: t } => tool(t),
        Launch::Resume { agent, id } if crate::paths::valid_session_id(id) => match agent.as_str() {
            "claude" => Some(format!("{} --resume {id}", tool("claude")?)),
            "codex" => Some(format!("{} resume {id}", tool("codex")?)),
            _ => None,
        },
        Launch::Branch { agent, id } if crate::paths::valid_session_id(id) => match agent.as_str() {
            "claude" => Some(format!("{} --resume {id} --fork-session", tool("claude")?)),
            "codex" => Some(format!("{} fork {id}", tool("codex")?)),
            _ => None,
        },
        _ => None,
    }
}

/// PowerShell: wrap your prompt so it also reports the folder (OSC 9;9, as Windows Terminal reads
/// it). PowerShell's `cd` doesn't change the process's own folder, so this is the only way to know.
/// No double quotes, so it survives Windows' command-line quoting unchanged.
pub const PS_INIT: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $global:__sgtPrompt = $function:prompt; function global:prompt { $e = [char]27; $p = & $global:__sgtPrompt; $e + ']9;9;' + $PWD.ProviderPath + $e + '\\' + $p }";
/// bash (Git Bash, WSL): report the folder as OSC 7 before each prompt
pub const BASH_PROMPT_COMMAND: &str = r#"printf '\033]7;file://%s%s\033\\' "${HOSTNAME:-}" "$PWD""#;

pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// false for WSL, whose folder goes in as `--cd`
    pub use_cwd: bool,
}

/// How to start `shell` in `cwd`, running `launch` first if given (and staying in the shell after).
pub fn spawn_spec(shell: &Shell, launch: Option<&Launch>, cwd: &str) -> SpawnSpec {
    let id = shell.id.as_str();
    let posix = !matches!(id, "pwsh" | "powershell" | "cmd");
    let cmd = launch.and_then(|l| launch_words(l, posix && !id.starts_with("wsl:")));
    let p = shell.path.clone();
    match id {
        "pwsh" | "powershell" => {
            let mut init = PS_INIT.to_string();
            if let Some(c) = &cmd {
                init.push_str("; ");
                init.push_str(c);
            }
            SpawnSpec { program: p, args: vec!["-NoLogo".into(), "-NoExit".into(), "-Command".into(), init], env: vec![], use_cwd: true }
        }
        "cmd" => {
            let args = match &cmd {
                Some(c) => vec!["/K".into(), c.clone()],
                None => vec![],
            };
            SpawnSpec { program: p, args, env: vec![("PROMPT".into(), "$e]9;9;$P$e\\$P$G".into())], use_cwd: true }
        }
        "gitbash" => {
            let mut args = vec!["--login".to_string(), "-i".into()];
            if let Some(c) = &cmd {
                args = vec!["--login".into(), "-ic".into(), format!("{c}; exec bash --login -i")];
            }
            SpawnSpec { program: p, args, env: vec![("PROMPT_COMMAND".into(), BASH_PROMPT_COMMAND.into()), ("CHERE_INVOKING".into(), "1".into())], use_cwd: true }
        }
        _ if id.starts_with("wsl:") => {
            let distro = &id[4..];
            let mut args = vec!["-d".to_string(), distro.into(), "--cd".into(), if cwd.is_empty() { "~".into() } else { cwd.into() }];
            if let Some(c) = &cmd {
                // bash, the shell WSL distros start with
                args.extend(["--".into(), "bash".into(), "-lic".into(), format!("{c}; exec bash -l")]);
            }
            let wslenv = std::env::var("WSLENV").unwrap_or_default();
            let wslenv = [wslenv.as_str(), "SITEGOOSE_TAB_ID", "SITEGOOSE_TAB_DIR/p", "PROMPT_COMMAND", "COLORTERM"].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(":");
            SpawnSpec { program: p, args, env: vec![("WSLENV".into(), wslenv), ("PROMPT_COMMAND".into(), BASH_PROMPT_COMMAND.into())], use_cwd: false }
        }
        _ => {
            // with a launch: run it in an interactive shell, then stay in that shell when it ends
            let sh = p.to_string_lossy().to_string();
            let args = match &cmd {
                Some(c) => vec!["-ic".into(), format!("{c}; exec \"{sh}\"")],
                None => vec![],
            };
            SpawnSpec { program: p, args, env: vec![], use_cwd: true }
        }
    }
}

/// Paths as this shell wants them typed: quoted, and in WSL as /mnt/c/…
pub fn quote_paths(shell_id: &str, paths: &[String]) -> String {
    let posix = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    let out: Vec<String> = paths
        .iter()
        .map(|p| match shell_id {
            "pwsh" | "powershell" => format!("'{}'", p.replace('\'', "''")),
            "cmd" => format!("\"{}\"", p.replace('"', "")),
            "gitbash" => posix(&win_to_posix(p, "/")),
            id if id.starts_with("wsl:") => posix(&win_to_posix(p, "/mnt/")),
            _ => posix(p),
        })
        .collect();
    out.join(" ") + " "
}

/// C:\Users\a b → <root>c/Users/a b (Git Bash: /c/…, WSL: /mnt/c/…); anything else unchanged.
pub fn win_to_posix(p: &str, root: &str) -> String {
    let b = p.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        format!("{root}{}{}", (b[0] as char).to_ascii_lowercase(), p[2..].replace('\\', "/"))
    } else {
        p.to_string()
    }
}

/// Whether a folder exists, so a tab can start in it ("" means home).
pub fn usable_dir(dir: &str) -> bool {
    !dir.is_empty() && Path::new(dir).is_dir()
}

#[cfg(test)]
mod tests {
    #[test]
    fn host_paths_from_wsl_and_git_bash() {
        use super::host_path;
        assert_eq!(host_path("wsl:Ubuntu", "/mnt/c/Users/me/a.txt", None).as_deref(), Some(r"C:\Users\me\a.txt"));
        assert_eq!(host_path("wsl:Ubuntu", "/home/me/p/a.rs", None).as_deref(), Some(r"\\wsl.localhost\Ubuntu\home\me\p\a.rs"));
        assert_eq!(host_path("wsl:Ubuntu", "src/a.rs", Some("/home/me/p")).as_deref(), Some(r"\\wsl.localhost\Ubuntu\home\me\p\src\a.rs"));
        assert_eq!(host_path("gitbash", "/d/work/x", None).as_deref(), Some(r"D:\work\x"));
        assert_eq!(host_path("gitbash", "/tmp/x", None), None);
        assert_eq!(host_path("gitbash", "src/a.rs", Some(r"C:\p")), None); // the usual lookup handles it
        assert_eq!(host_path("pwsh", "/mnt/c/x", None), None);
    }

    use super::*;

    fn shell(id: &str) -> Shell {
        Shell { id: id.into(), label: id.into(), path: "/bin/bash".into() }
    }

    #[test]
    fn launches_are_checked() {
        assert_eq!(launch_words(&Launch::Resume { agent: "codex".into(), id: "0b7c6f2e-1234".into() }, false).as_deref(), Some("codex resume 0b7c6f2e-1234"));
        assert_eq!(launch_words(&Launch::Branch { agent: "claude".into(), id: "0b7c6f2e-1234".into() }, false).as_deref(), Some("claude --resume 0b7c6f2e-1234 --fork-session"));
        assert_eq!(launch_words(&Launch::Resume { agent: "claude".into(), id: "x; rm -rf ~".into() }, false), None);
        assert_eq!(launch_words(&Launch::Agent { tool: "rm".into() }, false), None);
    }

    #[test]
    fn specs() {
        let s = spawn_spec(&shell("pwsh"), Some(&Launch::Agent { tool: "codex".into() }), "");
        assert_eq!(s.args[..3], ["-NoLogo", "-NoExit", "-Command"]);
        assert!(s.args[3].ends_with("; codex") && !s.args[3].contains('"'));
        let s = spawn_spec(&shell("cmd"), None, "");
        assert!(s.args.is_empty() && s.env[0].1.starts_with("$e]9;9;"));
        let s = spawn_spec(&shell("wsl:Ubuntu"), None, "/home/a");
        assert_eq!(s.args, ["-d", "Ubuntu", "--cd", "/home/a"]);
        assert!(!s.use_cwd && s.env[0].1.contains("SITEGOOSE_TAB_DIR/p"));
        let s = spawn_spec(&shell("default"), None, "");
        assert!(s.args.is_empty());
    }

    #[test]
    fn quoting() {
        assert_eq!(quote_paths("default", &["/a b/it's".into()]), r"'/a b/it'\''s' ");
        assert_eq!(quote_paths("pwsh", &["C:\\it's".into()]), "'C:\\it''s' ");
        assert_eq!(quote_paths("wsl:Ubuntu", &["C:\\Users\\a b".into()]), "'/mnt/c/Users/a b' ");
        assert_eq!(quote_paths("gitbash", &["D:\\x".into()]), "'/d/x' ");
        assert_eq!(quote_paths("cmd", &["C:\\a b".into(), "C:\\c".into()]), "\"C:\\a b\" \"C:\\c\" ");
    }
}
