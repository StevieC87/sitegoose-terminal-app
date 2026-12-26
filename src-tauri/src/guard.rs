//! Secret Guard: a hook for Claude Code, Codex, Gemini CLI and opencode that keeps keys and passwords
//! out of the AI's view. `sitegoose-key --guard <tool>`, with the hook's JSON on stdin.
//!
//! Session start: secret-looking env variables are unset for the commands the AI runs.
//! Before a tool: reading .env files, private keys and login files is blocked, and so is committing a key.
//! After a tool:  keys in its output are replaced by a tag before the AI sees them.
//! Your message:  one with a key in it is stopped (opencode: sent without the key); send it again to send it anyway.
//!
//! Only acts inside SiteGoose Terminal, and only while Secret Guard is on (tab menu). It stops accidental
//! leaks. It is not a sandbox: a script the AI runs can still read these files.
//! Ported from the Linux app's `secret-guard.py`.

use crate::guard_cmd::{check_command, check_git, check_powershell};
use crate::guard_files::*;
use crate::host::{base, Host};
use crate::paths::{valid_tab_id, write_atomic};
use crate::re;
use crate::secrets::{find, has_tag, known_values, mark, marked, redact, secret_vars, unique};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MARK: &str = "# sitegoose secret guard";

pub fn config_file() -> PathBuf {
    crate::paths::session_file().with_file_name("guard.json")
}

/// Your settings: is it on, and which variables AI tools may see.
pub fn config() -> (bool, Vec<String>) {
    let d: Value = std::fs::read_to_string(config_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let keep = d["keep"].as_array().map(|k| k.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    (d["on"] != false, keep)
}

pub fn set_config(on: bool, mut keep: Vec<String>) -> std::io::Result<()> {
    keep.sort();
    keep.dedup();
    let f = config_file();
    std::fs::create_dir_all(f.parent().unwrap())?;
    write_atomic(&f, serde_json::to_string_pretty(&json!({ "on": on, "keep": keep })).unwrap().as_bytes())
}

/// Everything one hook call needs to know.
pub struct Call {
    pub agent: String,
    pub host: Host,
    /// status folder + tab id
    pub tab: PathBuf,
    pub on: bool,
    pub keep: Vec<String>,
}

fn with(p: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", p.display()))
}

/// Run as a hook. Prints what the tool should do, if anything; always exits 0.
pub fn run(args: &[String]) -> i32 {
    let (Ok(id), Some(dir)) = (std::env::var("SITEGOOSE_TAB_ID"), std::env::var_os("SITEGOOSE_TAB_DIR")) else { return 0 };
    if !valid_tab_id(&id) {
        return 0;
    }
    let mut raw = vec![];
    let _ = std::io::stdin().read_to_end(&mut raw);
    let mut host = Host::here();
    // from WSL: its env variables come first (NUL-separated), then an empty one, then the JSON
    if let Some(distro) = args.iter().position(|a| a == "--wsl").and_then(|i| args.get(i + 1)) {
        if let Some(n) = raw.windows(2).position(|w| w == [0, 0]) {
            let env = String::from_utf8_lossy(&raw[..n]).split('\0').filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
            host = Host::in_wsl(distro, env);
            raw.drain(..n + 2);
        }
    }
    let Ok(ev) = serde_json::from_slice::<Value>(&raw) else { return 0 };
    let (on, keep) = config();
    let agent = args.first().filter(|a| !a.starts_with('-')).cloned().unwrap_or_else(|| "claude".into());
    let c = Call { agent, host, tab: PathBuf::from(dir).join(id), on, keep };
    if on && ["PreToolUse", "BeforeTool"].contains(&ev["hook_event_name"].as_str().unwrap_or("")) {
        // a check that broke isn't a pass (the release build ends at a panic, so it answers from here)
        let no = c.deny(&c.blocked("something it couldn't check")).to_string();
        std::panic::set_hook(Box::new(move |_| {
            println!("{no}");
            std::process::exit(0);
        }));
    }
    if let Some(answer) = c.handle(&ev) {
        println!("{answer}");
        // the status hook runs beside this one and says "working"; nothing is, and no Stop will follow
        if c.agent == "claude" && answer["decision"] == "block" && ev["hook_event_name"] == "UserPromptSubmit" {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::thread::sleep(Duration::from_millis(500));
            let _ = std::fs::remove_file(&c.tab);
        }
    }
    0
}

/// Every text in a tool's arguments or result.
fn strings(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s],
        Value::Array(a) => a.iter().flat_map(strings).collect(),
        Value::Object(o) => o.values().flat_map(strings).collect(),
        _ => vec![],
    }
}

fn text<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| v[*k].as_str().filter(|s| !s.is_empty())).unwrap_or("")
}

/// Each tool's own names for running a command, reading, searching and writing, in Claude Code's.
fn kind(tool: &str) -> &str {
    match tool {
        "run_shell_command" | "bash" | "shell" => "Bash",
        "read_file" | "read" => "Read",
        "grep_search" | "search_file_content" | "grep" => "Grep",
        "write_file" | "replace" | "write" | "edit" | "patch" | "apply_patch" | "Edit" | "MultiEdit" | "NotebookEdit" => "Write",
        t => t,
    }
}

impl Call {
    pub fn handle(&self, ev: &Value) -> Option<Value> {
        let event = match ev["hook_event_name"].as_str()? {
            // Gemini's names
            "BeforeTool" => "PreToolUse",
            "AfterTool" => "PostToolUse",
            "BeforeAgent" => "UserPromptSubmit",
            e => e,
        };
        match event {
            "SessionStart" => self.session_start(),
            "PreToolUse" if self.on => self.before_tool(ev),
            "PostToolUse" if self.on => self.after_tool(ev),
            "UserPromptSubmit" if self.on => self.prompt(ev),
            _ => None,
        }
    }

    fn cwd(&self, ev: &Value) -> String {
        let here = || std::env::current_dir().unwrap_or_default().to_string_lossy().to_string();
        self.host.norm(&ev["cwd"].as_str().filter(|c| !c.is_empty()).map(str::to_string).unwrap_or_else(here))
    }

    fn vars(&self) -> Vec<String> {
        secret_vars(&self.host, &self.host.env, &self.keep)
    }

    fn session_start(&self) -> Option<Value> {
        let names = if self.on { self.vars() } else { vec![] };
        // the others have no env file for a session: see before_tool
        if let Some(path) = self.host.var("CLAUDE_ENV_FILE").filter(|_| self.agent == "claude") {
            let f = self.host.fs(&self.host.norm(path));
            let old = std::fs::read_to_string(&f).unwrap_or_default();
            let mut lines: Vec<String> = old.lines().filter(|l| !l.contains(MARK)).map(str::to_string).collect();
            if !names.is_empty() {
                lines.push(format!("unset {}  {MARK}", names.join(" ")));
            }
            let _ = std::fs::write(&f, lines.iter().map(|l| format!("{l}\n")).collect::<String>());
        }
        // names only, for the tab menu
        let _ = write_atomic(&with(&self.tab, ".hidden"), names.join("\n").as_bytes());
        (self.agent == "opencode").then(|| json!({ "hide": names })) // its plugin empties them
    }

    fn before_tool(&self, ev: &Value) -> Option<Value> {
        let raw = &ev["tool_input"];
        let tool = ev["tool_name"].as_str().unwrap_or("");
        let mut unchecked = false;
        if let Some(why) = self.why_not(tool, raw, &self.cwd(ev), &mut unchecked) {
            return Some(self.deny(&why));
        }
        let answer = self.without_vars(tool, raw);
        if !unchecked {
            return answer;
        }
        let mut answer = answer.unwrap_or_else(|| json!({}));
        answer["systemMessage"] = json!("Secret Guard (SiteGoose Terminal) couldn't check this commit or push for keys, because git failed or took too long. It went ahead unchecked.");
        Some(answer)
    }

    fn without_vars(&self, tool: &str, raw: &Value) -> Option<Value> {
        // Codex and Gemini have no env file for a session, so each command starts by dropping the variables.
        // Not on Windows, where they use PowerShell: check_powershell stops commands that would print one
        let cmd = raw["command"].as_str().filter(|c| !c.is_empty())?;
        if kind(tool) != "Bash" || !["codex", "gemini"].contains(&self.agent.as_str()) || self.host.windows {
            return None;
        }
        let names = self.vars();
        if names.is_empty() {
            return None;
        }
        // Codex can't read a plain "unset" when it checks your rules, and would skip them; "builtin unset" it can
        let drop = if self.agent == "codex" { "builtin unset" } else { "unset" };
        let mut new = raw.clone();
        new["command"] = json!(format!("{drop} {}; {cmd}", names.join(" ")));
        Some(if self.agent == "gemini" {
            json!({ "hookSpecificOutput": { "hookEventName": "BeforeTool", "tool_input": new } })
        } else {
            json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow", "updatedInput": new } })
        })
    }

    fn deny(&self, why: &str) -> Value {
        if self.agent == "gemini" {
            json!({ "decision": "deny", "reason": why })
        } else {
            json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why } })
        }
    }

    fn why_not(&self, tool: &str, raw: &Value, cwd: &str, unchecked: &mut bool) -> Option<String> {
        let h = &self.host;
        let sub = if tool == "run_shell_command" { text(raw, &["dir_path", "workdir"]) } else { text(raw, &["workdir"]) };
        let cwd = &h.join(cwd, sub);
        let kind = kind(tool);
        if kind == "Write" {
            let mut new: Vec<String> = match raw {
                Value::Object(o) => o.iter().filter(|(k, _)| !["old_string", "oldString"].contains(&k.as_str())).flat_map(|(_, v)| strings(v)).map(str::to_string).collect(),
                v => strings(v).into_iter().map(str::to_string).collect(),
            };
            if self.agent == "codex" {
                // a patch: only its new lines
                new = new.iter().map(|t| t.split('\n').filter(|l| l.starts_with('+')).collect::<Vec<_>>().join("\n")).collect();
            }
            return new.iter().any(|t| has_tag(t)).then(|| {
                "Secret Guard (SiteGoose Terminal) blocked this: the text has Secret Guard's tag where the file has a real key, so writing it would destroy the key. Change only the other lines, or ask the user.".into()
            });
        }
        if let Some(hit) = self.check_tool(tool, kind, raw, cwd) {
            return Some(self.blocked(&hit));
        }
        if ["Bash", "PowerShell"].contains(&kind) {
            let (keys, failed) = check_git(h, text(raw, &["command"]), cwd);
            *unchecked = failed;
            if !keys.is_empty() {
                return Some(format!(
                    "Secret Guard (SiteGoose Terminal) blocked this: it would commit or push what looks like keys or passwords: {}. Take them out first, e.g. read them from an env variable. If they aren't real, ask the user to run the git command themselves.",
                    keys[..keys.len().min(10)].join("; ")
                ));
            }
        }
        None
    }

    /// The files an MCP tool's arguments name.
    fn file_args(&self, v: &Value, named: bool, out: &mut Vec<String>) {
        match v {
            Value::String(s) if named => {
                let p = match s.get(..7).filter(|x| x.eq_ignore_ascii_case("file://")) {
                    Some(_) => {
                        let p = unquote(s[7..].strip_prefix("localhost/").map_or(s[7..].to_string(), |x| format!("/{x}")).as_str());
                        if self.host.windows && re!(r"^/[A-Za-z]:").is_match(&p) { p[1..].to_string() } else { p } // file:///C:/…
                    }
                    None => s.clone(),
                };
                if p.chars().count() < 1000 && !p.contains('\n') && !re!(r"^[A-Za-z][\w+.-]+://").is_match(&p) {
                    out.push(p);
                }
            }
            Value::Object(o) => o.iter().for_each(|(k, v)| self.file_args(v, named || re!(r"(?i)(path|file|filename|uri|url)s?$|^names?$").is_match(k), out)),
            Value::Array(a) => a.iter().for_each(|v| self.file_args(v, named, out)),
            _ => {}
        }
    }

    fn check_tool(&self, tool: &str, kind: &str, a: &Value, cwd: &str) -> Option<String> {
        let h = &self.host;
        if tool == "read_many_files" {
            let inc = if a["include"].is_null() { &a["paths"] } else { &a["include"] };
            return strings(inc).into_iter().find_map(|p| secret_in(h, p, cwd));
        }
        if tool.starts_with("mcp_") && !writes(tool) {
            let mut paths = vec![];
            self.file_args(a, false, &mut paths);
            return paths.iter().find_map(|p| secret_path(h, p, cwd));
        }
        match kind {
            // on Windows only Claude Code's Bash is a real bash; the others' is PowerShell
            "PowerShell" => check_powershell(h, text(a, &["command"]), cwd, 0),
            "Bash" if h.windows && self.agent != "claude" => check_powershell(h, text(a, &["command"]), cwd, 0),
            "Bash" | "Monitor" => check_command(h, text(a, &["command"]), cwd, 0),
            "Read" => Some(text(a, &["file_path", "filePath", "path", "absolute_path"])).filter(|p| !p.is_empty()).and_then(|p| secret_path(h, p, cwd)),
            "Grep" => {
                let path = Some(text(a, &["dir_path", "path"])).filter(|p| !p.is_empty()).unwrap_or(".");
                let content = if tool == "Grep" { a["output_mode"] == "content" } else { a["names_only"] != true };
                let hit = secret_path(h, path, cwd);
                if hit.is_some() || !content {
                    return hit;
                }
                let g = text(a, &["glob", "include_pattern", "include"]);
                let globs: Vec<String> = if g.is_empty() { vec!["*".into()] } else { braces(g.trim_start_matches('!')).iter().map(|x| base(x).to_string()).collect() };
                let hits = folder_secrets(h, &[path.to_string()], cwd, &[], 500).into_iter().filter(|x| globs.iter().any(|g| matches(base(x), g, h.fold)) != g.starts_with('!')).collect();
                let top = h.join(cwd, path);
                not_ignored(h, hits, if h.is_dir(&top) { &top } else { cwd }).into_iter().next() // Grep skips ignored files
            }
            _ => None,
        }
    }

    fn blocked(&self, hit: &str) -> String {
        let names = variable_names(&self.host, hit);
        let mut why = format!("Secret Guard (SiteGoose Terminal) blocked this: it would show {hit}, which can hold keys or passwords. Don't look for another way to read it.");
        if !names.is_empty() {
            why += &format!(" Its variables, values hidden: {}.", names.join(", "));
        }
        why + " If this only searches a folder, leave that file out of the search. If the contents are really needed, ask the user: they can turn Secret Guard off in the tab's menu."
    }

    fn after_tool(&self, ev: &Value) -> Option<Value> {
        let known = known_values(&self.host, &self.cwd(ev), &self.keep);
        let mut kinds = vec![];
        let mut out = &ev["tool_response"];
        if self.agent == "gemini" && out.is_object() {
            out = &out["llmContent"]; // what the model gets; the rest is for the screen
        }
        let out = clean(out, &known, &mut kinds);
        if kinds.is_empty() {
            return None;
        }
        let note = format!(
            "Secret Guard (SiteGoose Terminal) replaced {} in this output with a tag. The real value is still in place: don't write the tag into a file, and don't look for another way to read it.",
            unique(kinds).join(", ")
        );
        if self.agent == "claude" {
            return Some(json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "updatedToolOutput": out, "additionalContext": note } }));
        }
        let body = out["text"].as_str().or(out.as_str()).map(str::to_string).unwrap_or_else(|| out.to_string());
        Some(json!({ "decision": if self.agent == "gemini" { "deny" } else { "block" }, "reason": format!("{body}\n\n{note}") }))
    }

    fn prompt(&self, ev: &Value) -> Option<Value> {
        let t = ev["prompt"].as_str().unwrap_or("");
        let (allowed, asked) = (with(&self.tab, ".allowed"), with(&self.tab, ".asked"));
        let mut hits = find(t, &known_values(&self.host, &self.cwd(ev), &self.keep));
        hits.retain(|x| !marked(&allowed, &[&t[x.start..x.end]], None));
        if hits.is_empty() {
            return None;
        }
        let values: Vec<&str> = hits.iter().map(|x| &t[x.start..x.end]).collect();
        if marked(&asked, &values, Some(600.0)) {
            mark(&allowed, &values); // you saw the warning and sent it again
            return None;
        }
        mark(&asked, &values);
        if self.agent == "opencode" {
            // it can't say why a message was stopped, so its plugin sends it without the key
            let mut t = t.to_string();
            for x in hits.iter().rev() {
                t.replace_range(x.start..x.end, &format!("[{} left out by Secret Guard; send the message again to include it]", x.kind));
            }
            return Some(json!({ "prompt": t }));
        }
        let kinds = unique(hits.into_iter().map(|x| x.kind).collect()).join(", ");
        Some(json!({
            "decision": if self.agent == "gemini" { "deny" } else { "block" },
            "reason": format!("Secret Guard stopped this message: it has what looks like a key or password in it ({kinds}), and it would go to the AI provider. Nothing was sent. Take it out, or send the same message again to send it anyway."),
        }))
    }
}

/// The value with every key in its texts replaced by a tag.
fn clean(v: &Value, known: &[(String, String)], kinds: &mut Vec<String>) -> Value {
    match v {
        Value::String(s) => {
            let (t, found) = redact(s, known);
            kinds.extend(found);
            Value::String(t)
        }
        Value::Array(a) => a.iter().map(|x| clean(x, known, kinds)).collect(),
        Value::Object(o) => {
            // a picture's data: changing it would break it
            let picture = ["image", "audio", "base64"].iter().any(|t| o.get("type").is_some_and(|x| x == t)) || o.contains_key("base64");
            Value::Object(o.iter().map(|(k, x)| (k.clone(), if picture && (k == "base64" || k == "data") { x.clone() } else { clean(x, known, kinds) })).collect::<Map<_, _>>())
        }
        x => x.clone(),
    }
}

/// Whether an MCP tool changes files rather than reads them, by the words in its own name, not its server's.
fn writes(tool: &str) -> bool {
    let name = tool.rsplit("__").next().unwrap_or(tool);
    let name = re!(r"([a-z0-9])([A-Z])").replace_all(name, "${1}_$2").to_lowercase();
    let words: Vec<&str> = re!(r"[^a-z]+").split(&name).map(|w| w.trim_end_matches('s')).collect();
    !words.contains(&"read") && ["write", "edit", "create", "delete", "move", "save", "update"].iter().any(|w| words.contains(w))
}

/// %20 and the like, back to what they stand for.
fn unquote(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = if b[i] == b'%' { s.get(i + 1..i + 3).filter(|x| x.bytes().all(|c| c.is_ascii_hexdigit())).and_then(|x| u8::from_str_radix(x, 16).ok()) } else { None };
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tools_by_their_own_name_and_any_path() {
        let c = Call { agent: "claude".into(), host: crate::host::windows_host(), tab: "/nonexistent/t".into(), on: true, keep: vec![] };
        let stops = |tool: &str, input: Value| c.check_tool(tool, tool, &input, "C:/p").is_some();
        for (tool, input) in [
            ("mcp__text-editor__read_file", json!({"path": ".env"})), ("mcp_text-editor_read_file", json!({"path": ".env"})), ("mcp_my_edit_box_read_file", json!({"path": ".env"})),
            ("mcp__fs__read_text_file", json!({"relative_path": ".env"})), ("mcp__fs__view", json!({"absolutePath": "C:\\p\\.env"})), ("mcp__fs__open", json!({"uri": "file:///C%3A/p/.env"})),
            ("mcp__fs__get", json!({"files": [{"path": "a.ts"}, {"path": ".env"}]})), ("mcp__fs__get", json!({"requests": [{"file_path": ".env"}]})),
        ] {
            assert!(stops(tool, input.clone()), "should stop: {tool} {input}");
        }
        for (tool, input) in [
            ("mcp__fs__write_file", json!({"path": ".env"})), ("mcp__fs__editFile", json!({"path": ".env"})), ("mcp__fs__apply_edits", json!({"path": ".env"})),
            ("mcp__web__fetch", json!({"url": "https://example.com/docs/.env"})), ("mcp__fs__read_file", json!({"path": "src/a.ts"})), ("mcp__fs__search", json!({"query": ".env"})),
        ] {
            assert!(!stops(tool, input.clone()), "should let through: {tool} {input}");
        }
    }

    #[test]
    fn says_so_when_git_fails() {
        let d = tempfile::tempdir().unwrap();
        let h = Host::here();
        let cwd = h.norm(&d.path().to_string_lossy());
        let c = Call { agent: "claude".into(), host: h, tab: "/nonexistent/t".into(), on: true, keep: vec![] };
        let run = |cmd: &str| c.handle(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": cmd}, "cwd": cwd}));
        assert_eq!(run("git init && git add . && git commit -m x"), None, "no repo yet: nothing to say");
        c.host.git(&cwd, &["init", "-q"], None, Duration::from_secs(5)).unwrap();
        assert_eq!(run("git add . && git commit -m x && git push"), None, "a new repo is fine");
        std::fs::write(d.path().join("a.js"), ["k='sk_live_", "4fKq82LmZx91TvBnQw73Rs'"].concat()).unwrap();
        for cmd in ["git add . && git commit -m x", "wsl git add . && wsl git commit -m x", "wsl git commit -m x a.js", "bash -c 'git add . && git commit -m \"x y\"'", "wsl bash -c 'git add -A; git commit -m x'", "wsl \"git commit -am x\""] {
            assert!(run(cmd).is_some_and(|a| a.to_string().contains("a.js:1")), "should stop: {cmd}");
        }
        std::fs::write(d.path().join(".git/index"), "junk").unwrap();
        let said = run("git commit -m x").unwrap();
        assert!(said["systemMessage"].as_str().unwrap().contains("unchecked") && said.get("hookSpecificOutput").is_none());
    }

    #[test]
    fn commands_run_through_wsl() {
        let h = crate::host::windows_host();
        for c in ["wsl cat .env", "wsl -- cat ~/.ssh/id_rsa", "wsl.exe -d Ubuntu -u me -e cat /home/me/.aws/credentials", "wsl --cd /mnt/c/p cat .env", "wsl bash -c 'cat .env'", "wsl \"cat .env\"", "wsl grep KEY /mnt/c/p/.env"] {
            assert!(check_command(&h, c, "C:/p", 0).is_some(), "bash should stop: {c}");
            assert!(check_powershell(&h, c, "C:/p", 0).is_some(), "PowerShell should stop: {c}");
        }
        for c in ["wsl --list --verbose", "wsl --shutdown", "wsl", "wsl ls -la", "wsl -d Ubuntu npm test", "wsl cat README.md", "wsl ls .env"] {
            assert_eq!(check_command(&h, c, "C:/p", 0), None, "bash should let through: {c}");
            assert_eq!(check_powershell(&h, c, "C:/p", 0), None, "PowerShell should let through: {c}");
        }
    }

    #[test]
    fn rg_searches_folders() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        std::fs::create_dir_all(p("src")).unwrap();
        std::fs::create_dir_all(p("conf/.hid")).unwrap();
        for f in ["conf/credentials.json", "conf/.env", "conf/.hid/x.pem", "src/a.ts"] {
            std::fs::write(p(f), "x").unwrap();
        }
        let h = Host::here();
        let cwd = h.norm(&d.path().to_string_lossy());
        for c in ["rg foo", "rg -n foo conf", "rg -t json foo", "rg -e foo conf 2>/dev/null", "rg foo 2>&1 | head", "rg -A 3 foo", "rg foo -g '*.json'", "rg -uu foo -g '!*.json'", "rg foo -g .env", "rg -L foo", "ls | rg a; rg foo"] {
            assert!(check_command(&h, c, &cwd, 0).is_some(), "should stop: {c}");
        }
        for c in [
            "rg foo src", "rg -l foo", "rg -c foo", "rg --files", "rg --version", "rg -t ts foo", "rg -tpy foo", "rg foo -g '*.ts'", "rg foo -g '!credentials.json'", "rg foo -g '!conf/**'", "rg foo -g '!{conf,x}'",
            "cat src/a.ts | rg foo", "ls 2>&1 | rg -n foo", "rg foo src/*",
        ] {
            assert_eq!(check_command(&h, c, &cwd, 0), None, "should let through: {c}");
        }
        assert_eq!(check_powershell(&h, "Get-ChildItem | rg foo", &cwd, 0), None);
        assert!(check_powershell(&h, "rg foo", &cwd, 0).is_some());
    }

    #[test]
    fn finds_the_shared_cases() {
        let d: Value = serde_json::from_str(include_str!("../../test/secret-cases.json")).unwrap();
        for c in d["cases"].as_array().unwrap() {
            let t = c[0].as_str().unwrap().replace('¦', "");
            let got: Vec<String> = find(&t, &[]).into_iter().map(|h| h.kind).collect();
            assert_eq!(json!(got), c[1], "{t}");
        }
    }

    /// On Windows, by names alone (this test runs anywhere): what's stopped and what isn't.
    #[test]
    fn powershell() {
        let mut h = crate::host::windows_host();
        h.env = vec![("SHOP_KEY".into(), ["sk_live_", "4fKq82LmZx91TvBnQw73Rs"].concat()), ("PORT".into(), "1".into())];
        let stops = |c: &str| check_powershell(&h, c, "C:/p", 0);
        for c in [
            "Get-Content .env", "gc .\\.env -Raw", "type C:\\p\\.env", "cat '.env' | Select-String KEY", "$x = Get-Content .env; $x", "Get-Content -Path \"C:\\Users\\Me\\.ssh\\id_rsa\"",
            "Get-Content $env:USERPROFILE\\.aws\\credentials", "[IO.File]::ReadAllText('.env')", "Select-String -Path .env -Pattern KEY", "Get-ChildItem Env:", "gci env:* | Format-Table", "dir env:\\",
            "[Environment]::GetEnvironmentVariables()", "$env:SHOP_KEY", "echo $env:shop_key", "Write-Output \"${env:SHOP_KEY}\"", "cmd /c set", "Write-Host \"key: $env:SHOP_KEY\"", "Copy-Item .env C:\\tmp\\x", "if (Test-Path .env) { Get-Content .env }",
            "Get-ChildItem -Filter .env -Recurse | Get-Content", "git show HEAD:.env", "python -c \"print(open('.env').read())\"", "gh auth token", "bash -c \"cat .env\"", "powershell -Command \"Get-Content .env\"",
            "& 'C:\\Program Files\\Git\\usr\\bin\\cat.exe' .env", "cat C:/Users/me/AppData/Roaming/'GitHub CLI'/hosts.yml",
        ] {
            assert!(stops(c).is_some(), "should stop: {c}");
        }
        for c in [
            "Get-Content README.md", "Test-Path .env", "Get-ChildItem", "Get-ChildItem -Force", "Remove-Item .env", "Set-Content .env 'A=1'", "'A=1' | Out-File .env", "npm run build", "git status", "git commit -m \"fix .env docs\"",
            "$env:NODE_ENV = 'test'; npm test", "echo $env:PORT", "$env:SHOP_KEY = 'x'; npm test", "Get-Content .env.example", "cat src\\key.ts", "curl -H \"Authorization: $env:SHOP_KEY\" https://x", "Copy-Item .env.example .env", "Get-ChildItem Env:PORT", "node app.js 2>&1",
        ] {
            assert_eq!(stops(c), None, "should let through: {c}");
        }
    }

    #[test]
    fn windows_bash_and_tools() {
        let c = Call { agent: "claude".into(), host: crate::host::windows_host(), tab: "/nonexistent/t".into(), on: true, keep: vec![] };
        let denied = |tool: &str, input: Value| c.handle(&json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "cwd": "C:\\p"})).is_some();
        assert!(denied("Bash", json!({"command": "cat /c/Users/me/.ssh/id_rsa"})));
        assert!(denied("Bash", json!({"command": "cat 'C:\\Users\\ME\\.aws\\credentials'"})));
        assert!(denied("Read", json!({"file_path": "C:\\p\\.ENV"})));
        assert!(denied("PowerShell", json!({"command": "gc .env"})));
        assert!(!denied("Bash", json!({"command": "cat /c/p/src/a.ts"})));
        assert!(!denied("Read", json!({"file_path": "C:\\Users\\me\\.ssh\\id_rsa.pub"})));
        // Codex on Windows runs PowerShell under the name Bash, and its commands aren't rewritten there
        let c = Call { agent: "codex".into(), ..c };
        assert!(c.handle(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "Get-Content .env"}, "cwd": "C:\\p"})).is_some());
        assert!(c.handle(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "npm test"}, "cwd": "C:\\p"})).is_none());
    }

    #[test]
    fn off_means_off() {
        let c = Call { agent: "claude".into(), host: Host::here(), tab: "/nonexistent/t".into(), on: false, keep: vec![] };
        assert!(c.handle(&json!({"hook_event_name": "PreToolUse", "tool_name": "Read", "tool_input": {"file_path": ".env"}})).is_none());
    }
}
