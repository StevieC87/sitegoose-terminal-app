//! Finds keys, tokens and passwords in text. Used by Secret Guard, the git check and the app; the
//! page has the same finder in `src/secrets.js`, with the same patterns (`src/secret-patterns.json`).
//! Ported from the Linux app's `secret_scan.py`: change them together.

use crate::host::{base, Env, Host};
use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// A regex built once. The patterns are fixed, so a broken one shows in the first test.
#[macro_export]
macro_rules! re {
    ($p:expr) => {{
        static R: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        R.get_or_init(|| regex::Regex::new($p).unwrap())
    }};
}

// ---- env variables ----

/// `.env.example` and friends: no real values in them
pub fn is_sample(name: &str) -> bool {
    re!(r"(?i)\.(example|sample|template|dist|defaults?)$|\.(example|sample|template)\.").is_match(name)
}

fn secret_name(name: &str) -> bool {
    re!(r"(?i)(^|_)(\w*KEY|\w*TOKEN|\w*SECRET|\w*PASSWORD|PASSWD|PASSPHRASE|PASS|PGPASSWORD|CREDENTIALS?|DSN)(_|$)|(^|_)(DATABASE|DB|REDIS|MONGO(DB)?|POSTGRES(QL)?|MYSQL|AMQP|RABBITMQ)_UR[IL]$").is_match(name)
}

fn secret_value(v: &str) -> bool {
    // a URL with a password in it, or a key's own first letters
    re!(r"(?i)^[a-z][a-z0-9+.-]*://[^/\s:@]*:[^/\s@]+@|^(sk-|sk_live_|sk_test_|rk_live_|whsec_|gh[pousr]_|github_pat_|glpat-|xox[abps]-|AKIA|AIza)\w").is_match(v)
}

/// A switch, a limit (MAX_TOKEN=4096) or the path of a key file isn't itself a secret.
fn not_secret(h: &Host, name: &str, v: &str) -> bool {
    if re!(r"(?i)^(true|false|yes|no|on|off)$").is_match(v) {
        return true;
    }
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
        return re!(r"(?i)(^|_)(MAX|MIN|NUM|LIMIT|COUNT|TTL|EXPIRY|EXPIRES|SIZE|LENGTH|TIMEOUT)(_|$)").is_match(name);
    }
    // base64 keys can start with / too, so it has to look like a real path
    if v.starts_with(['/', '~']) || h.windows && re!(r"^[A-Za-z]:[\\/]").is_match(v) {
        return re!(r"(?i)_(PATH|FILE|DIR)$|^GOOGLE_APPLICATION_CREDENTIALS$").is_match(name) || h.exists(&h.join("/", v));
    }
    false
}

/// Names of the variables that hold a secret, sorted. `keep`: ones you let AI tools see.
pub fn secret_vars(h: &Host, env: &[(String, String)], keep: &[String]) -> Vec<String> {
    let mut out: Vec<String> = env
        .iter()
        .filter(|(n, v)| {
            // CLAUDE_CODE_MESSAGING_TOKEN: Claude Code sets this itself, for its own commands
            !keep.contains(n) && n != "CLAUDE_CODE_MESSAGING_TOKEN" && re!(r"^[A-Za-z_][A-Za-z0-9_]*$").is_match(n)
                && (secret_value(v) || secret_name(n) && !v.is_empty() && !not_secret(h, n, v))
        })
        .map(|(n, _)| n.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

// ---- keys in text ----

struct Patterns {
    kinds: Vec<(String, Regex)>,
    assign: Regex,
    not_keys: Regex,
    placeholder: Regex,
    code: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let d: Value = serde_json::from_str(include_str!("../../src/secret-patterns.json")).unwrap();
        let build = |p: &Value, caseless: bool| RegexBuilder::new(p.as_str().unwrap()).case_insensitive(caseless).build().unwrap();
        Patterns {
            kinds: d["kinds"].as_array().unwrap().iter().map(|k| (k["kind"].as_str().unwrap().into(), build(&k["re"], k["flags"] == "i"))).collect(),
            assign: build(&d["assign"], true),
            not_keys: build(&d["notKeys"], true),
            placeholder: build(&d["placeholder"], true),
            code: build(&d["code"], false),
        }
    })
}

fn entropy(s: &str) -> f64 {
    let mut n: HashMap<char, f64> = HashMap::new();
    for c in s.chars() {
        *n.entry(c).or_default() += 1.0;
    }
    let len = s.chars().count() as f64;
    -n.values().map(|c| c / len * (c / len).log2()).sum::<f64>()
}

fn random_looking(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_digit()) && s.chars().any(|c| c.is_ascii_alphabetic()) && entropy(s) >= 2.8 && !patterns().placeholder.is_match(s)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub kind: String,
}

/// Secrets to look for as they are, e.g. the ones in your env variables: (value, name)
pub type Known = Vec<(String, String)>;

/// The secrets in the text, in order, not overlapping (byte offsets).
pub fn find(text: &str, known: &[(String, String)]) -> Vec<Hit> {
    let p = patterns();
    let mut hits: Vec<Hit> = vec![];
    for (value, name) in known {
        hits.extend(text.match_indices(value.as_str()).map(|(i, m)| Hit { start: i, end: i + m.len(), kind: name.clone() }));
    }
    for (kind, re) in &p.kinds {
        for c in re.captures_iter(text) {
            let whole = c.get(0).unwrap();
            let m = c.get(1).unwrap_or(whole);
            let s = m.as_str();
            let skip = match kind.as_str() {
                "private key" => s.replace("\\n", "").chars().filter(|c| !c.is_whitespace()).count() < 80 || s.contains("..."),
                "password in a URL" => {
                    let user = &text[whole.start() + 3..m.start() - 1];
                    p.placeholder.is_match(s) || p.code.is_match(s) || s == user || ["password", "postgres"].contains(&s.to_lowercase().as_str())
                }
                "Slack token" => p.placeholder.is_match(s),
                _ => !random_looking(s),
            };
            if !skip {
                hits.push(Hit { start: m.start(), end: m.end(), kind: kind.clone() });
            }
        }
    }
    // NAME=value, "name": "value", name: value; what comes before the name counts too (public_key)
    for c in p.assign.captures_iter(text) {
        let whole = c.get(0).unwrap();
        let (g, m) = (3..=5).find_map(|g| c.get(g).map(|m| (g, m))).unwrap();
        let (s, word) = (m.as_str(), c[1].to_lowercase());
        let from = text[..whole.start()].char_indices().rev().nth(39).map_or(0, |(i, _)| i);
        if p.not_keys.is_match(&text[from..whole.start()]) || p.code.is_match(s) || !random_looking(s) {
            continue;
        }
        let password = word.starts_with("pass");
        let len = s.chars().count();
        if s.contains(' ') || len < if password { 8 } else { 16 } {
            continue;
        }
        if g == 5 && c[2].contains(' ') && len < 20 {
            continue; // unquoted, with spaces: more likely code than a value
        }
        hits.push(Hit { start: m.start(), end: m.end(), kind: if password { "password".into() } else if word.contains("key") { format!("secret {word}") } else { word } });
    }
    hits.sort_by_key(|h| (h.start, std::cmp::Reverse(h.end)));
    let mut out: Vec<Hit> = vec![];
    for h in hits {
        match out.last_mut() {
            Some(l) if h.start < l.end => l.end = l.end.max(h.end),
            _ => out.push(h),
        }
    }
    out
}

pub fn tag(kind: &str) -> String {
    format!("[hidden by Secret Guard: {kind}]")
}

pub fn has_tag(text: &str) -> bool {
    re!(r"\[hidden by Secret Guard: [\w .-]+\]").is_match(text)
}

/// The text with its secrets replaced by a tag, and the kinds that were in it.
pub fn redact(text: &str, known: &[(String, String)]) -> (String, Vec<String>) {
    let (mut out, mut at, mut kinds) = (String::new(), 0, vec![]);
    for h in find(text, known) {
        out.push_str(&text[at..h.start]);
        out.push_str(&tag(&h.kind));
        at = h.end;
        kinds.push(h.kind);
    }
    out.push_str(&text[at..]);
    (out, kinds)
}

/// The variables in the text of a .env file.
pub fn env_file(text: &str) -> Env {
    let mut out: Env = vec![];
    for c in re!(r#"(?m)^[ \t]*(?:export[ \t]+)?([A-Za-z_]\w*)[ \t]*=[ \t]*("[^"\n]*"|'[^'\n]*'|[^\n]*)"#).captures_iter(text) {
        let v = c[2].trim();
        let quoted = v.len() >= 2 && v.starts_with(['\'', '"']) && v.ends_with(&v[..1]);
        let v = if quoted { v[1..v.len() - 1].to_string() } else { re!(r"\s+#.*$").replace(v, "").into_owned() };
        out.retain(|(n, _)| *n != c[1]);
        out.push((c[1].to_string(), v));
    }
    out
}

pub fn is_env_file(name: &str) -> bool {
    (name == ".env" || name.starts_with(".env.")) && !is_sample(name)
}

/// The secrets in the env variables and in the project's .env files, so that a script printing one
/// is caught whatever it looks like. Short and plain words are left out: they'd match anywhere.
pub fn known_values(h: &Host, cwd: &str, keep: &[String]) -> Known {
    let mut sources = vec![h.env.clone()];
    let mut folder = h.norm(cwd);
    for _ in 0..4 {
        // this folder and up to the top of the project
        let mut names: Vec<String> = std::fs::read_dir(h.fs(&folder)).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into()).filter(|n: &String| is_env_file(n)).collect()).unwrap_or_default();
        names.sort();
        for n in names.iter().take(10) {
            sources.extend(h.read(&format!("{folder}/{n}"), 200_000).map(|t| env_file(&t)));
        }
        if h.exists(&format!("{folder}/.git")) {
            break;
        }
        match folder.rsplit_once('/') {
            Some((up, _)) if !up.is_empty() && !up.ends_with(':') => folder = up.to_string(),
            _ => break,
        }
    }
    let (mut out, mut seen): (Known, HashSet<String>) = (vec![], HashSet::new());
    for src in &sources {
        let names = secret_vars(h, src, keep);
        for (n, v) in src {
            if names.contains(n) && v.len() >= 8 && random_looking(v) && seen.insert(v.clone()) {
                out.push((v.clone(), n.clone()));
            }
        }
    }
    out
}

// ---- keys you chose to send anyway ----

fn digest(secret: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(secret.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn read_marks(file: &Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Remember these secrets for this tab, as hashes, in `.allowed` (send) or `.asked` (warned about).
pub fn mark(file: &Path, secrets: &[&str]) {
    let mut d = read_marks(file);
    for s in secrets {
        d.insert(digest(s), json!(now()));
    }
    let _ = crate::paths::write_atomic(file, Value::Object(d).to_string().as_bytes());
}

pub fn marked(file: &Path, secrets: &[&str], within: Option<f64>) -> bool {
    let d = read_marks(file);
    secrets.iter().all(|s| d.get(&digest(s)).and_then(Value::as_f64).is_some_and(|t| within.is_none_or(|w| now() - t < w)))
}

// ---- git ----

/// "file:line: kind" for the secrets in a diff's added lines.
pub fn scan_diff(h: &Host, diff: &str) -> Vec<String> {
    let mut files: Vec<(String, Vec<(usize, &str)>)> = vec![];
    let (mut name, mut n, mut header): (Option<String>, usize, bool) = (None, 0, false);
    for line in diff.split('\n') {
        if line.starts_with("diff --git ") {
            (name, header) = (None, true);
        } else if header && line.starts_with("+++ ") {
            let f = line[4..].trim().trim_matches('"');
            name = (f != "/dev/null").then(|| f.strip_prefix("b/").unwrap_or(f).to_string());
        } else if line.starts_with("@@") {
            n = re!(r"^@@ -\S+ \+(\d+)").captures(line).and_then(|c| c[1].parse().ok()).unwrap_or(0);
            header = false;
        } else if let (Some(f), false, Some(added)) = (&name, header, line.strip_prefix('+')) {
            match files.iter_mut().find(|(x, _)| x == f) {
                Some((_, l)) => l.push((n, added)),
                None => files.push((f.clone(), vec![(n, added)])),
            }
            n += 1;
        }
    }
    let mut out = vec![];
    for (name, lines) in files {
        let text = lines.iter().map(|(_, t)| *t).collect::<Vec<_>>().join("\n");
        let mut found: Vec<(usize, String)> = find(&text, &[]).into_iter().map(|x| (text[..x.start].matches('\n').count(), x.kind)).collect();
        if is_env_file(base(&name)) {
            let values = env_file(&text);
            for v in secret_vars(h, &values, &[]) {
                if values.iter().any(|(k, x)| *k == v && !patterns().placeholder.is_match(x)) {
                    found.push((0, format!("value of {v}")));
                }
            }
        }
        out.extend(found.into_iter().map(|(i, kind)| format!("{name}:{}: {kind}", lines[i].0)));
    }
    unique(out)
}

pub fn unique(v: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

const DIFF: [&str; 9] = ["-c", "core.quotepath=off", "diff", "-U0", "--no-color", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/"];
const LIMIT: Duration = Duration::from_secs(8);

/// Staged changes; `everything`: every change, as after `git add -A`. None if git couldn't say in time.
pub fn scan_staged(h: &Host, cwd: &str, everything: bool) -> Option<Vec<String>> {
    let mut found = scan_diff(h, &h.git(cwd, &[&DIFF[..], &["--cached"]].concat(), None, LIMIT)?);
    if everything {
        match scan_unstaged(h, cwd) {
            Some(more) => found.extend(more),
            None if found.is_empty() => return None,
            None => {}
        }
    }
    Some(unique(found))
}

fn scan_unstaged(h: &Host, cwd: &str) -> Option<Vec<String>> {
    let mut found = scan_diff(h, &h.git(cwd, &DIFF, None, LIMIT)?);
    let top = h.git(cwd, &["rev-parse", "--show-toplevel"], None, LIMIT)?;
    let top = if top.trim().is_empty() { cwd.to_string() } else { h.norm(top.trim()) };
    for f in h.git(&top, &["ls-files", "-z", "--others", "--exclude-standard"], None, LIMIT)?.split('\0').filter(|f| !f.is_empty()).take(2000) {
        let p = format!("{top}/{f}");
        if !h.fs(&p).metadata().is_ok_and(|m| m.is_file() && m.len() < 1_000_000) {
            continue;
        }
        if let Some(body) = h.read(&p, 1_000_000).filter(|b| !b.contains('\0')) {
            let added: Vec<String> = body.split('\n').map(|l| format!("+{l}")).collect();
            found.extend(scan_diff(h, &format!("diff --git \n+++ b/{f}\n@@ -0,0 +1 @@\n{}", added.join("\n"))));
        }
    }
    Some(found)
}

/// Commits no remote has yet, or the ones `revs` names.
pub fn scan_push(h: &Host, cwd: &str, revs: Option<&[&str]>) -> Option<Vec<String>> {
    let args = [&["-c", "core.quotepath=off", "log", "-p", "--format="], &DIFF[3..], revs.unwrap_or(&["HEAD", "--not", "--remotes"]), &["--"]].concat();
    Some(scan_diff(h, &h.git(cwd, &args, None, Duration::from_secs(10))?))
}

/// `--scan --staged | --push [the ref lines git gives a pre-push hook]`: the check in a repo's git hooks.
/// Says where a key is and what kind, never the key itself. Returns the exit code.
pub fn check_repo(args: &[String], refs: &str) -> i32 {
    let h = Host::here();
    let cwd = h.norm(&std::env::current_dir().unwrap_or_default().to_string_lossy());
    let has = |a: &str| args.iter().any(|x| x == a);
    let (verb, found) = if has("--staged") {
        ("commit", scan_staged(&h, &cwd, has("--all")))
    } else {
        let refs: Vec<Vec<&str>> = refs.lines().map(|l| l.split_whitespace().collect()).collect();
        let mut found = if refs.is_empty() { scan_push(&h, &cwd, None) } else { Some(vec![]) };
        let mut failed = false;
        let real = |id: &str| !id.trim_matches('0').is_empty();
        for r in refs.iter().filter(|r| r.len() == 4 && real(r[1])) {
            // git's pre-push lines: local ref, its commit, remote ref, its commit
            let known = real(r[3]) && h.git(&cwd, &["cat-file", "-t", r[3]], None, LIMIT).is_some_and(|t| !t.trim().is_empty());
            let mut revs = vec![r[1], "--not"];
            if known {
                revs.push(r[3]);
            }
            revs.push("--remotes");
            match scan_push(&h, &cwd, Some(&revs)) {
                Some(more) => found.get_or_insert_default().extend(more),
                None => failed = true,
            }
        }
        // what was found counts, even if another branch couldn't be checked
        found = found.filter(|f| !failed || !f.is_empty());
        ("push", found)
    };
    match found {
        // e.g. a huge first push: not a reason to stop your work
        None => {
            eprintln!("Secret Guard couldn't check this for keys, so it went ahead unchecked.");
            0
        }
        Some(f) if f.is_empty() => 0,
        Some(f) => {
            eprintln!("Secret Guard stopped this {verb}: it contains what looks like keys or passwords.");
            for l in unique(f).iter().take(20) {
                eprintln!("  {l}");
            }
            eprintln!("Take them out (a key already pushed should be replaced). Not real keys? git {verb} --no-verify");
            1
        }
    }
}

/// `--guard …` and `--scan …`, for the hooks; None for anything else.
pub fn helper(args: &[String]) -> Option<i32> {
    match args.first().map(String::as_str) {
        Some("--guard") => Some(crate::guard::run(&args[1..])),
        Some("--scan") => {
            use std::io::{IsTerminal, Read};
            let mut refs = String::new();
            if args.iter().any(|a| a == "--push") && !std::io::stdin().is_terminal() {
                let _ = std::io::stdin().read_to_string(&mut refs);
            }
            Some(check_repo(&args[1..], &refs))
        }
        _ => None,
    }
}

#[cfg(test)]
mod git_tests {
    use super::*;

    #[test]
    fn a_failing_git_is_not_a_clean_one() {
        let d = tempfile::tempdir().unwrap();
        let h = Host::here();
        let cwd = h.norm(&d.path().to_string_lossy());
        assert!(h.git(&cwd, &["init", "-q"], None, LIMIT).is_some());
        std::fs::write(d.path().join("a.txt"), "hello").unwrap();
        assert_eq!(scan_staged(&h, &cwd, true), Some(vec![]));
        std::fs::write(d.path().join(".git/index"), "junk").unwrap();
        assert_eq!(scan_staged(&h, &cwd, false), None);
        assert_eq!(scan_push(&h, &cwd, Some(&["1111111111111111111111111111111111111111"])), None);
    }
}
