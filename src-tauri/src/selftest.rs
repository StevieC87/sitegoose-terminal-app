//! `sitegoose-terminal --self-test`: checks the parts that differ between systems, with no window,
//! and exits 0 if they all work. Runs on real Windows, Linux and macOS machines in CI. Everything
//! happens in temporary folders; your own home, settings and status folder are never touched.

use crate::procs::Procs;
use crate::pty::{Spawn, Tab};
use crate::shells::{self, Shell};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Run {
    failed: u32,
}

impl Run {
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        if ok {
            println!("PASS  {name}");
        } else {
            self.failed += 1;
            println!("FAIL  {name}: {detail}");
        }
    }
}

fn wait_for(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    f()
}

fn start(sh: &Shell, cwd: &Path, dir: &Path) -> Result<Arc<Tab>, String> {
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    Tab::spawn(Spawn { id, shell: sh.clone(), cwd: cwd.to_string_lossy().into(), launch: None, cols: 120, rows: 30, status_dir: dir, resume: None }, |_| {})
}

/// The words each shell needs for the checks: (print a marker, a program that runs ~3 s printing,
/// change folder). The marker is built at run time so the echoed command never matches it.
fn words(id: &str, dir: &str) -> (String, String, String) {
    match id {
        "pwsh" | "powershell" => ("echo ('SGT_' + 42)\r".into(), "ping -n 8 127.0.0.1\r".into(), format!("cd '{}'\r", dir.replace('\'', "''"))),
        "cmd" => ("echo SGT_^42\r".into(), "ping -n 8 127.0.0.1\r".into(), format!("cd /d \"{dir}\"\r")),
        _ => ("echo SGT_$((40+2))\r".into(), "sh -c 'for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo tick $i; sleep 0.5; done'\r".into(), format!("cd '{}'\r", dir.replace('\'', r"'\''"))),
    }
}

/// The folder a shell last reported in its output: OSC 9;9 from PowerShell and cmd, OSC 7 from
/// bash (Git Bash's /c/Users/… comes back as C:/Users/…). The page reads them the same way.
pub fn reported_dir(out: &str) -> Option<String> {
    let mut last: Option<(usize, String)> = None;
    for (i, _) in out.match_indices("\x1b]9;9;") {
        let rest = &out[i + 6..];
        if let Some(end) = rest.find(['\x1b', '\x07']) {
            last = Some((i, rest[..end].trim_matches('"').to_string()));
        }
    }
    for (i, _) in out.match_indices("\x1b]7;file://") {
        let rest = &out[i + 11..];
        let (Some(end), Some(slash)) = (rest.find(['\x1b', '\x07']), rest.find('/')) else { continue };
        if slash < end && last.as_ref().is_none_or(|(j, _)| i > *j) {
            let p = &rest[slash..end];
            let b = p.as_bytes();
            let p = if cfg!(windows) && b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b'/' { format!("{}:{}", b[1] as char, &p[2..]) } else { p.to_string() };
            last = Some((i, p));
        }
    }
    last.map(|l| l.1)
}

fn check_shell(r: &mut Run, procs: &Procs, sh: &Shell, base: &Path, dir: &Path) {
    let tag = format!("[{}]", sh.id);
    let tab = match start(sh, base, dir) {
        Ok(t) => t,
        Err(e) => return r.check(&format!("{tag} shell starts"), false, &e),
    };
    r.check(&format!("{tag} shell starts"), tab.pid > 0, "no process id");
    let sub = base.join("sgt cwd");
    let _ = std::fs::create_dir_all(&sub);
    let sub_s = sub.canonicalize().unwrap_or(sub.clone()).to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let (marker, busy, cd) = words(&sh.id, &sub_s);
    std::thread::sleep(Duration::from_millis(800)); // let the shell draw its first prompt
    let _ = tab.write(marker.as_bytes());
    let ok = wait_for(Duration::from_secs(20), || tab.kept_text().contains("SGT_42"));
    r.check(&format!("{tag} runs a command and shows its output"), ok, &format!("output so far: {:?}", tail(&tab.kept_text())));

    // what's running: nothing at the prompt, the program while it runs (~6 s, past the 3 s that counts as real work)
    r.check(&format!("{tag} bare prompt counts as nothing running"), procs.running(tab.pid, tab.pgrp()).is_none(), &format!("{:?}", procs.running(tab.pid, tab.pgrp())));
    let _ = tab.write(busy.as_bytes());
    let mut seen = None;
    let ok = wait_for(Duration::from_secs(4), || {
        seen = procs.running(tab.pid, tab.pgrp());
        seen.is_some()
    });
    r.check(&format!("{tag} sees the running program ({})", seen.as_deref().unwrap_or("-")), ok, "never saw it");
    // and the status rules on real output: working while it prints, done after
    let mut statuses = vec![];
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(12) {
        std::thread::sleep(Duration::from_millis(400));
        let (pid, pgrp) = (tab.pid, tab.pgrp());
        let mut fg = || procs.running(pid, pgrp).is_some();
        if let Some((s, _)) = tab.tracker.lock().unwrap().poll(crate::pty::clock(), None, &mut fg) {
            statuses.push(s.unwrap_or("none"));
        }
        if statuses.contains(&"done") {
            break;
        }
    }
    r.check(&format!("{tag} status goes working, then done"), statuses.starts_with(&["working", "done"]), &format!("{statuses:?}"));
    let ok = wait_for(Duration::from_secs(4), || procs.running(tab.pid, tab.pgrp()).is_none());
    r.check(&format!("{tag} nothing running once it ends"), ok, "still running");

    // folder: the shell reports it (PowerShell, cmd), or the system knows it (Linux, macOS)
    let _ = tab.write(cd.as_bytes());
    let mut got = None;
    let ok = wait_for(Duration::from_secs(8), || {
        got = reported_dir(&tab.kept_text()).or_else(|| procs.cwd(tab.pid));
        got.as_deref().is_some_and(|g| same_dir(g, &sub_s))
    });
    r.check(&format!("{tag} knows the folder after cd"), ok, &format!("got {got:?}, wanted {sub_s}"));
    tab.kill();
    let ok = wait_for(Duration::from_secs(5), || tab.exited.load(std::sync::atomic::Ordering::SeqCst));
    r.check(&format!("{tag} closes"), ok, "still running after kill");
}

fn same_dir(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim_end_matches(['/', '\\']).replace('\\', "/").to_lowercase();
    n(a) == n(b)
}

fn tail(s: &str) -> String {
    s.chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect()
}

fn check_hook(r: &mut Run, dir: &Path) {
    let exe = std::env::current_exe().unwrap();
    let run = |status: &str, input: &str| {
        use std::io::Write;
        let mut c = std::process::Command::new(&exe)
            .args(["--hook", status])
            .env("SITEGOOSE_TAB_ID", "selftest1")
            .env("SITEGOOSE_TAB_DIR", dir)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let t0 = Instant::now();
        let ok = c.wait().map(|s| s.success()).unwrap_or(false);
        (ok, t0.elapsed())
    };
    let (ok, took) = run("working", r#"{"session_id":"0b7c6f2e-1234-4abc-9def-001122334455","hook_event_name":"UserPromptSubmit","prompt":"hello there"}"#);
    let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
    r.check("hook writes status, session and request", ok && read("selftest1") == "working" && read("selftest1.prompt") == "hello there" && read("selftest1.agent") == "claude", &format!("status {:?}", read("selftest1")));
    r.check(&format!("hook is quick ({} ms)", took.as_millis()), took < Duration::from_millis(1500), "slower than Claude's 3 s limit allows comfortably");
    let (ok, _) = run("waiting", r#"{"notification_type":"permission_prompt"}"#);
    r.check("hook writes why it waits", ok && read("selftest1.wait") == "permission_prompt", &read("selftest1.wait"));
    // outside SiteGoose Terminal it does nothing
    let out = std::process::Command::new(&exe).args(["--hook", "done"]).env_remove("SITEGOOSE_TAB_ID").stdin(std::process::Stdio::null()).status();
    r.check("hook does nothing outside the app", out.is_ok_and(|s| s.success()) && read("selftest1") == "waiting", "changed the status");
    let (ok, _) = run("clear", "{}");
    r.check("hook clears at session end", ok && !dir.join("selftest1").exists(), "files left");
}

fn check_connect(r: &mut Run, home: &Path) {
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::write(home.join(".claude/settings.json"), r#"{"model":"opus"}"#).unwrap();
    let targets = crate::connect::targets();
    let Some(t) = targets.first() else { return r.check("connect finds a place", false, "no targets") };
    let rep = crate::connect::connect(t, false, false);
    r.check("connect: Claude Code and Codex", rep.iter().take(3).all(|l| l.contains("connected")) && crate::connect::is_connected(t), &format!("{rep:?}"));
    let text = std::fs::read_to_string(home.join(".claude/settings.json")).unwrap_or_default();
    r.check("connect keeps your other settings", text.contains("\"model\": \"opus\""), &text);
    let rep = crate::connect::connect(t, true, false);
    r.check("disconnect", rep.iter().take(3).all(|l| l.contains("disconnected")) && !crate::connect::is_connected(t), &format!("{rep:?}"));
}

/// Secret Guard through the real program, started the way the hooks start it.
fn check_guard(r: &mut Run, dir: &Path, work: &Path) {
    use std::io::Write;
    let Some(helper) = crate::connect::own_helper().filter(|h| h.contains("sitegoose-key")) else { return r.check("sitegoose-key is next to the app", false, "not found") };
    let key = ["sk_live_", "4fKq82LmZx91TvBn", "Qw73Rs"].concat(); // made up, and in pieces so it isn't taken for a real one
    let _ = std::fs::write(work.join(".env"), format!("SHOP_KEY={key}\n"));
    let ask = |ev: serde_json::Value| {
        let mut c = std::process::Command::new(&helper).args(["--guard", "claude"]).env("SITEGOOSE_TAB_ID", "selftest2").env("SITEGOOSE_TAB_DIR", dir).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let _ = c.stdin.take().unwrap().write_all(ev.to_string().as_bytes());
        String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout).to_string()
    };
    let read = |p: &str| ask(serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Read", "tool_input": {"file_path": work.join(p)}, "cwd": work}));
    let out = read(".env");
    r.check("Secret Guard stops reading .env, and says the names in it", out.contains("deny") && out.contains("SHOP_KEY") && !out.contains(&key), &out);
    r.check("Secret Guard lets other files through", read("main.rs").is_empty(), &read("main.rs"));
    let out = ask(serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": if cfg!(windows) { "PowerShell" } else { "Bash" }, "tool_input": {"command": "cat .env"}, "cwd": work}));
    r.check("Secret Guard stops a command that prints .env", out.contains("deny"), &out);
    let out = ask(serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_response": {"stdout": format!("key {key} end")}, "cwd": work}));
    r.check("Secret Guard takes a key out of output", out.contains("hidden by Secret Guard") && !out.contains(&key), &out);
}

/// Eight idle tabs and the status loop, for 10 s: the app must stay close to idle.
fn check_idle_cpu(r: &mut Run, procs: &Procs, sh: &Shell, base: &Path, dir: &Path) {
    let tabs: Vec<Arc<Tab>> = (0..8).filter_map(|_| start(sh, base, dir).ok()).collect();
    std::thread::sleep(Duration::from_secs(3)); // shells settle
    let before = procs.own_cpu_ms();
    let t0 = Instant::now();
    let home = crate::paths::home();
    while t0.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(400));
        for t in &tabs {
            let mut files = t.files.lock().unwrap();
            let mut tracker = t.tracker.lock().unwrap();
            let hooked = files.read_status(&mut || tracker.turn_done());
            files.read_prompt();
            let (pid, pgrp) = (t.pid, t.pgrp());
            let mut fg = || procs.running(pid, pgrp).is_some();
            tracker.poll(crate::pty::clock(), hooked, &mut fg);
            files.read_usage(&home);
        }
    }
    let used = procs.own_cpu_ms().saturating_sub(before);
    let pct = used as f64 / t0.elapsed().as_millis() as f64 * 100.0;
    r.check(&format!("8 idle tabs use {pct:.1}% of one core"), tabs.len() == 8 && pct < 3.0, "over the 3% limit");
    for t in tabs {
        t.kill();
    }
}

pub fn run() -> i32 {
    println!("SiteGoose Terminal {} self-test on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    let base = std::env::temp_dir().join(format!("sgt-selftest-{}", std::process::id()));
    let (home, dir, work) = (base.join("home"), base.join("status"), base.join("work"));
    for d in [&home, &dir, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    // keep everything inside the temporary folder
    std::env::set_var("SGT_HOME", &home);
    std::env::set_var("SGT_STATUS_DIR", &dir);
    std::env::set_var("SGT_CONFIG_DIR", base.join("config"));
    let mut r = Run { failed: 0 };
    let procs = Procs::default();
    let all = shells::shells();
    println!("shells found: {}", all.iter().map(|s| s.label.as_str()).collect::<Vec<_>>().join(", "));
    // every shell we start with on this system (WSL needs a distro, which CI machines don't have)
    for sh in all.iter().filter(|s| !s.id.starts_with("wsl:")) {
        check_shell(&mut r, &procs, sh, &work, &dir);
    }
    check_hook(&mut r, &dir);
    check_connect(&mut r, &home);
    check_guard(&mut r, &dir, &work);
    check_idle_cpu(&mut r, &procs, &all[0], &work, &dir);
    let _ = std::fs::remove_dir_all(&base);
    println!("{}", if r.failed == 0 { "ALL PASSED".to_string() } else { format!("{} FAILED", r.failed) });
    i32::from(r.failed > 0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_reported_dir() {
        assert_eq!(super::reported_dir("x\x1b]9;9;C:\\Users\\a b\x1b\\PS C:\\> "), Some("C:\\Users\\a b".into()));
        assert_eq!(super::reported_dir("plain"), None);
        assert_eq!(super::reported_dir("\x1b]7;file://box/home/a b\x1b\\$ "), Some("/home/a b".into()));
    }
}
