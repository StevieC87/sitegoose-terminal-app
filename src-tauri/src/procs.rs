//! What is running in a tab, and which folder it is in.
//!
//! Linux and macOS ask the terminal which process group is in front (`tcgetpgrp`), as the old app
//! did. Windows has no such thing, so it looks for processes started by the tab's shell, with the
//! process list read at most once a second.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// The process list, refreshed at most once a second (on Windows that's what costs CPU).
pub struct Procs {
    sys: Mutex<(Option<System>, Option<Instant>)>,
}

impl Default for Procs {
    fn default() -> Self {
        Procs { sys: Mutex::new((System::new().ok(), None)) }
    }
}

/// Names for the AI tools, wherever they were installed from: "node …/claude-code/cli.js",
/// "claude.exe", "node …/bin/codex"…
fn agent_name(args: &[String]) -> Option<&'static str> {
    let joined = args.iter().take(4).map(|a| a.to_lowercase().replace('\\', "/")).collect::<Vec<_>>();
    let base = |a: &String| a.rsplit('/').next().unwrap_or(a).trim_end_matches(".exe").trim_end_matches(".cmd").trim_end_matches(".js").to_string();
    for a in &joined {
        let b = base(a);
        if b == "claude" || a.contains("@anthropic-ai/claude-code") {
            return Some("Claude Code");
        }
        if b == "codex" || a.contains("@openai/codex") {
            return Some("Codex");
        }
        if b == "gemini" || a.contains("gemini-cli") {
            return Some("Gemini");
        }
        if b == "opencode" || a.contains("opencode-ai") {
            return Some("opencode");
        }
        if b == "aider" {
            return Some("Aider");
        }
    }
    None
}

/// Programs Windows starts alongside every console program; not something you ran.
#[cfg(windows)]
const HELPERS: [&str; 3] = ["conhost.exe", "openconsole.exe", "wslhost.exe"];

#[cfg_attr(target_os = "linux", allow(dead_code))]
impl Procs {
    /// None if the system won't give us its process list
    fn with_sys<R>(&self, cwd: bool, f: impl FnOnce(&System) -> Option<R>) -> Option<R> {
        let mut g = self.sys.lock().unwrap();
        let fresh = g.1.is_some_and(|t| t.elapsed() < Duration::from_millis(900));
        let (sys, stamp) = &mut *g;
        let sys = sys.as_mut()?;
        if !fresh || cwd {
            let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet);
            let kind = if cwd { kind.with_cwd(UpdateKind::Always) } else { kind };
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
            *stamp = Some(Instant::now());
        }
        f(sys)
    }

    fn describe(p: &sysinfo::Process) -> String {
        let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().to_string()).collect();
        if let Some(n) = agent_name(&args) {
            return n.into();
        }
        let n = p.name().to_string_lossy().to_string();
        let n = n.strip_suffix(".exe").unwrap_or(&n).to_string();
        if n.is_empty() { "a program".into() } else { n }
    }

    /// Name of the program running in the tab ("Claude Code", "npm"…), or None at a bare prompt.
    /// `pgrp` is the terminal's foreground process group (Linux / macOS), `shell` the shell's pid.
    pub fn running(&self, shell: u32, pgrp: Option<u32>) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            let pg = pgrp.filter(|pg| *pg != shell)?;
            let raw = std::fs::read(format!("/proc/{pg}/cmdline")).unwrap_or_default();
            let args: Vec<String> = raw.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).to_string()).collect();
            if let Some(n) = agent_name(&args) {
                return Some(n.into());
            }
            let comm = std::fs::read_to_string(format!("/proc/{pg}/comm")).unwrap_or_default();
            Some(if comm.trim().is_empty() { "a program".into() } else { comm.trim().into() })
        }
        #[cfg(target_os = "macos")]
        {
            let pg = pgrp.filter(|pg| *pg != shell)?;
            Some(self.with_sys(false, |s| s.process(Pid::from_u32(pg)).map(Self::describe)).unwrap_or_else(|| "a program".into()))
        }
        #[cfg(windows)]
        {
            let _ = pgrp;
            self.with_sys(false, |s| {
                let root = Pid::from_u32(shell);
                // the shell's children; the first that isn't a console helper is what you ran
                let mut kids: Vec<&sysinfo::Process> = s
                    .processes()
                    .values()
                    .filter(|p| p.parent() == Some(root) && !HELPERS.contains(&p.name().to_string_lossy().to_lowercase().as_str()))
                    .collect();
                kids.sort_by_key(|p| p.start_time());
                let first = kids.first()?;
                // a shim (claude.cmd → node) names itself; look one level down for the tool
                let mut name = Self::describe(first);
                if agent_name(&[name.clone()]).is_none() {
                    if let Some(grand) = s.processes().values().find(|p| p.parent() == Some(first.pid()) && agent_name(&p.cmd().iter().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>()).is_some()) {
                        name = Self::describe(grand);
                    }
                }
                Some(name)
            })
        }
    }

    /// The shell's folder (Linux: /proc; macOS and Windows: from the process list).
    pub fn cwd(&self, shell: u32) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            let p = std::fs::read_link(format!("/proc/{shell}/cwd")).ok()?;
            let s = p.to_string_lossy().to_string();
            (!s.ends_with(" (deleted)")).then_some(s)
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.with_sys(true, |s| s.process(Pid::from_u32(shell)).and_then(|p| p.cwd()).map(|c| c.to_string_lossy().to_string()))
        }
    }

    /// This app's own CPU time so far, in milliseconds (for the self-test's idle check).
    pub fn own_cpu_ms(&self) -> u64 {
        let me = Pid::from_u32(std::process::id());
        let mut g = self.sys.lock().unwrap();
        let Some(sys) = g.0.as_mut() else { return 0 };
        sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[me]), false, ProcessRefreshKind::nothing().with_cpu());
        sys.process(me).map(|p| p.accumulated_cpu_time()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn names_agents_however_installed() {
        assert_eq!(agent_name(&v(&["node", "/home/a/.nvm/versions/node/v22/bin/claude"])), Some("Claude Code"));
        assert_eq!(agent_name(&v(&["C:\\Program Files\\nodejs\\node.exe", "C:\\Users\\a\\AppData\\Roaming\\npm\\node_modules\\@anthropic-ai\\claude-code\\cli.js"])), Some("Claude Code"));
        assert_eq!(agent_name(&v(&["C:\\Users\\a\\.local\\bin\\claude.exe", "--resume", "x"])), Some("Claude Code"));
        assert_eq!(agent_name(&v(&["node", "/usr/lib/node_modules/@openai/codex/bin/codex.js"])), Some("Codex"));
        assert_eq!(agent_name(&v(&["npm", "run", "dev"])), None);
    }
}
