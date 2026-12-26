//! Paths and git as the AI tool sees them. Secret Guard gets paths in the tool's own words: normal
//! ones, `C:\x` or Git Bash's `/c/x` on Windows, or a WSL distro's `/home/me/x` while the guard
//! itself runs as a Windows program. Inside, a path is always a string with forward slashes; only
//! `fs` turns it into one this system can open.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub type Env = Vec<(String, String)>;

pub struct Host {
    /// Windows-style paths (not in WSL, whose paths are Linux ones)
    pub windows: bool,
    /// names compared without case: Windows and macOS
    pub fold: bool,
    /// the distro whose tool called us, when we're a Windows program called from WSL
    pub wsl: Option<String>,
    pub home: String,
    pub env: Env,
}

impl Host {
    /// This system, with this process's own env variables.
    pub fn here() -> Host {
        let env: Env = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into(), v.to_string_lossy().into())).collect();
        let mut h = Host { windows: cfg!(windows), fold: cfg!(any(windows, target_os = "macos")), wsl: None, home: String::new(), env };
        h.home = h.norm(&crate::paths::home().to_string_lossy());
        h
    }

    /// A WSL distro, with the env variables its hook sent along.
    pub fn in_wsl(distro: &str, env: Env) -> Host {
        let home = env.iter().find(|(k, _)| k == "HOME").map(|(_, v)| v.clone()).unwrap_or_else(|| "/root".into());
        Host { windows: false, fold: false, wsl: Some(distro.into()), home, env }
    }

    pub fn var(&self, name: &str) -> Option<&str> {
        self.env.iter().find(|(k, _)| if self.windows { k.eq_ignore_ascii_case(name) } else { k == name }).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
    }

    fn is_abs(&self, p: &str) -> bool {
        p.starts_with('/') || self.windows && p.len() >= 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1] == b':'
    }

    /// Forward slashes, `/c/x` as `C:/x`, and no `.`, `..` or doubled slashes.
    pub fn norm(&self, p: &str) -> String {
        let mut p = p.to_string();
        if self.windows {
            p = p.replace('\\', "/");
            if let Some(rest) = p.strip_prefix("//?/") {
                p = rest.to_string();
            }
            let b = p.as_bytes();
            if b.len() >= 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 2 || b[2] == b'/') {
                p = format!("{}:/{}", (b[1] as char).to_ascii_uppercase(), p.get(3..).unwrap_or(""));
            }
        }
        let (root, rest) = if self.windows && p.starts_with("//") {
            ("//".to_string(), p[2..].to_string())
        } else if self.windows && self.is_abs(&p) && !p.starts_with('/') {
            (format!("{}:/", (p.as_bytes()[0] as char).to_ascii_uppercase()), p[2..].to_string())
        } else if p.starts_with('/') {
            ("/".to_string(), p.clone())
        } else {
            (String::new(), p.clone())
        };
        let mut out: Vec<&str> = vec![];
        for part in rest.split('/') {
            match part {
                "" | "." => {}
                ".." if out.last().is_some_and(|l| *l != "..") => {
                    out.pop();
                }
                ".." if !root.is_empty() => {}
                _ => out.push(part),
            }
        }
        let s = root + &out.join("/");
        if s.is_empty() { ".".into() } else { s }
    }

    /// `~`, `$HOME` and (on Windows) `%USERPROFILE%` / `$env:USERPROFILE` at the start, as your home folder.
    pub fn expand(&self, p: &str) -> String {
        for h in ["~", "$HOME", "${HOME}", "$env:USERPROFILE", "$env:HOME", "%USERPROFILE%"] {
            let hit = p.get(..h.len()).is_some_and(|s| s == h || self.windows && s.eq_ignore_ascii_case(h));
            if hit && (p.len() == h.len() || p[h.len()..].starts_with(['/', '\\'])) {
                return format!("{}{}", self.home, &p[h.len()..]);
            }
        }
        p.to_string()
    }

    pub fn join(&self, cwd: &str, p: &str) -> String {
        let p = self.expand(p);
        let slashed = if self.windows { p.replace('\\', "/") } else { p };
        if self.is_abs(&slashed) { self.norm(&slashed) } else { self.norm(&format!("{cwd}/{slashed}")) }
    }

    /// The path as this process can open it.
    pub fn fs(&self, p: &str) -> PathBuf {
        match &self.wsl {
            Some(d) => crate::shells::host_path(&format!("wsl:{d}"), p, None).map(PathBuf::from).unwrap_or_else(|| p.into()),
            None => p.into(),
        }
    }

    /// Where a path really leads, following links (WSL's links can't be followed from Windows).
    pub fn real(&self, p: &str) -> Option<String> {
        if self.wsl.is_some() {
            return None;
        }
        let real = |x: PathBuf| x.canonicalize().ok().map(|r| self.norm(&r.to_string_lossy()));
        real(p.into()).or_else(|| {
            let (dir, base) = p.rsplit_once('/')?;
            real(dir.into()).map(|d| self.norm(&format!("{d}/{base}")))
        })
    }

    pub fn read(&self, p: &str, max: u64) -> Option<String> {
        let mut b = vec![];
        std::fs::File::open(self.fs(p)).ok()?.take(max).read_to_end(&mut b).ok()?;
        Some(String::from_utf8_lossy(&b).into())
    }

    pub fn is_dir(&self, p: &str) -> bool {
        self.fs(p).is_dir()
    }

    pub fn exists(&self, p: &str) -> bool {
        self.fs(p).exists()
    }

    /// Run git in a folder. None if it isn't there, fails or takes too long, so that never looks like "nothing found".
    pub fn git(&self, cwd: &str, args: &[&str], input: Option<&str>, limit: Duration) -> Option<String> {
        let mut c = match &self.wsl {
            Some(d) => {
                let mut c = Command::new("wsl.exe");
                c.args(["-d", d, "--cd", cwd, "-e", "git"]);
                c
            }
            None => {
                let mut c = Command::new("git");
                c.current_dir(self.fs(cwd));
                c
            }
        };
        c.args(args).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(crate::shells::NO_WINDOW);
        }
        let mut child = c.spawn().ok()?;
        if let (Some(i), Some(mut w)) = (input, child.stdin.take()) {
            let i = i.to_string();
            std::thread::spawn(move || w.write_all(i.as_bytes()));
        }
        let mut out = child.stdout.take()?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = out.read_to_end(&mut b);
            let _ = tx.send(b);
        });
        let end = Instant::now() + limit;
        let got = rx.recv_timeout(limit).ok();
        if got.is_none() {
            let _ = child.kill();
        }
        let mut ok = false;
        loop {
            match child.try_wait() {
                Ok(Some(s)) => ok = s.success(),
                Ok(None) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                _ => {}
            }
            break;
        }
        got.filter(|_| ok).map(|b| String::from_utf8_lossy(&b).into())
    }
}

/// The last part of a path.
pub fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

#[cfg(test)]
pub fn windows_host() -> Host {
    Host { windows: true, fold: true, wsl: None, home: "C:/Users/me".into(), env: vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths() {
        let h = windows_host();
        assert_eq!(h.norm(r"c:\Users\me\..\x\.env"), "C:/Users/x/.env");
        assert_eq!(h.norm("/c/Users/me"), "C:/Users/me");
        assert_eq!(h.norm(r"\\?\C:\a"), "C:/a");
        assert_eq!(h.norm(r"\\server\share\a"), "//server/share/a");
        assert_eq!(h.join("C:/p", r".\src\.env"), "C:/p/src/.env");
        assert_eq!(h.join("C:/p", r"D:\x"), "D:/x");
        assert_eq!(h.join("C:/p", r"$env:UserProfile\.ssh\id_rsa"), "C:/Users/me/.ssh/id_rsa");
        assert_eq!(h.join("C:/p", "~/.aws/credentials"), "C:/Users/me/.aws/credentials");
    }

    #[test]
    fn wsl_paths() {
        let h = Host::in_wsl("Ubuntu", vec![("HOME".into(), "/home/me".into())]);
        assert_eq!(h.join("/home/me/p", "../.env"), "/home/me/.env");
        assert_eq!(h.fs("/home/me/.env").to_string_lossy(), r"\\wsl.localhost\Ubuntu\home\me\.env");
        assert_eq!(h.join("/x", "$HOME/.ssh"), "/home/me/.ssh");
    }
}
