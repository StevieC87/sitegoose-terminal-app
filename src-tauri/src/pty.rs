//! One tab's shell: started in a pseudo-terminal (ConPTY on Windows), its output streamed to the
//! page over a channel in batches, and the last of it kept so a reloaded page gets it back.
//! Each tab is its own process: if a program in one tab crashes, only that tab closes.

use crate::shells::{spawn_spec, Launch, Shell};
use crate::status::{HookFiles, Tracker};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};

/// output kept for a reloaded page
const KEEP: usize = 512 * 1024;
/// stop reading (the program waits) while the page is this far behind
const MAX_UNACKED: usize = 4 * 1024 * 1024;
/// markers a parent Claude Code session leaves behind; a tab is a fresh terminal, not its child
const INHERITED: [&str; 12] = [
    "CLAUDECODE", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_SESSION_ID", "CLAUDE_PID", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_EXECPATH", "CLAUDE_EFFORT", "AI_AGENT", "IMPECCABLE_SESSION_ID",
];

pub fn clock() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() + 1000.0
}

pub struct Tab {
    pub id: String,
    pub shell: Shell,
    pub pid: u32,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    channel: Mutex<Option<Channel<InvokeResponseBody>>>,
    pending: Mutex<Vec<u8>>,
    kept: Mutex<VecDeque<u8>>,
    /// bytes sent that the page hasn't confirmed yet (can dip below 0 after a reattach; read as 0)
    unacked: AtomicI64,
    pub exited: AtomicBool,
    pub tracker: Mutex<Tracker>,
    pub files: Mutex<HookFiles>,
    /// the folder the shell last reported itself (PowerShell, cmd, Git Bash, WSL)
    pub reported_cwd: Mutex<Option<String>>,
}

pub struct Spawn<'a> {
    pub id: String,
    pub shell: Shell,
    pub cwd: String,
    pub launch: Option<Launch>,
    pub cols: u16,
    pub rows: u16,
    pub status_dir: &'a std::path::Path,
    pub resume: Option<(String, String)>,
}

impl Tab {
    /// Start the shell. `on_exit` runs once, when it has ended and its output has been sent.
    pub fn spawn(s: Spawn, on_exit: impl FnOnce(String) + Send + 'static) -> Result<Arc<Tab>, String> {
        let pair = native_pty_system()
            .openpty(PtySize { rows: s.rows.max(2), cols: s.cols.max(10), pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("couldn't open a terminal: {e}"))?;
        let home = crate::paths::home().to_string_lossy().to_string();
        let cwd = if crate::shells::usable_dir(&s.cwd) || s.shell.id.starts_with("wsl:") { s.cwd.clone() } else { home.clone() };
        let spec = spawn_spec(&s.shell, s.launch.as_ref(), &cwd);
        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(&spec.args);
        if spec.use_cwd {
            cmd.cwd(if crate::shells::usable_dir(&cwd) { &cwd } else { &home });
        }
        for k in INHERITED {
            cmd.env_remove(k);
        }
        cmd.env("SITEGOOSE_TAB_ID", &s.id);
        cmd.env("SITEGOOSE_TAB_DIR", s.status_dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "SiteGoose-Terminal");
        // sitegoose-key, for you and the AI tools in this tab
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) {
            let old = std::env::var_os("PATH").unwrap_or_default();
            let dirs: Vec<_> = std::env::split_paths(&old).filter(|d| *d != dir).chain([dir.clone()]).collect();
            if let Ok(p) = std::env::join_paths(dirs) {
                cmd.env("PATH", p);
            }
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("couldn't start {}: {e}", spec.program.display()))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let killer = child.clone_killer();
        let mut files = HookFiles::new(s.status_dir, &s.id);
        files.resume = s.resume;
        let tab = Arc::new(Tab {
            id: s.id,
            shell: s.shell,
            pid,
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(writer),
            killer: Mutex::new(killer),
            channel: Mutex::new(None),
            pending: Mutex::new(Vec::new()),
            kept: Mutex::new(VecDeque::new()),
            unacked: AtomicI64::new(0),
            exited: AtomicBool::new(false),
            tracker: Mutex::new(Tracker::default()),
            files: Mutex::new(files),
            reported_cwd: Mutex::new(None),
        });
        let done = Arc::new(AtomicBool::new(false));
        // reader: output into the batch and the kept tail
        {
            let tab = tab.clone();
            let done = done.clone();
            std::thread::spawn(move || tab.read_loop(reader, done));
        }
        // waiter: when the shell ends, close the terminal (ConPTY only ends the reader then)
        {
            let tab = tab.clone();
            std::thread::spawn(move || {
                let _ = child.wait();
                std::thread::sleep(Duration::from_millis(150)); // let the last output through
                tab.master.lock().unwrap().take();
                tab.exited.store(true, Ordering::SeqCst);
            });
        }
        // sender: one message per ~8 ms instead of one per read; ends with the output, or 2 s after
        // the shell did (a background job can keep the terminal open)
        {
            let tab = tab.clone();
            std::thread::spawn(move || {
                let mut exited_at: Option<Instant> = None;
                loop {
                    std::thread::sleep(Duration::from_millis(8));
                    tab.flush();
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    if tab.exited.load(Ordering::SeqCst) && exited_at.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                        break;
                    }
                }
                tab.flush();
                on_exit(tab.id.clone());
            });
        }
        Ok(tab)
    }

    fn read_loop(&self, mut reader: Box<dyn Read + Send>, done: Arc<AtomicBool>) {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            // the page is behind: let the program wait instead of piling up output
            while self.unacked.load(Ordering::SeqCst) > MAX_UNACKED as i64 && self.channel.lock().unwrap().is_some() && !self.exited.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    self.tracker.lock().unwrap().on_output(clock());
                    self.pending.lock().unwrap().extend_from_slice(&buf[..n]);
                    let mut kept = self.kept.lock().unwrap();
                    kept.extend(&buf[..n]);
                    let over = kept.len().saturating_sub(KEEP);
                    kept.drain(..over);
                }
            }
        }
        done.store(true, Ordering::SeqCst);
    }

    fn flush(&self) {
        let data = std::mem::take(&mut *self.pending.lock().unwrap());
        if data.is_empty() {
            return;
        }
        let mut ch = self.channel.lock().unwrap();
        if let Some(c) = ch.as_ref() {
            self.unacked.fetch_add(data.len() as i64, Ordering::SeqCst);
            if c.send(InvokeResponseBody::Raw(data)).is_err() {
                *ch = None; // the page went away (reload); the kept tail has it for later
                self.unacked.store(0, Ordering::SeqCst);
            }
        }
    }

    /// Point the output at a (new) page; returns what was kept, for it to show first.
    pub fn attach(&self, ch: Channel<InvokeResponseBody>) -> Vec<u8> {
        let mut cur = self.channel.lock().unwrap();
        self.pending.lock().unwrap().clear();
        self.unacked.store(0, Ordering::SeqCst);
        *cur = Some(ch);
        self.kept.lock().unwrap().iter().copied().collect()
    }

    /// The kept output as text (the self-test reads it).
    pub fn kept_text(&self) -> String {
        String::from_utf8_lossy(&self.kept.lock().unwrap().iter().copied().collect::<Vec<u8>>()).to_string()
    }

    pub fn ack(&self, n: usize) {
        self.unacked.fetch_sub(n as i64, Ordering::SeqCst);
    }

    pub fn write(&self, data: &[u8]) -> Result<(), String> {
        self.tracker.lock().unwrap().on_input(clock(), data);
        let mut w = self.writer.lock().unwrap();
        w.write_all(data).and_then(|_| w.flush()).map_err(|e| e.to_string())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if let Some(m) = self.master.lock().unwrap().as_ref() {
            let _ = m.resize(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 });
        }
    }

    /// The terminal's foreground process group (Linux / macOS).
    pub fn pgrp(&self) -> Option<u32> {
        #[cfg(unix)]
        {
            self.master.lock().unwrap().as_ref().and_then(|m| m.process_group_leader()).map(|p| p as u32)
        }
        #[cfg(not(unix))]
        None
    }

    pub fn kill(&self) {
        self.files.lock().unwrap().clear_files();
        let _ = self.killer.lock().unwrap().kill();
        #[cfg(unix)]
        if self.pid > 0 {
            unsafe { libc::kill(self.pid as i32, libc::SIGHUP) };
        }
    }
}
