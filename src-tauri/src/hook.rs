//! `sitegoose-terminal --hook <status> [codex-event-json]`: what Claude Code and Codex run to tell
//! the app a tab's state. The same job as the old app's `sitegoose-hook.sh`, without sh or python,
//! so it works on Windows too. It does nothing outside SiteGoose Terminal (no tab id set).
//!
//! Files written next to each other in the status folder, all named after the tab id:
//! `<id>` the status, `.error` why a turn failed, `.wait` why it waits, `.session` + `.agent`
//! the Claude / Codex session (for branching and resuming), `.prompt` your last request.

use crate::paths::{valid_session_id, valid_tab_id, write_atomic};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SUFFIXES: [&str; 6] = [".session", ".prompt", ".error", ".agent", ".wait", ".prompt.tmp"];

/// Secret Guard's files for a tab: they stay when a session ends, and go with the tab
pub const GUARD_SUFFIXES: [&str; 3] = [".hidden", ".allowed", ".asked"];

/// Run as a hook; returns the exit code (always 0: a hook must never get in the agent's way).
pub fn run(args: &[String]) -> i32 {
    let (Some(id), Some(dir)) = (std::env::var("SITEGOOSE_TAB_ID").ok(), std::env::var_os("SITEGOOSE_TAB_DIR")) else {
        return 0;
    };
    if !valid_tab_id(&id) {
        return 0;
    }
    let status = args.first().map(String::as_str).unwrap_or("");
    let codex = args.get(1).map(String::as_str);
    // Codex passes its event as an argument; Claude pipes JSON on stdin
    let input = if codex.is_some() { String::new() } else { read_stdin(Duration::from_millis(1500)) };
    let _ = write(Path::new(&dir), &id, status, &input, codex);
    0
}

/// Read the hook JSON from stdin, giving up after `limit` if nothing ever comes (some callers
/// leave stdin attached to a terminal instead of closing it).
fn read_stdin(limit: Duration) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::stdin().take(4 << 20).read_to_string(&mut s);
        let _ = tx.send(s);
    });
    rx.recv_timeout(limit).unwrap_or_default()
}

fn field<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).filter(|s| !s.is_empty())
}

fn one_line(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

fn lower_word(s: &str) -> Option<String> {
    let w: String = s.chars().take(40).collect();
    (!w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).then_some(w)
}

/// Write the files for one hook call. Split out from `run` so tests can call it directly.
pub fn write(dir: &Path, id: &str, status: &str, input: &str, codex: Option<&str>) -> std::io::Result<()> {
    let base = dir.join(id);
    let sib = |suffix: &str| -> PathBuf { PathBuf::from(format!("{}{}", base.display(), suffix)) };
    if status == "clear" {
        let _ = std::fs::remove_file(&base);
        for s in SUFFIXES {
            let _ = std::fs::remove_file(sib(s));
        }
        return Ok(());
    }
    let ev: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    // an API error ended the turn (StopFailure): its kind (rate_limit, server_error…) for the pop-up,
    // written before the status so the app finds it when it sees "failed"
    if status == "failed" {
        let kind = field(&ev, &["error"]).and_then(lower_word).unwrap_or_else(|| "unknown".into());
        write_atomic(&sib(".error"), kind.as_bytes())?;
    }
    // why it waits (permission_prompt or elicitation_dialog): only a permission prompt gets Approve
    if status == "waiting" {
        let kind = field(&ev, &["notification_type"]).and_then(lower_word).unwrap_or_else(|| "unknown".into());
        write_atomic(&sib(".wait"), kind.as_bytes())?;
    }
    if !status.is_empty() && status.len() <= 32 && status.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
        write_atomic(&base, status.as_bytes())?;
    }
    // the Claude session id, so the tab can be branched and resumed
    if let Some(sid) = field(&ev, &["session_id"]).filter(|s| valid_session_id(s)) {
        write_atomic(&sib(".session"), sid.as_bytes())?;
        write_atomic(&sib(".agent"), b"claude")?;
    }
    // your last request, for the tab's one-line recap; not Claude's own wake-ups when a background
    // shell or agent finishes, which come in as prompts too
    if field(&ev, &["hook_event_name"]) == Some("UserPromptSubmit") {
        let p = one_line(field(&ev, &["prompt"]).unwrap_or(""), 300);
        if !p.is_empty() && !p.starts_with("<task-notification") && !p.starts_with("<agent-message") {
            write_atomic(&sib(".prompt"), p.as_bytes())?;
        }
    }
    // Codex: its event as an argument, with the session (for branching) and your last request
    if let Some(raw) = codex {
        let e: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        if let Some(sid) = field(&e, &["thread-id", "thread_id", "session_id"]).filter(|s| valid_session_id(s)) {
            write_atomic(&sib(".session"), sid.as_bytes())?;
            write_atomic(&sib(".agent"), b"codex")?;
        }
        let msgs = e.get("input-messages").or_else(|| e.get("input_messages")).and_then(Value::as_array);
        if let Some(last) = msgs.and_then(|m| m.last()) {
            let text = last.as_str().map(str::to_owned).unwrap_or_else(|| last.to_string());
            let p = one_line(&text, 300);
            if !p.is_empty() {
                write_atomic(&sib(".prompt"), p.as_bytes())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(dir: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(name)).ok()
    }

    #[test]
    fn claude_prompt_and_session() {
        let d = tempfile::tempdir().unwrap();
        let ev = r#"{"session_id":"0b7c6f2e-1234-4abc-9def-001122334455","hook_event_name":"UserPromptSubmit","prompt":"fix   the\nbug"}"#;
        write(d.path(), "t1", "working", ev, None).unwrap();
        assert_eq!(read(d.path(), "t1").as_deref(), Some("working"));
        assert_eq!(read(d.path(), "t1.session").as_deref(), Some("0b7c6f2e-1234-4abc-9def-001122334455"));
        assert_eq!(read(d.path(), "t1.agent").as_deref(), Some("claude"));
        assert_eq!(read(d.path(), "t1.prompt").as_deref(), Some("fix the bug"));
    }

    #[test]
    fn background_wakeups_are_not_your_request() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "t1", "working", r#"{"hook_event_name":"UserPromptSubmit","prompt":"mine"}"#, None).unwrap();
        write(d.path(), "t1", "working", r#"{"hook_event_name":"UserPromptSubmit","prompt":"<task-notification> shell 3 done"}"#, None).unwrap();
        assert_eq!(read(d.path(), "t1.prompt").as_deref(), Some("mine"));
    }

    #[test]
    fn failed_and_waiting_kinds() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "t1", "failed", r#"{"error":"rate_limit"}"#, None).unwrap();
        assert_eq!(read(d.path(), "t1.error").as_deref(), Some("rate_limit"));
        write(d.path(), "t1", "failed", r#"{"error":"Bad Thing!"}"#, None).unwrap();
        assert_eq!(read(d.path(), "t1.error").as_deref(), Some("unknown"));
        write(d.path(), "t1", "waiting", r#"{"notification_type":"permission_prompt"}"#, None).unwrap();
        assert_eq!(read(d.path(), "t1.wait").as_deref(), Some("permission_prompt"));
        assert_eq!(read(d.path(), "t1").as_deref(), Some("waiting"));
    }

    #[test]
    fn codex_event() {
        let d = tempfile::tempdir().unwrap();
        let ev = r#"{"type":"agent-turn-complete","thread-id":"019a2b3c-4d5e-6f70-8192-a3b4c5d6e7f8","input-messages":["first","add tests"]}"#;
        write(d.path(), "t2", "turn-done", "", Some(ev)).unwrap();
        assert_eq!(read(d.path(), "t2").as_deref(), Some("turn-done"));
        assert_eq!(read(d.path(), "t2.agent").as_deref(), Some("codex"));
        assert_eq!(read(d.path(), "t2.prompt").as_deref(), Some("add tests"));
    }

    #[test]
    fn bad_session_id_ignored_and_clear_removes_all() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "t3", "done", r#"{"session_id":"x; rm -rf ~"}"#, None).unwrap();
        assert!(read(d.path(), "t3.session").is_none());
        write(d.path(), "t3", "waiting", r#"{}"#, None).unwrap();
        write(d.path(), "t3", "clear", "", None).unwrap();
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn junk_input_still_writes_status() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "t4", "done", "not json", None).unwrap();
        assert_eq!(read(d.path(), "t4").as_deref(), Some("done"));
    }
}
