//! A tab's status: what its hook files say, or, for any other program, what its output shows
//! (moving = working, quiet = done). The rules are the old app's (`Tab.detect` / `Tab.poll`),
//! kept here in Rust so they run on time even while the window is minimised.

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const STATUSES: [&str; 5] = ["working", "waiting", "done", "failed", "stuck"];
/// the hook says working, but nothing has changed on screen for this long: Claude's spinner
/// redraws every second while it's alive, so that much silence means it has hung
pub const STUCK_S: f64 = 300.0;

/// The output-watching half: works for any program.
#[derive(Default, Debug)]
pub struct Tracker {
    pub gen: Option<&'static str>,
    busy_since: Option<f64>,
    pub worked: f64,
    pub status: Option<&'static str>,
    pub last_in: f64,
    pub last_out: f64,
}

impl Tracker {
    /// Something you typed (or pasted) went to the program.
    pub fn on_input(&mut self, now: f64, data: &[u8]) {
        // full-screen tools ask for focus and mouse reports, which reach us as "input" too: leaving
        // the pane, coming back or scrolling to read isn't typing, and must not wipe an unseen "done"
        if is_terminal_report(data) {
            return;
        }
        self.last_in = now;
        if self.gen == Some("done") {
            self.gen = None; // you've typed since; the green "done" has been seen
        }
    }

    pub fn on_output(&mut self, now: f64) {
        if now - self.last_in > 0.7 {
            self.last_out = now; // ignore the echo of your own typing
        }
    }

    /// busy while a program's output keeps moving, done when it stops. `fg` asks whether a program
    /// (not the bare shell) is running; it's only called when the answer matters, since on Windows
    /// it means looking through the process list.
    pub fn detect(&mut self, now: f64, fg: &mut dyn FnMut() -> bool) {
        let active = now - self.last_out < 1.5;
        let fg = if active || self.gen == Some("working") { fg() } else { false };
        if fg && active {
            let since = *self.busy_since.get_or_insert(now);
            if now - since >= 1.0 {
                self.gen = Some("working"); // short bursts (ls, a redraw) don't count
            }
        } else {
            if self.gen == Some("working") {
                let worked = now - self.busy_since.unwrap_or(now);
                self.gen = if fg || worked >= 3.0 { Some("done") } else { None };
                self.worked = worked;
            }
            self.busy_since = None;
        }
    }

    /// Codex's one-off "finished" event
    pub fn turn_done(&mut self) {
        self.gen = Some("done");
        self.busy_since = None;
        self.worked = 99.0;
    }

    /// One poll. Returns (new status, whether to ping) when the status changed.
    pub fn poll(&mut self, now: f64, hooked: Option<&'static str>, fg: &mut dyn FnMut() -> bool) -> Option<(Option<&'static str>, bool)> {
        self.detect(now, fg);
        if hooked.is_some() {
            self.gen = None; // a full hook (Claude) owns the status; drop detection meanwhile
        }
        let mut status = hooked.or(self.gen);
        if hooked == Some("working") && now - self.last_out.max(self.last_in) > STUCK_S {
            status = Some("stuck"); // back to "working" as soon as anything shows again
        }
        if status == self.status {
            return None;
        }
        self.status = status;
        // detected "done" only pings after real work, not after every short command
        let ping = matches!(status, Some("waiting" | "failed" | "stuck")) || (status == Some("done") && (hooked == Some("done") || self.worked >= 5.0));
        self.worked = 0.0;
        Some((status, ping))
    }
}

/// What the terminal sends a program on its own: focus in / out, and mouse clicks and wheel
/// (SGR or X10). True only if `data` is made of nothing else.
pub fn is_terminal_report(data: &[u8]) -> bool {
    let mut i = 0;
    if data.is_empty() {
        return false;
    }
    while i < data.len() {
        if data.len() - i < 3 || data[i] != 0x1b || data[i + 1] != b'[' {
            return false;
        }
        match data[i + 2] {
            b'I' | b'O' => i += 3,
            b'<' => {
                let mut j = i + 3;
                while j < data.len() && (data[j].is_ascii_digit() || data[j] == b';') {
                    j += 1;
                }
                if j >= data.len() || !matches!(data[j], b'M' | b'm') {
                    return false;
                }
                i = j + 1;
            }
            b'M' if data.len() - i >= 6 => i += 6,
            _ => return false,
        }
    }
    true
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn read_small(p: &Path, max: usize) -> Option<String> {
    use std::io::Read;
    let mut s = String::new();
    std::fs::File::open(p).ok()?.take(max as u64).read_to_string(&mut s).ok()?;
    Some(s.trim().to_string())
}

fn secs(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// What the hook files say about a tab, read only when they change.
#[derive(Default, Debug)]
pub struct HookFiles {
    base: PathBuf,
    status_mtime: Option<SystemTime>,
    pub file_status: Option<String>,
    pub error_kind: Option<String>,
    prompt_mtime: Option<SystemTime>,
    pub prompt: Option<String>,
    pub prompt_time: f64,
    /// (session id, log file, its mtime)
    usage_src: Option<(String, PathBuf, Option<SystemTime>)>,
    pub usage: Option<String>,
    /// the session this tab was reopened with: stands in until the hook reports one
    pub resume: Option<(String, String)>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Wait {
    pub kind: String,
    pub stamp: f64,
}

impl HookFiles {
    pub fn new(dir: &Path, id: &str) -> Self {
        HookFiles { base: dir.join(id), ..Default::default() }
    }

    pub fn sib(&self, suffix: &str) -> PathBuf {
        PathBuf::from(format!("{}{suffix}", self.base.display()))
    }

    /// The status a hook wrote (None if there is none). `turn_done` is called for Codex's one-off event.
    pub fn read_status(&mut self, turn_done: &mut dyn FnMut()) -> Option<&'static str> {
        match mtime(&self.base) {
            Some(m) => {
                if Some(m) != self.status_mtime {
                    self.status_mtime = Some(m);
                    self.file_status = read_small(&self.base, 32).filter(|s| !s.is_empty());
                    if self.file_status.as_deref() == Some("turn-done") {
                        turn_done();
                    }
                    if self.file_status.as_deref() == Some("failed") {
                        self.error_kind = read_small(&self.sib(".error"), 40).filter(|s| !s.is_empty());
                    }
                }
            }
            None => {
                if self.status_mtime.is_some() {
                    self.resume = None; // the session ended (the hook cleared it)
                }
                self.file_status = None;
                self.status_mtime = None;
            }
        }
        STATUSES.iter().find(|s| Some(**s) == self.file_status.as_deref()).copied()
    }

    /// Your last request, as saved by the hook. True if it changed.
    pub fn read_prompt(&mut self) -> bool {
        let p = self.sib(".prompt");
        let Some(m) = mtime(&p) else { return false };
        if Some(m) == self.prompt_mtime {
            return false;
        }
        self.prompt_mtime = Some(m);
        match read_small(&p, 400).filter(|s| !s.is_empty()) {
            Some(t) => {
                self.prompt = Some(crate::secrets::redact(&t, &[]).0); // it's shown, and saved in session.json
                self.prompt_time = secs(m);
                true
            }
            None => false,
        }
    }

    /// "claude" or "codex": which tool recorded the session
    pub fn agent(&self) -> String {
        match read_small(&self.sib(".agent"), 20).as_deref() {
            Some("codex") => "codex".into(),
            Some(_) => "claude".into(),
            None => self.resume.as_ref().map(|r| r.0.clone()).unwrap_or_else(|| "claude".into()),
        }
    }

    /// The Claude Code / Codex session running in this tab, as recorded by the hook
    pub fn session_id(&self) -> Option<String> {
        match read_small(&self.sib(".session"), 100) {
            Some(s) if crate::paths::valid_session_id(&s) => Some(s),
            Some(_) => None,
            None => self.resume.as_ref().map(|r| r.1.clone()),
        }
    }

    /// Why Claude is waiting ("permission_prompt" or "elicitation_dialog") and when it said so
    pub fn wait(&self) -> Option<Wait> {
        let p = self.sib(".wait");
        let m = mtime(&p)?;
        Some(Wait { kind: read_small(&p, 40)?, stamp: secs(m) })
    }

    /// How full the session's context is, from the tool's own log. True if it changed.
    pub fn read_usage(&mut self, home: &Path) -> bool {
        let old = self.usage.clone();
        let Some(sid) = self.session_id() else {
            self.usage = None;
            return old.is_some();
        };
        let codex = self.agent() == "codex";
        let path = match &self.usage_src {
            Some((s, p, _)) if *s == sid => p.clone(),
            _ => {
                self.usage = None; // a new session: don't show the last one's number meanwhile
                match find_log(home, &sid, codex) {
                    Some(p) => p,
                    None => return self.usage != old, // not written yet; look again next time
                }
            }
        };
        let m = mtime(&path);
        if matches!(&self.usage_src, Some((s, p, mm)) if *s == sid && *p == path && *mm == m) {
            return false;
        }
        self.usage_src = Some((sid, path.clone(), m));
        if let Some(u) = usage_from_log(&path, codex) {
            self.usage = Some(u);
        }
        self.usage != old
    }

    pub fn clear_files(&self) {
        let _ = std::fs::remove_file(&self.base);
        for s in crate::hook::SUFFIXES.into_iter().chain(crate::hook::GUARD_SUFFIXES) {
            let _ = std::fs::remove_file(self.sib(s));
        }
    }
}

/// Claude: ~/.claude/projects/*/<sid>.jsonl · Codex: ~/.codex/sessions/<y>/<m>/<d>/rollout-*-<sid>.jsonl
fn find_log(home: &Path, sid: &str, codex: bool) -> Option<PathBuf> {
    let dirs = |p: PathBuf| -> Vec<PathBuf> { std::fs::read_dir(p).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default() };
    if codex {
        let tail = format!("-{sid}.jsonl");
        for y in dirs(home.join(".codex").join("sessions")) {
            for m in dirs(y) {
                for d in dirs(m) {
                    if let Ok(rd) = std::fs::read_dir(&d) {
                        for e in rd.flatten() {
                            let n = e.file_name().to_string_lossy().to_string();
                            if n.starts_with("rollout-") && n.ends_with(&tail) {
                                return Some(e.path());
                            }
                        }
                    }
                }
            }
        }
        None
    } else {
        dirs(home.join(".claude").join("projects")).into_iter().map(|d| d.join(format!("{sid}.jsonl"))).find(|p| p.is_file())
    }
}

/// "110k context" (Claude) or "45% context" (Codex), from the newest lines of the log
pub fn usage_from_log(path: &Path, codex: bool) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.saturating_sub(256 * 1024))).ok()?; // the newest lines are enough
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines().rev() {
        let Ok(d) = serde_json::from_str::<Value>(line) else { continue };
        if codex {
            if d["payload"]["type"] == "token_count" {
                let info = &d["payload"]["info"];
                let (Some(win), Some(used)) = (info["model_context_window"].as_f64(), info["last_token_usage"]["total_tokens"].as_f64()) else { continue };
                if win > 0.0 {
                    return Some(format!("{}% context", ((used / win) * 100.0).round().min(100.0) as i64));
                }
            }
        } else if d["type"] == "assistant" && d["isSidechain"] != true {
            let u = &d["message"]["usage"];
            let Some(input) = u["input_tokens"].as_f64() else { continue };
            let n = input + u["cache_read_input_tokens"].as_f64().unwrap_or(0.0) + u["cache_creation_input_tokens"].as_f64().unwrap_or(0.0);
            return Some(if n >= 1e6 { format!("{:.1}M context", n / 1e6) } else { format!("{}k context", (n / 1000.0).round() as i64) });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes() -> impl FnMut() -> bool {
        || true
    }

    #[test]
    fn detects_work_then_done_and_pings_after_real_work() {
        let mut t = Tracker::default();
        let mut fg = yes();
        // output moving for 6 s with a program in front
        let mut now = 100.0;
        while now < 106.0 {
            t.on_output(now);
            let r = t.poll(now, None, &mut fg);
            if now >= 101.0 && now < 101.4 {
                assert_eq!(r, Some((Some("working"), false)));
            }
            now += 0.4;
        }
        // quiet: done, and it pings (worked >= 5 s)
        let mut r = None;
        while now < 109.0 {
            r = r.or(t.poll(now, None, &mut fg));
            now += 0.4;
        }
        assert_eq!(r, Some((Some("done"), true)));
        // typing clears the green done
        t.on_input(now, b"x");
        assert_eq!(t.poll(now, None, &mut fg), Some((None, false)));
    }

    #[test]
    fn short_bursts_and_bare_shell_dont_count() {
        let mut t = Tracker::default();
        let mut fg = || false; // bare prompt
        for i in 0..20 {
            let now = 10.0 + i as f64 * 0.4;
            t.on_output(now);
            assert_eq!(t.poll(now, None, &mut fg), None);
        }
        let mut t = Tracker::default();
        let mut fg = yes();
        t.on_output(10.0);
        assert_eq!(t.poll(10.0, None, &mut fg), None);
        assert_eq!(t.poll(10.4, None, &mut fg), None); // 0.4 s burst: not working
    }

    #[test]
    fn echo_and_reports_ignored() {
        let mut t = Tracker::default();
        t.on_input(10.0, b"a");
        t.on_output(10.2); // the echo
        assert_eq!(t.last_out, 0.0);
        t.gen = Some("done");
        t.on_input(20.0, b"\x1b[I");
        t.on_input(20.0, b"\x1b[<64;10;5M\x1b[<65;10;5M");
        assert_eq!(t.gen, Some("done"));
        assert!(is_terminal_report(b"\x1b[M ab"));
        assert!(!is_terminal_report(b"\x1b[A"));
        assert!(!is_terminal_report(b"y"));
    }

    #[test]
    fn hooked_status_and_stuck() {
        let mut t = Tracker::default();
        let mut fg = yes();
        t.on_output(0.0);
        assert_eq!(t.poll(1.0, Some("working"), &mut fg), Some((Some("working"), false)));
        assert_eq!(t.poll(302.0, Some("working"), &mut fg), Some((Some("stuck"), true)));
        t.on_output(303.0);
        assert_eq!(t.poll(303.0, Some("working"), &mut fg), Some((Some("working"), false)));
        assert_eq!(t.poll(304.0, Some("waiting"), &mut fg), Some((Some("waiting"), true)));
        assert_eq!(t.poll(305.0, Some("done"), &mut fg), Some((Some("done"), true)));
        t.turn_done();
        assert_eq!(t.gen, Some("done"));
    }

    #[test]
    fn hook_files_and_usage() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let sid = "0b7c6f2e-1234-4abc-9def-001122334455";
        crate::hook::write(d.path(), "t1", "failed", &format!(r#"{{"error":"overloaded","session_id":"{sid}"}}"#), None).unwrap();
        let mut h = HookFiles::new(d.path(), "t1");
        let mut called = false;
        assert_eq!(h.read_status(&mut || called = true), Some("failed"));
        assert_eq!(h.error_kind.as_deref(), Some("overloaded"));
        assert!(!called);
        assert_eq!(h.session_id().as_deref(), Some(sid));
        let proj = home.join(".claude/projects/-x");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join(format!("{sid}.jsonl")), concat!(
            r#"{"type":"assistant","message":{"usage":{"input_tokens":5,"cache_read_input_tokens":100000,"cache_creation_input_tokens":9500}}}"#, "\n",
            r#"{"type":"assistant","isSidechain":true,"message":{"usage":{"input_tokens":1}}}"#, "\n",
            "not json\n")).unwrap();
        assert!(h.read_usage(&home));
        assert_eq!(h.usage.as_deref(), Some("110k context"));
        assert!(!h.read_usage(&home));
        h.clear_files();
        assert_eq!(h.read_status(&mut || {}), None);
    }

    #[test]
    fn codex_usage() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("r.jsonl");
        std::fs::write(&f, r#"{"payload":{"type":"token_count","info":{"model_context_window":200000,"last_token_usage":{"total_tokens":90000}}}}"#).unwrap();
        assert_eq!(usage_from_log(&f, true).as_deref(), Some("45% context"));
    }
}
