//! Which files hold secrets, and whether a word of a command names one.

use crate::host::{base, Host};
use crate::re;
use crate::secrets::is_sample;
use regex::Regex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const SECRET_FILES: [&str; 27] = [
    "*.env", ".env.*", "*.env.local", "*.env.production", ".envrc", "*.pem", "*.key", "*.p12", "*.pfx", "*.jks", "*.keystore", "id_rsa", "id_dsa", "id_ecdsa",
    "id_ed25519", ".netrc", ".pgpass", ".pypirc", ".git-credentials", ".bash_history", ".zsh_history", ".psql_history", ".mysql_history", ".credentials.json",
    "credentials.json", "service-account*.json", "ConsoleHost_history.txt",
];
/// in your home folder
const SECRET_PATHS: [&str; 13] = [
    ".ssh", ".aws", ".gnupg", ".npmrc", ".kube/config", ".docker/config.json", ".config/gh/hosts.yml", ".config/stripe/config.toml", ".codex/auth.json", "_netrc",
    "AppData/Roaming/GitHub CLI/hosts.yml", "AppData/Roaming/gcloud/credentials.db", "Library/Keychains",
];
const SSH_PUBLIC: [&str; 4] = ["config", "known_hosts", "known_hosts.old", "authorized_keys"];

/// A shell-style name pattern (`*`, `?`, `[a-z]`) as a regex for a whole name.
pub fn pattern(p: &str, fold: bool) -> Regex {
    let mut r = String::from(if fold { "(?is)^" } else { "(?s)^" });
    let c: Vec<char> = p.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '*' => r.push_str(".*"),
            '?' => r.push('.'),
            '[' => match c[i + 1..].iter().skip(usize::from(matches!(c.get(i + 1), Some('!'))) + 1).position(|x| *x == ']') {
                Some(n) => {
                    let start = i + 1 + usize::from(c.get(i + 1) == Some(&'!'));
                    let end = start + n + 1;
                    r.push_str(if start > i + 1 { "[^" } else { "[" });
                    for x in &c[start..end] {
                        if "\\[]^&~".contains(*x) {
                            r.push('\\');
                        }
                        r.push(*x);
                    }
                    r.push(']');
                    i = end;
                }
                None => r.push_str("\\["),
            },
            x => r.push_str(&regex::escape(&x.to_string())),
        }
        i += 1;
    }
    r.push('$');
    Regex::new(&r).unwrap_or_else(|_| Regex::new("^$").unwrap())
}

pub fn matches(name: &str, p: &str, fold: bool) -> bool {
    pattern(p, fold).is_match(name)
}

fn secret_name(name: &str, fold: bool) -> bool {
    static R: [OnceLock<Vec<Regex>>; 2] = [OnceLock::new(), OnceLock::new()];
    R[usize::from(fold)].get_or_init(|| SECRET_FILES.iter().map(|p| pattern(p, fold)).collect()).iter().any(|r| r.is_match(name))
}

/// The file this names if it's one to hide.
pub fn secret_path(h: &Host, path: &str, cwd: &str) -> Option<String> {
    let full = h.join(cwd, path);
    let same = |a: &str, b: &str| if h.fold { a.to_lowercase() == b.to_lowercase() } else { a == b };
    let mut ways = vec![full.clone()];
    ways.extend(h.real(&full).filter(|r| *r != full)); // a link to a secret file is one too
    for p in ways {
        let b = base(&p);
        if b.ends_with(".pub") || is_sample(b) {
            continue;
        }
        if re!(r"^/proc/[^/]+/environ$").is_match(&p) {
            return Some(full);
        }
        if secret_name(b, h.fold) && !h.is_dir(&p) {
            if b.ends_with(".key") && !h.exists(&p) {
                continue; // more likely code, e.g. jq .data.key
            }
            return Some(full);
        }
        for s in SECRET_PATHS {
            let s = format!("{}/{s}", h.home.trim_end_matches('/'));
            if same(&p, &s) && h.is_dir(&p) {
                continue; // listing the folder shows names only
            }
            let inside = p.get(..s.len()).is_some_and(|x| same(x, &s)) && p[s.len()..].starts_with('/');
            if (same(&p, &s) || inside) && !(s.ends_with("/.ssh") && SSH_PUBLIC.contains(&b)) {
                return Some(full);
            }
        }
    }
    None
}

/// a{b,c} → ab, ac (at most a few hundred)
pub fn braces(word: &str) -> Vec<String> {
    let (mut done, mut todo) = (vec![], vec![word.to_string()]);
    while let Some(w) = todo.pop() {
        if done.len() >= 200 {
            break;
        }
        match re!(r"\{([^{}]*,[^{}]*)\}").captures(&w) {
            Some(c) => {
                let m = c.get(0).unwrap();
                todo.extend(c[1].split(',').take(20).map(|part| format!("{}{part}{}", &w[..m.start()], &w[m.end()..])));
            }
            None => done.push(w),
        }
    }
    done
}

/// Files a wildcard path matches. As in a shell, `*` leaves out names starting with a dot.
pub fn glob(h: &Host, path: &str) -> Vec<String> {
    let (root, rest) = if let Some(r) = path.strip_prefix('/') { ("/".to_string(), r) } else { path.split_once('/').map(|(a, b)| (format!("{a}/"), b)).unwrap_or((String::new(), path)) };
    let mut at = vec![root];
    for part in rest.split('/').filter(|p| !p.is_empty()) {
        let mut next = vec![];
        if part.contains(['*', '?', '[']) {
            let r = pattern(part, h.fold);
            for d in &at {
                let Ok(rd) = std::fs::read_dir(h.fs(d)) else { continue };
                let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| r.is_match(n) && (part.starts_with('.') || !n.starts_with('.'))).collect();
                names.sort();
                next.extend(names.into_iter().map(|n| format!("{d}{n}/")));
            }
        } else {
            next = at.iter().map(|d| format!("{d}{part}/")).filter(|p| h.exists(p.trim_end_matches('/'))).collect();
        }
        next.truncate(2000);
        at = next;
    }
    at.into_iter().map(|p| p.trim_end_matches('/').to_string()).take(500).collect()
}

/// A secret file in one word of a command: a path, a glob, @file, --opt=file or rev:file.
pub fn secret_in(h: &Host, token: &str, cwd: &str) -> Option<String> {
    let mut seen: Vec<String> = vec![];
    let mut found: Option<String> = None; // a file that's really there is named before one that isn't ("@.env")
    for w in braces(token) {
        let colon = w.split_once(':').filter(|(d, _)| !(h.windows && d.len() == 1)).map_or(w.as_str(), |x| x.1);
        let value = w.split_once('=').map_or(w.as_str(), |x| x.1);
        for t in [w.as_str(), w.trim_start_matches('@'), value, value.trim_start_matches('@'), colon] {
            // a space: more likely a sentence than a path (Windows' own folders do have them)
            if t.is_empty() || t.chars().any(char::is_whitespace) && !(h.windows && re!(r"^([A-Za-z]:|~|\$)").is_match(t)) || seen.iter().any(|s| s == t) {
                continue;
            }
            seen.push(t.to_string());
            if let Some(hit) = secret_path(h, t, cwd) {
                if h.exists(&hit) {
                    return Some(hit);
                }
                found = Some(hit);
            }
            if t.contains(['*', '?', '[']) {
                if let Some(hit) = glob(h, &h.join(cwd, t)).iter().find_map(|f| secret_path(h, f, cwd)) {
                    return Some(hit);
                }
            }
        }
    }
    found
}

/// Secret files in these folders and their subfolders (stops after 2 s in a huge tree, or at `max`).
pub fn folder_secrets(h: &Host, dirs: &[String], cwd: &str, skip_dirs: &[String], max: usize) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(2);
    let skip: Vec<Regex> = [".git", "node_modules"].into_iter().chain(skip_dirs.iter().map(String::as_str)).map(|p| pattern(p, h.fold)).collect();
    let mut out = vec![];
    let mut todo: Vec<String> = dirs.iter().rev().map(|d| h.join(cwd, d)).collect();
    while let Some(d) = todo.pop() {
        if Instant::now() > end {
            break;
        }
        let Ok(rd) = std::fs::read_dir(h.fs(&d)) else { continue };
        let mut subs = vec![];
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let n = e.file_name().to_string_lossy().to_string();
            let p = format!("{}/{n}", d.trim_end_matches('/'));
            if t.is_dir() {
                if !skip.iter().any(|r| r.is_match(&n)) {
                    subs.push(p);
                }
            } else if !t.is_symlink() {
                // searches don't follow links
                if let Some(hit) = secret_path(h, &p, cwd) {
                    out.push(hit);
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
        todo.extend(subs.into_iter().rev());
    }
    out
}

/// Without the files git ignores.
pub fn not_ignored(h: &Host, hits: Vec<String>, cwd: &str) -> Vec<String> {
    if hits.is_empty() {
        return hits;
    }
    let ignored = h.git(cwd, &["-c", "core.quotepath=off", "check-ignore", "--stdin"], Some(&hits.join("\n")), Duration::from_secs(2)).unwrap_or_default();
    let ignored: Vec<String> = ignored.lines().map(|l| h.norm(l.trim_matches('"'))).collect();
    hits.into_iter().filter(|x| !ignored.contains(x)).collect()
}

/// NAMES in a .env file, never the values, so the AI can still write code that uses them.
pub fn variable_names(h: &Host, path: &str) -> Vec<String> {
    if !base(path).contains(".env") {
        return vec![];
    }
    let mut v = crate::secrets::unique(h.read(path, 200_000).map(|t| crate::secrets::env_file(&t)).unwrap_or_default().into_iter().map(|x| x.0).collect());
    v.truncate(100);
    v
}
