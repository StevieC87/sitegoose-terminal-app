//! SiteGoose Terminal: a terminal whose tabs show what your AI coding agent is doing.
//!
//! Any program gets working / done from its output (moving = working, quiet = done). For exact
//! status, each tab exports SITEGOOSE_TAB_ID and SITEGOOSE_TAB_DIR, and the agents' hooks
//! (`sitegoose-terminal --hook <status>`) write working / waiting / done to a file there, which
//! a background thread here reads a few times a second.
//!
//! The same binary is also the hook, the self-test and the uninstaller's clean-up:
//! `--hook <status>`, `--self-test`, `--unhook`. Secret Guard's hooks run `sitegoose-key`, beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod connect;
mod githooks;
mod guard;
mod guard_cmd;
mod guard_files;
mod hook;
mod host;
mod keys;
mod paths;
mod procs;
mod pty;
mod secrets;
mod selftest;
mod session;
mod shells;
mod status;

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody, Response};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

struct AppState {
    tabs: Mutex<HashMap<String, Arc<pty::Tab>>>,
    /// the page's own state (tab names, colours, order…), so a reloaded page can rebuild itself
    ui_state: Mutex<Option<String>>,
    procs: procs::Procs,
    status_dir: PathBuf,
    /// what the pop-up shows now
    popup: Mutex<Value>,
    /// held by the window whose tabs are saved; None in a window opened while another is running
    session: Mutex<Option<std::fs::File>>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // a hook must start and finish fast: nothing below is loaded for it
        Some("--hook") => std::process::exit(hook::run(&args[2..])),
        Some("--unhook") => {
            for t in connect::targets() {
                for line in connect::connect(&t, true, false) {
                    println!("{line}");
                }
            }
            std::process::exit(0)
        }
        Some("--self-test") => std::process::exit(selftest::run()),
        // an AppImage has no other name to be called by: it answers for sitegoose-key too
        Some("--guard" | "--scan") => std::process::exit(secrets::helper(&args[1..]).unwrap_or(0)),
        Some("--key") => std::process::exit(keys::main(&args[2..])),
        _ => {}
    }
    // WebKitGTK draws a blank window with some graphics drivers on Wayland; this is its own fix
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() && std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland") {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    let status_dir = match paths::ensure_status_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("SiteGoose Terminal: {e}");
            std::process::exit(1)
        }
    };
    let state = AppState { tabs: Mutex::new(HashMap::new()), ui_state: Mutex::new(None), procs: procs::Procs::default(), status_dir, popup: Mutex::new(Value::Null), session: Mutex::new(session::claim()) };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(state)
        .setup(|app| {
            make_popup(app.handle())?;
            let handle = app.handle().clone();
            std::thread::spawn(move || poll_loop(handle));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            init, session_load, session_save, session_release, guard_get, guard_set, guard_allow, guard_unknown, git_check, git_check_set, keys_list, key_save, key_remove, ui_state_set, tab_spawn, tab_attach, tab_write, tab_ack, tab_resize, tab_kill, tab_running,
            tab_cwd, tab_set_cwd, tab_approve, path_info, paths_first, paste_files, quote_paths, connect_run, popup_show, popup_current, popup_action, popup_hide, app_exit
        ])
        .build(tauri::generate_context!())
        .expect("error while starting SiteGoose Terminal")
        .run(|app, ev| {
            if let tauri::RunEvent::Exit = ev {
                for t in app.state::<AppState>().tabs.lock().unwrap().values() {
                    t.kill();
                }
            }
        });
}

// ---- status ----

#[derive(Serialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
struct Update {
    id: String,
    status: Option<&'static str>,
    error_kind: Option<String>,
    wait: Option<status::Wait>,
    prompt: Option<String>,
    prompt_time: f64,
    usage: Option<String>,
    session: Option<String>,
    agent: String,
}

/// Every tab, a few times a second: its status, and what the hooks have said, sent to the page
/// when anything changed. Runs here, not in the page, so it keeps time while the window is minimised.
fn poll_loop(app: AppHandle) {
    let home = paths::home();
    let mut sent: HashMap<String, Update> = HashMap::new();
    let mut tick: u64 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(400));
        tick += 1;
        let st = app.state::<AppState>();
        let tabs: Vec<Arc<pty::Tab>> = st.tabs.lock().unwrap().values().cloned().collect();
        sent.retain(|id, _| tabs.iter().any(|t| &t.id == id));
        for t in tabs {
            let now = pty::clock();
            let mut files = t.files.lock().unwrap();
            let mut tracker = t.tracker.lock().unwrap();
            let hooked = files.read_status(&mut || tracker.turn_done());
            let mut recap = files.read_prompt() || tick % 25 == 1; // and every ~10 s, for a log written late
            // programs inside WSL aren't Windows processes: there, moving output is all we know
            let wsl = t.shell.id.starts_with("wsl:");
            let (pid, pgrp) = (t.pid, t.pgrp());
            let procs = &st.procs;
            let mut fg = || wsl || procs.running(pid, pgrp).is_some();
            let change = tracker.poll(now, hooked, &mut fg);
            if change.is_some() {
                recap = true;
            }
            if recap {
                files.read_usage(&home);
            }
            let u = Update {
                id: t.id.clone(),
                status: tracker.status,
                error_kind: files.error_kind.clone(),
                wait: files.wait(),
                prompt: files.prompt.clone(),
                prompt_time: files.prompt_time,
                usage: files.usage.clone(),
                session: files.session_id(),
                agent: files.agent(),
            };
            drop(tracker);
            drop(files);
            let ping = change.is_some_and(|c| c.1);
            if ping || sent.get(&u.id) != Some(&u) {
                let mut v = serde_json::to_value(&u).unwrap();
                v["ping"] = json!(ping);
                let _ = app.emit_to("main", "tab-update", v);
                sent.insert(u.id.clone(), u);
            }
        }
    }
}

// ---- commands ----

#[tauri::command]
fn init(st: State<AppState>) -> Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "shells": shells::shells(),
        "agents": shells::agents().into_iter().map(|(n, c, _)| json!({"name": n, "cmd": c})).collect::<Vec<_>>(),
        "home": paths::home(),
        "sep": std::path::MAIN_SEPARATOR.to_string(),
        // your own home only: looking inside WSL would start every distro at every start
        "connected": connect::home_target().is_some_and(|t| connect::is_connected(&t)),
        "primary": st.session.lock().unwrap().is_some(),
        "uiState": st.ui_state.lock().unwrap().clone(),
        "liveTabs": st.tabs.lock().unwrap().keys().cloned().collect::<Vec<_>>(),
        "e2e": std::env::var_os("SGT_E2E").is_some(),
    })
}

#[tauri::command]
fn session_load() -> Option<String> {
    std::fs::read_to_string(paths::session_file()).ok()
}

/// `settings`: all of this window's; `changed`: the ones changed here since it last read or saved them;
/// `window`: its tabs and size, saved only for the window that holds the session.
#[tauri::command]
fn session_save(st: State<AppState>, settings: Value, changed: Value, window: Value) -> Result<(), String> {
    let primary = st.session.lock().unwrap().is_some();
    session::save(settings, changed, primary.then_some(window)).map_err(|e| e.to_string())
}

/// Before a restart for an update: the new copy must find the session free.
#[tauri::command]
fn session_release(st: State<AppState>) {
    st.session.lock().unwrap().take();
}

// ---- Secret Guard ----

/// The settings, and the variables hidden from this tab's AI session.
#[tauri::command]
fn guard_get(st: State<AppState>, id: Option<String>) -> Value {
    let (on, keep) = guard::config();
    let hidden = id.filter(|i| paths::valid_tab_id(i)).and_then(|i| std::fs::read_to_string(st.status_dir.join(format!("{i}.hidden"))).ok()).unwrap_or_default();
    json!({ "on": on, "keep": keep, "hidden": hidden.split_whitespace().collect::<Vec<_>>() })
}

#[tauri::command]
fn guard_set(on: bool, keep: Vec<String>) -> Result<(), String> {
    guard::set_config(on, keep).map_err(|e| e.to_string())
}

/// You chose to paste these into this tab's AI session: Secret Guard lets them through there.
#[tauri::command]
fn guard_allow(st: State<AppState>, id: String, secrets: Vec<String>) {
    if paths::valid_tab_id(&id) {
        secrets::mark(&st.status_dir.join(format!("{id}.allowed")), &secrets.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

/// Which of these you haven't allowed in this tab yet.
#[tauri::command]
fn guard_unknown(st: State<AppState>, id: String, secrets: Vec<String>) -> Vec<bool> {
    let f = st.status_dir.join(format!("{id}.allowed"));
    secrets.iter().map(|s| !paths::valid_tab_id(&id) || !secrets::marked(&f, &[s], None)).collect()
}

/// The key check in the git hooks of the repo a folder is in: {repo, on, problem}
#[tauri::command]
async fn git_check(cwd: String, shell: String) -> Value {
    if shell.starts_with("wsl:") {
        return json!({ "repo": false, "on": false, "problem": "Not for WSL tabs yet" });
    }
    match githooks::find(&cwd) {
        Some((hooks, problem)) => json!({ "repo": true, "on": githooks::is_on(&hooks), "problem": problem }),
        None => json!({ "repo": false, "on": false, "problem": "This tab isn't in a git repo" }),
    }
}

#[tauri::command]
async fn git_check_set(cwd: String, on: bool) -> Result<(), String> {
    match githooks::find(&cwd) {
        Some((hooks, None)) => githooks::set(&hooks, &connect::own_helper().ok_or("can't find sitegoose-key")?, on),
        Some((_, Some(problem))) => Err(problem),
        None => Err("This tab isn't in a git repo".into()),
    }
}

#[tauri::command]
async fn keys_list() -> Value {
    json!({ "names": keys::names(), "problem": keys::problem() })
}

#[tauri::command]
async fn key_save(name: String, value: String) -> Result<(), String> {
    keys::save(&name, &value)
}

#[tauri::command]
async fn key_remove(name: String) -> Result<(), String> {
    keys::remove(&name)
}

#[tauri::command]
fn ui_state_set(st: State<AppState>, data: String) {
    *st.ui_state.lock().unwrap() = Some(data);
}

fn tab(st: &State<AppState>, id: &str) -> Result<Arc<pty::Tab>, String> {
    st.tabs.lock().unwrap().get(id).cloned().ok_or_else(|| "no such tab".into())
}

#[derive(serde::Deserialize)]
struct Resume {
    agent: String,
    id: String,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn tab_spawn(app: AppHandle, st: State<AppState>, cwd: String, shell: String, launch: Option<shells::Launch>, resume: Option<Resume>, cols: u16, rows: u16, channel: Channel<InvokeResponseBody>) -> Result<Value, String> {
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let sh = shells::shell_by_id(&shell);
    let resume = resume.filter(|r| matches!(r.agent.as_str(), "claude" | "codex") && paths::valid_session_id(&r.id)).map(|r| (r.agent, r.id));
    let exit_app = app.clone();
    let t = pty::Tab::spawn(pty::Spawn { id: id.clone(), shell: sh.clone(), cwd, launch, cols, rows, status_dir: &st.status_dir, resume }, move |id| {
        exit_app.state::<AppState>().tabs.lock().unwrap().remove(&id);
        let _ = exit_app.emit_to("main", "tab-exit", id);
    })?;
    t.attach(channel);
    st.tabs.lock().unwrap().insert(id.clone(), t);
    Ok(json!({ "id": id, "shell": sh.id }))
}

/// A reloaded page takes over a live tab: its output from now on, and what was kept until now.
#[tauri::command]
fn tab_attach(st: State<AppState>, id: String, channel: Channel<InvokeResponseBody>) -> Result<Response, String> {
    Ok(Response::new(tab(&st, &id)?.attach(channel)))
}

#[tauri::command]
fn tab_write(st: State<AppState>, id: String, data: String, binary: Option<bool>) -> Result<(), String> {
    // binary: old-style mouse reports, one byte per character
    let bytes: Vec<u8> = if binary == Some(true) { data.chars().map(|c| c as u32 as u8).collect() } else { data.into_bytes() };
    tab(&st, &id)?.write(&bytes)
}

#[tauri::command]
fn tab_ack(st: State<AppState>, id: String, n: usize) {
    if let Ok(t) = tab(&st, &id) {
        t.ack(n);
    }
}

#[tauri::command]
fn tab_resize(st: State<AppState>, id: String, cols: u16, rows: u16) {
    if let Ok(t) = tab(&st, &id) {
        t.resize(cols, rows);
    }
}

#[tauri::command]
fn tab_kill(st: State<AppState>, id: String) {
    if let Ok(t) = tab(&st, &id) {
        t.kill();
    }
}

/// What's running in each tab ("Claude Code", "npm"…), for "close anyway?"
#[tauri::command]
fn tab_running(st: State<AppState>, ids: Vec<String>) -> HashMap<String, Option<String>> {
    ids.into_iter().map(|id| {
        let r = tab(&st, &id).ok().and_then(|t| if t.shell.id.starts_with("wsl:") { None } else { st.procs.running(t.pid, t.pgrp()) });
        (id, r)
    }).collect()
}

/// The tab's folder: what the shell reported, else what the system says.
#[tauri::command]
fn tab_cwd(st: State<AppState>, id: String) -> Option<String> {
    let t = tab(&st, &id).ok()?;
    let reported = t.reported_cwd.lock().unwrap().clone();
    reported.or_else(|| st.procs.cwd(t.pid))
}

#[tauri::command]
fn tab_set_cwd(st: State<AppState>, id: String, cwd: String) {
    if let Ok(t) = tab(&st, &id) {
        *t.reported_cwd.lock().unwrap() = Some(cwd).filter(|c| !c.is_empty() && c.len() < 4096);
    }
}

/// Approve from the pop-up: Enter picks Claude's highlighted "Yes". Only if that very prompt is
/// still up, so a prompt you already answered can't send a half-typed line instead.
#[tauri::command]
fn tab_approve(st: State<AppState>, id: String, kind: String, stamp: f64) -> bool {
    let Ok(t) = tab(&st, &id) else { return false };
    let mut files = t.files.lock().unwrap();
    let still = files.read_status(&mut || {}) == Some("waiting") && files.wait().is_some_and(|w| w.kind == kind && w.stamp == stamp);
    drop(files);
    still && t.write(b"\r").is_ok()
}

/// What a Ctrl+clicked path is: a folder, a file, or nothing. `~`, relative and :line:col handled.
#[tauri::command]
fn path_info(text: String, cwd: Option<String>, shell: Option<String>) -> Value {
    let path = clicked_path(&text, cwd.as_deref(), shell.as_deref());
    let kind = if path.is_dir() { "dir" } else if path.exists() { "file" } else { "none" };
    json!({ "kind": kind, "path": path })
}

/// For each group of ways to read a path, the first that's really there.
#[tauri::command]
async fn paths_first(groups: Vec<Vec<String>>, cwd: Option<String>, shell: Option<String>) -> Vec<Option<usize>> {
    // a WSL or network folder can be slow to answer: off the main thread
    tauri::async_runtime::spawn_blocking(move || {
        groups.iter().map(|g| g.iter().position(|t| clicked_path(t, cwd.as_deref(), shell.as_deref()).exists())).collect()
    }).await.unwrap_or_default()
}

fn clicked_path(text: &str, cwd: Option<&str>, shell: Option<&str>) -> PathBuf {
    let t = text.trim().trim_matches(|c| c == '\'' || c == '"' || c == '`');
    let mut p = t.to_string();
    // drop :line:col (but not a Windows drive's colon)
    for _ in 0..2 {
        if let Some((head, tail)) = p.rsplit_once(':') {
            if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) && head.len() > 1 {
                p = head.to_string();
            }
        }
    }
    let home = paths::home();
    // a WSL or Git Bash tab prints its own kind of path (/mnt/c/…, /c/…, /home/me/…)
    let host = shell.and_then(|s| shells::host_path(s, &p, cwd));
    if let Some(h) = host {
        PathBuf::from(h)
    } else if p == "~" {
        home.clone()
    } else if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        home.join(rest)
    } else {
        let pb = PathBuf::from(&p);
        if pb.is_absolute() { pb } else { cwd.filter(|c| !c.is_empty()).map(PathBuf::from).unwrap_or(home).join(pb) }
    }
}

/// Copied files, typed in as this shell's quoted paths ("" if the clipboard holds no files).
#[tauri::command]
fn paste_files(app: AppHandle, shell: String) -> String {
    let f = clipboard::files(&app);
    if f.is_empty() { String::new() } else { shells::quote_paths(&shell, &f) }
}

#[tauri::command]
fn quote_paths(shell: String, paths: Vec<String>) -> String {
    shells::quote_paths(&shell, &paths)
}

#[tauri::command]
async fn connect_run(remove: bool, opencode: Option<bool>) -> Vec<String> {
    // WSL distros may need starting to find their homes: off the main thread
    tauri::async_runtime::spawn_blocking(move || connect::targets().iter().flat_map(|t| {
        let label = t.label.clone();
        connect::connect(t, remove, opencode == Some(true)).into_iter().map(move |l| if label == "your home folder" || label == "Windows" { l } else { format!("{label}: {l}") })
    }).collect()).await.unwrap_or_default()
}

// ---- pop-up ----

/// Our own pop-up, the same on every system: a small window in the corner that doesn't take
/// focus, with "Show tab" and (for a permission prompt) "Approve".
fn make_popup(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "popup", WebviewUrl::App("popup.html".into()))
        .title("SiteGoose Terminal")
        .inner_size(380.0, 112.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .visible(false)
        .shadow(true)
        .build()?;
    Ok(())
}

#[tauri::command]
fn popup_show(app: AppHandle, data: Value) -> Result<(), String> {
    let pop = app.get_webview_window("popup").ok_or("no pop-up window")?;
    let main = app.get_webview_window("main");
    let mon = main.as_ref().and_then(|m| m.current_monitor().ok().flatten()).or_else(|| pop.primary_monitor().ok().flatten());
    if let Some(m) = mon {
        let area = m.work_area();
        let scale = m.scale_factor();
        let (w, h) = ((380.0 * scale) as i32, (112.0 * scale) as i32);
        let margin = (16.0 * scale) as i32;
        let x = area.position.x + area.size.width as i32 - w - margin;
        let y = area.position.y + area.size.height as i32 - h - margin;
        let _ = pop.set_position(tauri::PhysicalPosition::new(x, y));
    }
    // kept too: a pop-up never shown before may load its page after this, and asks for it then
    *app.state::<AppState>().popup.lock().unwrap() = data.clone();
    pop.show().map_err(|e| e.to_string())?;
    pop.emit("popup-data", data).map_err(|e| e.to_string())
}

#[tauri::command]
fn popup_current(st: State<AppState>) -> Value {
    st.popup.lock().unwrap().clone()
}

#[tauri::command]
fn popup_action(app: AppHandle, action: Value) {
    if let Some(p) = app.get_webview_window("popup") {
        let _ = p.hide();
    }
    let show = action["action"] == "show";
    let _ = app.emit_to("main", "popup-action", action);
    if show {
        if let Some(m) = app.get_webview_window("main") {
            let _ = m.unminimize();
            let _ = m.show();
            let _ = m.set_focus();
        }
    }
}

#[tauri::command]
fn popup_hide(app: AppHandle) {
    if let Some(p) = app.get_webview_window("popup") {
        let _ = p.hide();
    }
}

#[tauri::command]
fn app_exit(app: AppHandle) {
    for t in app.state::<AppState>().tabs.lock().unwrap().values() {
        t.kill();
    }
    app.exit(0);
}
