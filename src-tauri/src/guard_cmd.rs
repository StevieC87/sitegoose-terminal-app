//! Would this command show a secret file? Reads a command line the way a shell would, well enough
//! for the ones AI tools write. Ported from the Linux app's `secret-guard.py`; the PowerShell part is
//! this app's own.

use crate::guard_files::*;
use crate::host::{base, Host};
use crate::re;
use crate::secrets::{scan_push, scan_staged, unique};
use std::time::Duration;

/// programs that take a secret file without printing it
const HARMLESS: [&str; 45] = [
    "ls", "test", "[", "[[", "stat", "rm", "chmod", "chown", "touch", "mkdir", "echo", "printf", "cd", "find", "du", "ssh", "scp", "sftp", "rsync", "ssh-add", "ssh-keygen", "source", ".",
    "docker", "docker-compose", "podman", "npm", "npx", "pnpm", "yarn", "bun", "gh", "wc", "file", "export", "realpath", "dirname", "basename", "sitegoose-key", "icacls", "attrib", "where",
    "which", "winget", "explorer",
];
const GIT_SHOWS: [&str; 8] = ["show", "diff", "cat-file", "blame", "log", "grep", "stash", "archive"];
const SHELLS: [&str; 5] = ["bash", "sh", "zsh", "dash", "eval"];
const WRAPPERS: [&str; 20] = ["sudo", "env", "command", "time", "nohup", "nice", "xargs", "exec", "builtin", "timeout", "then", "do", "else", "if", "while", "until", "!", "{", "(", "$("];
const DUMPS_ENV: [&str; 5] = ["env", "printenv", "set", "declare", "typeset"];
const GREPS: [&str; 4] = ["grep", "egrep", "fgrep", "rg"];

fn interpreter(p: &str) -> bool {
    re!(r"^(python[\d.]*|py|node|deno|perl|ruby|php)$").is_match(p)
}

fn dumps_env_in_code(t: &str) -> bool {
    re!(r"(log|dir|print|stringify|dumps|puts|p|dict)\s*\(?\s*(process\.env|os\.environ|ENV)\s*[),;]?").is_match(t)
}

/// quoted words in a one-line script
fn in_code(t: &str) -> Vec<String> {
    let mut out = vec![];
    let b: Vec<char> = t.chars().collect();
    let quote = |c: char| "\"'`".contains(c);
    let mut i = 0;
    while i < b.len() {
        if quote(b[i]) {
            let n = b[i + 1..].iter().take_while(|c| !quote(**c) && !c.is_whitespace()).count();
            if n > 0 && b.get(i + 1 + n).is_some_and(|c| quote(*c)) {
                out.push(b[i + 1..i + 1 + n].iter().collect());
                i += n + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Commands whose output is a secret, or a program's whole environment.
fn prints_secret(line: &str) -> bool {
    if re!(r"(?i)^(gh auth (token|status\b.*(\s-t\b|--show-token))|aws configure (get \S*(secret|token|key)|export-credentials)|aws secretsmanager get-secret-value|gcloud auth (\S+ )?print-\S*token|secret-tool lookup|pass show|op read|kubectl get secrets?\b.*(-o|--output)|heroku config\b|vault (read|kv get)|(docker|podman)\b.*\s(exec|run)\s.*\s(env|printenv)$|ps\s+(-\S+\s+)*[axuw]*e[axuw]*$|security (find-(generic|internet)-password\b.*\s-\w*[gw]|dump-keychain\b.*\s-\w*d))").is_match(line) {
        return true;
    }
    // "… config" shows the values filled in, unless only names are asked for
    if re!(r"(?i)^(docker compose|docker-compose|podman compose)\b.*\sconfig\b").is_match(line) {
        let rest = re!(r"(?i)\sconfig\b").find_iter(line).last().map_or("", |m| &line[m.end()..]);
        return !re!(r"(?i)--(services|images|volumes|quiet|no-interpolate)").is_match(rest);
    }
    re!(r"(?i)^(docker|podman) (container )?inspect\b").is_match(line) && !re!(r"(-f|--format)").is_match(line)
}

struct Heredoc {
    start: usize,
    end: usize,
    quoted: bool,
    rest: String,
    body: String,
}

/// `<<WORD … WORD` blocks.
fn heredocs(cmd: &str) -> Vec<Heredoc> {
    let mut out: Vec<Heredoc> = vec![];
    for c in re!(r#"<<-?[ \t]*(?:'(\w+)'|"(\w+)"|(\w+))([^\n]*)\n"#).captures_iter(cmd) {
        let m = c.get(0).unwrap();
        if cmd[..m.start()].ends_with('<') || out.last().is_some_and(|l| m.start() < l.end) {
            continue;
        }
        let word = c.get(1).or(c.get(2)).or(c.get(3)).unwrap().as_str();
        let mut at = m.end();
        for line in cmd[m.end()..].split_inclusive('\n') {
            let t = line.trim_start_matches([' ', '\t']);
            if let Some(after) = t.strip_prefix(word) {
                let a = after.trim_start_matches([' ', '\t']);
                if a.is_empty() || a.starts_with(['\n', ')', '\r']) {
                    let end = at + line.len() - a.len();
                    out.push(Heredoc { start: m.start(), end, quoted: c.get(3).is_none(), rest: c[4].to_string(), body: cmd[m.end()..at].to_string() });
                    break;
                }
            }
            at += line.len();
        }
    }
    out
}

fn without_heredocs(cmd: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for d in heredocs(cmd) {
        out.push_str(&cmd[at..d.start]);
        out.push_str(&d.rest);
        out.push('\n');
        at = d.end;
    }
    out + &cmd[at..]
}

/// The command with each $(…) and `…` taken out, and the commands that were in them.
fn substitutions(cmd: &str, quotes: bool) -> (String, Vec<String>) {
    let c: Vec<char> = cmd.chars().collect();
    let (mut out, mut inner) = (String::new(), vec![]);
    let (mut i, mut single, mut double) = (0, false, false);
    while i < c.len() {
        let x = c[i];
        if x == '\\' && !single {
            out.extend(&c[i..(i + 2).min(c.len())]);
            i += 2;
            continue;
        }
        if quotes && x == '\'' && !double {
            single = !single;
        } else if quotes && x == '"' && !single {
            double = !double;
        } else if let (false, '`', Some(n)) = (single, x, c[i + 1..].iter().position(|y| *y == '`')) {
            inner.push(c[i + 1..i + 1 + n].iter().collect());
            i += n + 2;
            out.push('_');
            continue;
        } else if !single && x == '$' && c.get(i + 1) == Some(&'(') {
            let (mut depth, mut end) = (1, i + 2);
            while end < c.len() && depth > 0 {
                depth += match c[end] {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                end += 1;
            }
            inner.push(c[i + 2..if depth == 0 { end - 1 } else { end }].iter().collect());
            i = end;
            out.push('_');
            continue;
        }
        out.push(x);
        i += 1;
    }
    (out, inner)
}

/// The words of a command line as a POSIX shell splits them, runs of ();<>|& as words of their own.
/// None if its quotes don't pair up.
fn split_words(s: &str) -> Option<Vec<String>> {
    let punct = |c: char| "();<>|&".contains(c);
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut w = String::new();
        if punct(c[i]) {
            while i < c.len() && punct(c[i]) {
                w.push(c[i]);
                i += 1;
            }
        } else {
            while i < c.len() && !c[i].is_whitespace() && !punct(c[i]) {
                match c[i] {
                    '\'' => {
                        let n = c[i + 1..].iter().position(|x| *x == '\'')?;
                        w.extend(&c[i + 1..i + 1 + n]);
                        i += n + 2;
                    }
                    '"' => {
                        i += 1;
                        while *c.get(i)? != '"' {
                            if c[i] == '\\' && matches!(c.get(i + 1)?, '"' | '\\') {
                                i += 1;
                            }
                            w.push(c[i]);
                            i += 1;
                        }
                        i += 1;
                    }
                    '\\' => {
                        w.push(*c.get(i + 1)?);
                        i += 2;
                    }
                    x => {
                        w.push(x);
                        i += 1;
                    }
                }
            }
        }
        out.push(w);
    }
    Some(out)
}

/// The simple commands in a command line, as word lists.
fn segments(cmd: &str) -> Option<Vec<Vec<String>>> {
    let mut out: Vec<Vec<String>> = vec![vec![]];
    for w in split_words(&cmd.replace("\\\n", " ").replace('\n', " ; "))? {
        if re!(r"^([();|&]+|[<>]\()$").is_match(&w) {
            out.push(vec![]);
        } else {
            out.last_mut().unwrap().push(w);
        }
    }
    out.retain(|s| !s.is_empty());
    Some(out)
}

/// Quotes that don't pair up: fall back to plain words.
fn segments_or_words(cmd: &str) -> Vec<Vec<String>> {
    segments(cmd).unwrap_or_else(|| re!(r"[;|&\n]+").split(cmd).map(|s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>()).filter(|s| !s.is_empty()).collect())
}

/// Values of --name=x and --name x.
fn options(args: &[String], name: &str) -> Vec<String> {
    let eq = format!("{name}=");
    args.iter().filter_map(|a| a.strip_prefix(&eq).map(str::to_string)).chain(args.windows(2).filter(|w| w[0] == name).map(|w| w[1].clone())).collect()
}

fn any(args: &[String], r: &regex::Regex) -> bool {
    args.iter().any(|a| r.is_match(a))
}

fn names_only(args: &[String]) -> bool {
    any(args, re!(r"^(-[a-zA-Z]*[lLcq]|--files-with|--count|--quiet)"))
}

/// rg's options that take a value
const RG_VALUE: &str = "ABCEMTdefgjmrt";
const RG_VALUES: [&str; 35] = [
    "--after-context", "--before-context", "--context", "--encoding", "--max-columns", "--type-not", "--max-depth", "--maxdepth", "--regexp", "--file", "--glob", "--iglob", "--threads",
    "--max-count", "--replace", "--type", "--color", "--colors", "--sort", "--sortr", "--engine", "--pre", "--pre-glob", "--max-filesize", "--ignore-file", "--type-add", "--type-clear",
    "--context-separator", "--field-context-separator", "--field-match-separator", "--path-separator", "--dfa-size-limit", "--regex-size-limit", "--hostname-bin", "--hyperlink-format",
];

/// A secret file that rg would print lines of: it searches folders without being asked to.
fn rg_secret(h: &Host, args: &[String], cwd: &str, piped: bool) -> Option<String> {
    let (mut words, mut flags, mut values): (Vec<String>, Vec<String>, Vec<(String, String)>) = (vec![], vec![], vec![]);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        i += 1;
        if a == "--" {
            words.extend_from_slice(&args[i..]);
            break;
        }
        let (name, given) = if a.starts_with("--") {
            let (n, v) = a.split_once('=').map_or((a, None), |(n, v)| (n, Some(v.to_string())));
            if !RG_VALUES.contains(&n) {
                flags.push(n.into());
                continue;
            }
            (n.to_string(), v)
        } else if a.starts_with('-') && a.len() > 1 {
            let at = a[1..].find(|c| RG_VALUE.contains(c)).map(|n| n + 1);
            flags.extend(a[1..at.unwrap_or(a.len())].chars().map(|c| format!("-{c}")));
            let Some(at) = at else { continue };
            let v = &a[at + 1..];
            (format!("-{}", &a[at..at + 1]), Some(v.trim_start_matches('=').to_string()).filter(|_| !v.is_empty()))
        } else {
            words.push(a.into());
            continue;
        };
        let value = given.unwrap_or_else(|| {
            i += 1;
            args.get(i - 1).cloned().unwrap_or_default()
        });
        values.push((name, value));
    }
    let flag = |f: &[&str]| flags.iter().filter(|x| f.contains(&x.as_str())).count();
    if flag(&["-l", "-c", "-q", "--files", "--files-with-matches", "--files-without-match", "--count", "--count-matches", "--quiet"]) > 0 {
        return None; // names or counts only
    }
    let value = |n: &[&str]| values.iter().filter(|(x, _)| n.contains(&x.as_str())).map(|(_, v)| v.clone()).collect::<Vec<_>>();
    if value(&["-e", "-f", "--regexp", "--file"]).is_empty() {
        if words.is_empty() {
            return None;
        }
        words.remove(0); // the first word is what to look for
    }
    words.retain(|w| w != "-" && !stream_number(h, w, cwd));
    if words.is_empty() {
        if piped {
            return None; // searches what's piped in
        }
        words.push(".".into());
    }
    let dirs = words.iter().flat_map(|w| if w.contains(['*', '?', '[']) { glob(h, &h.join(cwd, w)) } else { vec![w.clone()] });
    let unrestricted = flag(&["-u", "--unrestricted"]);
    let hidden = unrestricted > 1 || flag(&["-.", "--hidden"]) > 0;
    let everything = unrestricted > 0 || flag(&["--no-ignore", "--no-ignore-vcs"]) > 0;
    let globs = value(&["-g", "--glob", "--iglob"]);
    let only: Vec<String> = globs.iter().filter(|g| !g.starts_with('!')).flat_map(|g| braces(g)).collect();
    let skip: Vec<String> = globs.iter().filter_map(|g| g.strip_prefix('!')).flat_map(braces).map(|g| g.trim_end_matches('/').to_string()).collect();
    let yaml = |t: &str| if t == "yml" { "yaml".to_string() } else { t.to_string() };
    let types: Vec<String> = value(&["-t", "--type"]).iter().map(|t| yaml(t)).collect();
    let fits = |rel: &str, g: &str| {
        if g.contains('/') {
            matches(&format!("/{rel}"), &format!("*/{}", g.trim_start_matches('/').replace("**/", "*")), h.fold)
        } else {
            matches(base(rel), g, h.fold)
        }
    };
    for d in dirs {
        let top = h.join(cwd, &d);
        let mut maybe = vec![];
        for hit in folder_secrets(h, &[d], cwd, &[], 500) {
            let rel = hit.strip_prefix(top.as_str()).unwrap_or(&hit).trim_start_matches('/');
            let parts: Vec<&str> = rel.split('/').collect();
            let (name, folders) = parts.split_last()?;
            let asked = only.iter().any(|g| fits(rel, g)); // a file -g asks for is searched even if hidden or ignored
            if !only.is_empty() && !asked || skip.iter().any(|g| fits(rel, g) || parts.iter().any(|p| matches(p, g, h.fold))) {
                continue;
            }
            let ext = yaml(name.trim_start_matches('.').rsplit_once('.').map_or("", |x| x.1));
            if !types.is_empty() && !types.contains(&"all".into()) && !types.contains(&ext) {
                continue;
            }
            if !hidden && (folders.iter().any(|p| p.starts_with('.')) || name.starts_with('.') && !asked) {
                continue;
            }
            if everything || asked {
                return Some(hit);
            }
            maybe.push(hit);
        }
        if let Some(hit) = not_ignored(h, maybe, if h.is_dir(&top) { &top } else { cwd }).into_iter().next() {
            return Some(hit);
        }
    }
    None
}

/// The 2 of 2>/dev/null, which the splitting leaves behind as a word.
fn stream_number(h: &Host, w: &str, cwd: &str) -> bool {
    !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) && !h.exists(&h.join(cwd, w))
}

/// What `wsl …` runs inside Linux, as commands to check here: its home folder and drives in our terms.
fn wsl_command(h: &Host, args: &[String], cwd: &str) -> (Vec<String>, String) {
    let (mut i, mut at) = (0, cwd.to_string());
    while i < args.len() && (args[i].starts_with('-') || args[i] == "~") {
        let a = args[i].as_str();
        i += 1;
        if ["--", "-e", "--exec"].contains(&a) {
            break;
        }
        if a == "--cd" && i < args.len() {
            at = h.join(cwd, &wsl_paths(&args[i]));
        }
        if ["-d", "--distribution", "--distribution-id", "-u", "--user", "--cd", "--shell-type"].contains(&a) {
            i += 1;
        }
    }
    let rest = &args[i.min(args.len())..];
    // wsl hands the words to a shell, so a quoted "cat .env" is a command too
    let quoted = rest.iter().map(|w| if re!(r"^[<>]+$").is_match(w) { w.clone() } else { posix_quote(w) }).collect::<Vec<_>>().join(" ");
    (vec![wsl_paths(&quoted), wsl_paths(&rest.join(" "))], at)
}

fn wsl_paths(s: &str) -> String {
    let s = re!(r#"(^|[\s'"=:@])/(?:home/[^/\s]+|root)/"#).replace_all(s, "$1~/");
    re!(r#"(^|[\s'"=:@])/mnt/([a-z])/"#).replace_all(&s, "$1/$2/").into_owned()
}

/// grep -r over a folder prints matches from its .env files too.
fn recursive_grep(h: &Host, prog: &str, args: &[String], cwd: &str) -> Option<String> {
    if prog == "git" && args.iter().any(|a| a == "grep") {
        // looks in tracked files only
        let mut a = vec!["ls-files", "-z", "--"];
        a.extend(args.iter().skip_while(|a| *a != "--").skip(1).map(String::as_str));
        return h.git(cwd, &a, None, Duration::from_secs(2))?.split('\0').filter(|f| !f.is_empty()).find_map(|f| secret_path(h, f, cwd));
    }
    if !GREPS[..3].contains(&prog) || !any(args, re!(r"^(-[a-zA-Z]*[rR]|--recursive)")) || names_only(args) {
        return None;
    }
    let (skip, only, skip_dirs) = (options(args, "--exclude"), options(args, "--include"), options(args, "--exclude-dir"));
    let words: Vec<String> = args.iter().enumerate().filter(|(n, a)| !a.starts_with('-') && !(*n > 0 && ["--exclude", "--include", "--exclude-dir"].contains(&args[n - 1].as_str())) && !stream_number(h, a, cwd)).map(|(_, a)| a.clone()).collect();
    let dirs = if words.len() > 1 { words[1..].to_vec() } else { vec![".".into()] };
    folder_secrets(h, &dirs, cwd, &skip_dirs, 500).into_iter().find(|hit| {
        let b = base(hit);
        !skip.iter().any(|x| matches(b, x, h.fold)) && (only.is_empty() || only.iter().any(|x| matches(b, x, h.fold)))
    })
}

/// A secret file that find would hand to another command.
fn find_secret(h: &Host, args: &[String], cwd: &str) -> Option<String> {
    let mut named = false;
    for n in 0..args.len().saturating_sub(1) {
        let a = args[n].as_str();
        if ["-name", "-iname", "-path", "-wholename"].contains(&a) {
            named = true;
            if n > 0 && ["!", "-not"].contains(&args[n - 1].as_str()) {
                continue;
            }
            if let Some(hit) = secret_path(h, &args[n + 1].replace('*', ""), cwd).or_else(|| secret_in(h, &args[n + 1], cwd)) {
                return Some(hit);
            }
        }
        named = named || ["-regex", "-iregex"].contains(&a);
    }
    if named {
        return None;
    }
    let mut dirs: Vec<String> = args.iter().take_while(|a| !a.starts_with(['-', '!', '('])).cloned().collect();
    if dirs.is_empty() {
        dirs.push(".".into());
    }
    folder_secrets(h, &dirs, cwd, &[], 1).into_iter().next()
}

/// A secret file whose name these commands print (find, ls, echo), for another command to open.
fn names_secret(h: &Host, segs: &[Vec<String>], cwd: &str) -> Option<String> {
    segs.iter().find_map(|w| match w[0].as_str() {
        "find" => find_secret(h, &w[1..], cwd),
        "ls" | "echo" | "printf" => w[1..].iter().find_map(|x| secret_in(h, x, cwd)),
        _ => None,
    })
}

/// A program's name without its folder or .exe.
fn program(h: &Host, w: &str) -> String {
    let w = if h.windows { w.replace('\\', "/") } else { w.to_string() };
    let b = if base(&w).is_empty() { w.as_str() } else { base(&w) };
    if h.windows { b.to_lowercase().trim_end_matches(".exe").trim_end_matches(".cmd").to_string() } else { b.to_string() }
}

fn assignment(w: &str) -> bool {
    re!(r"^[A-Za-z_]\w*=").is_match(w)
}

/// The secret file a command would show, or None.
pub fn check_command(h: &Host, cmd: &str, cwd: &str, depth: u32) -> Option<String> {
    if depth > 5 {
        // nobody nests this deep by accident: any mention of a secret file counts
        return re!(r#"[\s;|&()<>'"`$]+"#).split(cmd).find_map(|w| secret_in(h, w, cwd));
    }
    // text fed in with << is data, unless a shell or interpreter runs it
    for d in heredocs(cmd) {
        let line = &cmd[cmd[..d.start].rfind('\n').map_or(0, |i| i + 1)..d.start];
        let runs: Vec<String> = re!(r"[\s;|&()]+").split(line).map(|w| base(w).to_string()).collect();
        let mut inner = if d.quoted { vec![] } else { substitutions(&d.body, false).1 };
        if runs.iter().any(|r| SHELLS.contains(&r.as_str())) {
            inner.push(d.body.clone());
        }
        if let Some(hit) = inner.iter().find_map(|c| check_command(h, c, cwd, depth + 1)) {
            return Some(hit);
        }
        if runs.iter().any(|r| interpreter(r)) {
            if let Some(hit) = in_code(&d.body).iter().find_map(|w| secret_in(h, w, cwd)) {
                return Some(hit);
            }
        }
    }
    let (cmd, inner) = substitutions(&without_heredocs(cmd), true);
    let mut named = None; // a secret file whose name $(…) puts into the command, as in cat $(find . -name .env)
    for c in inner {
        if let Some(hit) = check_command(h, &c, cwd, depth + 1) {
            return Some(hit);
        }
        named = named.or_else(|| segments(&c).and_then(|s| names_secret(h, &s, cwd)));
    }
    let segs = segments_or_words(&cmd);
    let mut cwd = cwd.to_string();
    // every rg in here reads a pipe, unless it's given a path
    let rg_piped = re!(r"\|&?\s*(?:\S*/)?rg\b").find_iter(&cmd).count() >= segs.iter().filter(|s| s.iter().any(|w| program(h, w) == "rg")).count();
    let mut piped: Option<String> = None; // a secret file that an earlier find, ls or echo passes on to xargs or a loop
    let mut loaded: Option<String> = None; // a .env file sourced into this shell
    let mut values: Vec<(String, String)> = vec![]; // F=.env; cat $F
    let has = |list: &[&str], w: &str| list.contains(&w);
    for words in &segs {
        let mut words = words.clone();
        for w in &words {
            if let Some((n, v)) = w.split_once('=').filter(|(_, v)| assignment(w) && !v.is_empty()) {
                if secret_in(h, v, &cwd).is_some() {
                    values.insert(0, (n.into(), v.into()));
                }
            }
        }
        if words[0] == "for" && words.iter().any(|w| w == "in") {
            for w in words.iter().skip(3) {
                if secret_in(h, w, &cwd).is_some() {
                    values.insert(0, (words[1].clone(), w.clone()));
                }
            }
        }
        if !values.is_empty() {
            for w in words.iter_mut() {
                *w = re!(r"\$\{?(\w+)\}?").replace_all(w, |c: &regex::Captures| values.iter().find(|(n, _)| *n == c[1]).map_or(c[0].to_string(), |(_, v)| v.clone())).into_owned();
            }
        }
        if let Some(l) = &loaded {
            let text = words.join(" ");
            let bare: Vec<&str> = words.iter().map(String::as_str).filter(|w| *w == "env" || !WRAPPERS.contains(w)).collect();
            let first = bare.first().copied().unwrap_or("");
            if has(&DUMPS_ENV, first) && !(has(&["env", "set"], first) && bare.len() > 1) || bare.starts_with(&["export", "-p"]) || dumps_env_in_code(&text) {
                return loaded;
            }
            if has(&["echo", "printf"], first) {
                let names = variable_names(h, l);
                if re!(r"\$\{?(\w+)").captures_iter(&text).any(|c| names.iter().any(|n| *n == c[1])) {
                    return loaded;
                }
            }
        }
        if piped.is_some() && words[0] == "xargs" {
            if let Some(to) = words[1..].iter().find(|w| !re!(r"^(-.*|\d+|\{\})$").is_match(w)) {
                let p = program(h, to);
                if !has(&HARMLESS, &p) || has(&["echo", "printf"], &p) {
                    return piped;
                }
            }
        }
        // what comes after > is written, what comes after < is read
        let (mut rest, mut i): (Vec<String>, usize) = (vec![], 0);
        while i < words.len() {
            if re!(r"^[<>&|]+$").is_match(&words[i]) && i + 1 < words.len() {
                if words[i].starts_with('<') {
                    if let Some(hit) = secret_in(h, &words[i + 1], &cwd) {
                        return Some(hit);
                    }
                }
                i += 2;
                continue;
            }
            rest.push(words[i].clone());
            i += 1;
        }
        if let (Some(p), "while", true) = (&piped, words[0].as_str(), words.iter().any(|w| w == "read")) {
            values.insert(0, (words.last().unwrap().clone(), p.clone()));
        }
        if rest.first().is_some_and(|w| w == "for") {
            continue;
        }
        let skip = rest.iter().take_while(|w| WRAPPERS.contains(&w.as_str()) || assignment(w) || re!(r"^(-\w+|\d+[smh]?)$").is_match(w)).count();
        rest.drain(..skip);
        if rest.is_empty() {
            continue;
        }
        let prog = program(h, &rest[0]);
        let p = prog.as_str();
        let mut args = rest[1..].to_vec();
        let line = format!("{prog} {}", args.join(" "));
        if prints_secret(line.trim_end()) {
            return Some(format!("the output of {}", line.trim_end().chars().take(80).collect::<String>()));
        }
        if named.is_some() && !has(&HARMLESS, p) && args.iter().any(|a| a == "_") {
            return named;
        }
        if has(&["source", "."], p) && !args.is_empty() {
            loaded = secret_in(h, &args[0], &cwd).or(loaded);
        }
        if has(&["ls", "echo", "printf"], p) {
            piped = names_secret(h, &[rest.iter().enumerate().map(|(i, w)| if i == 0 { prog.clone() } else { w.clone() }).collect()], &cwd).or(piped);
        }
        if p == "cd" && !args.is_empty() {
            cwd = h.join(&cwd, &args[0]);
            continue;
        }
        if has(&SHELLS, p) {
            if let Some(hit) = args.iter().filter(|a| a.chars().any(char::is_whitespace)).find_map(|a| check_command(h, a, &cwd, depth + 1)) {
                return Some(hit);
            }
        }
        if has(&["powershell", "pwsh"], p) {
            if let Some(hit) = args.iter().filter(|a| a.chars().any(char::is_whitespace)).find_map(|a| check_powershell(h, a, &cwd, depth + 1)) {
                return Some(hit);
            }
            continue;
        }
        if interpreter(p) {
            // python script.py --env-file .env is fine, python -c "open('.env')" isn't
            if let Some(hit) = args.iter().flat_map(|a| in_code(a)).find_map(|w| secret_in(h, &w, &cwd)) {
                return Some(hit);
            }
            let text = args.join(" ");
            if dumps_env_in_code(&text) && re!(r"dotenv|--env-file").is_match(&text) {
                return Some("every variable of a loaded .env file".into());
            }
            let reads = has(&["perl", "ruby"], p) && any(&args, re!(r"^-\w*[np]"));
            if reads || args.len() > 1 && args[0] == "-m" && has(&["json.tool", "base64", "tokenize"], &args[1]) {
                if let Some(hit) = args.iter().find_map(|a| secret_in(h, a, &cwd)) {
                    return Some(hit);
                }
            }
            continue;
        }
        if p == "wsl" {
            let (cmds, at) = wsl_command(h, &args, &cwd);
            if let Some(hit) = cmds.iter().find_map(|c| check_command(h, c, &at, depth + 1)) {
                return Some(hit);
            }
            continue;
        }
        if let Some(hit) = if p == "rg" { rg_secret(h, &args, &cwd, rg_piped) } else { recursive_grep(h, p, &args, &cwd) } {
            return Some(hit);
        }
        if p == "find" {
            let run = args.iter().position(|a| a.starts_with("-exec") || a.starts_with("-ok"));
            if run.is_some() || segs.iter().any(|w| has(&["xargs", "while"], &w[0])) {
                piped = find_secret(h, &args[..run.unwrap_or(args.len())], &cwd);
                if piped.is_some() && run.is_some_and(|r| !has(&HARMLESS, &program(h, args.get(r + 1).map_or("", |a| a)))) {
                    return piped;
                }
            }
            continue;
        }
        if has(&HARMLESS, p) || has(&GREPS, p) && (if p == "rg" { any(&args, re!(r"^(-[a-zA-Z]*[lcq]|--files-with|--count|--quiet)")) } else { names_only(&args) }) || p == "git" && !args.iter().any(|a| has(&GIT_SHOWS, a)) {
            continue;
        }
        if p == "sed" && any(&args, re!(r"^(-\w*i|--in-place)")) {
            continue; // edits the file, prints nothing
        }
        if has(&["cp", "mv", "ln", "install"], p) {
            args.pop(); // copying onto a secret file is fine, copying one elsewhere isn't
        }
        if (has(&GREPS, p) || has(&["sed", "awk", "jq", "yq"], p)) && !args.iter().any(|a| has(&["-e", "-f"], a)) {
            args = args.into_iter().filter(|a| !a.starts_with('-')).skip(1).collect(); // the first word is what to look for, not a file
        }
        let quiet = |a: &str| a.starts_with("--env-file") || a.starts_with("--exclude");
        for (n, a) in args.iter().enumerate() {
            if quiet(a) || n > 0 && has(&["--env-file", "--exclude"], &args[n - 1]) {
                continue;
            }
            if let Some(hit) = secret_in(h, a, &cwd) {
                return Some(hit);
            }
        }
    }
    None
}

// ---- PowerShell ----

/// cmdlets (and their short names) that don't print a file's contents
const PS_HARMLESS: [&str; 30] = [
    "test-path", "get-childitem", "gci", "dir", "ls", "remove-item", "ri", "rm", "del", "erase", "new-item", "ni", "set-content", "sc", "add-content", "ac", "out-file", "resolve-path", "split-path", "join-path",
    "write-output", "write-host", "echo", "get-item", "gi", "get-acl", "set-acl", "rename-item", "ren", "start-process",
];
const PS_READS: [&str; 6] = ["get-content", "gc", "cat", "type", "select-string", "sls"];

/// A PowerShell line as simple commands: split at ; | & and newlines and at brackets, quotes taken off.
fn ps_segments(cmd: &str) -> Vec<Vec<String>> {
    let c: Vec<char> = cmd.chars().collect();
    let (mut out, mut w, mut quoted): (Vec<Vec<String>>, String, bool) = (vec![vec![]], String::new(), false);
    let mut i = 0;
    while i < c.len() {
        let x = c[i];
        match x {
            '\'' | '"' => {
                i += 1;
                quoted = true;
                while i < c.len() && c[i] != x {
                    if x == '"' && c[i] == '`' {
                        i += 1;
                    }
                    w.extend(c.get(i));
                    i += 1;
                }
            }
            '`' if c.get(i + 1) == Some(&'\n') => i += 1, // the line goes on
            '`' => {
                i += 1;
                w.extend(c.get(i));
            }
            ' ' | '\t' | '\r' | ',' | '\n' | ';' | '|' | '&' | '(' | ')' | '{' | '}' => {
                if !w.is_empty() || quoted {
                    out.last_mut().unwrap().push(std::mem::take(&mut w));
                    quoted = false;
                }
                if !" \t\r,".contains(x) {
                    out.push(vec![]);
                }
            }
            _ => w.push(x),
        }
        i += 1;
    }
    if !w.is_empty() || quoted {
        out.last_mut().unwrap().push(w);
    }
    out.retain(|s| !s.is_empty());
    out
}

fn posix_quote(w: &str) -> String {
    format!("'{}'", w.replace('\'', r"'\''"))
}

/// The same question for a PowerShell (or cmd) command. Env variables can't be taken away from these
/// without skipping your permission prompt, so printing them all, or a secret one, is stopped too.
pub fn check_powershell(h: &Host, cmd: &str, cwd: &str, depth: u32) -> Option<String> {
    let cmd = &re!(r"\$\{(env:\w+)\}").replace_all(cmd, "$$$1").into_owned(); // ${env:X} is $env:X
    if re!(r"(?i)\benv:([\\/]?\*?)(['\x22]?\s*($|[|;)}\n]))|GetEnvironmentVariables\(|\bcmd(\.exe)?\s+/c\s+set\s*($|[|;\x22'])|(^|[;|&\n]\s*)set\s*$").is_match(cmd) {
        return Some("all env variables".into());
    }
    // [IO.File]::ReadAllText('.env') and friends
    if re!(r"(?i)::(Read|Open)\w*\s*\(|StreamReader").is_match(cmd) {
        if let Some(hit) = in_code(cmd).iter().find_map(|w| secret_in(h, w, cwd)) {
            return Some(hit);
        }
    }
    let mut cwd = cwd.to_string();
    let secrets = crate::secrets::secret_vars(h, &h.env, &crate::guard::config().1);
    // a secret variable anywhere in the word: "key: $env:X" prints it too
    let env_name = |w: &str| re!(r"(?i)\$env:(\w+)").captures_iter(w).map(|c| c[1].to_string()).find(|n| secrets.iter().any(|s| s.eq_ignore_ascii_case(n)));
    let segs = ps_segments(cmd);
    let mut listed: Option<String> = None; // a secret file an earlier Get-ChildItem passes on
    for words in &segs {
        let mut words = words.clone();
        // $x = Get-Content .env
        if words.len() > 2 && words[0].starts_with('$') && words[1] == "=" {
            words.drain(..2);
        }
        let p = program(h, &words[0]);
        let p = p.as_str();
        let args = &words[1..];
        let shows = ["echo", "write-output", "write-host"].contains(&p);
        // ($env:X = … at the start sets it)
        let sets = words.get(1).is_some_and(|w| w.starts_with('='));
        if let Some(n) = words.iter().skip(usize::from(sets)).take(if shows { words.len() } else { 1 }).find_map(|w| env_name(w)) {
            return Some(format!("the env variable {n}"));
        }
        let flag = |r: &regex::Regex| args.iter().any(|a| r.is_match(a));
        let option = |r: &regex::Regex| args.windows(2).find(|w| r.is_match(&w[0])).map(|w| w[1].clone());
        match p {
            "cd" | "set-location" | "sl" | "push-location" | "pushd" => {
                if let Some(d) = args.iter().find(|a| !a.starts_with('-') && !a.eq_ignore_ascii_case("/d")) {
                    cwd = h.join(&cwd, d);
                }
            }
            "get-childitem" | "gci" | "dir" | "ls" => {
                let named = option(re!(r"(?i)^-(fi|in|na)\w*$"));
                listed = match &named {
                    Some(n) => secret_path(h, &n.replace('*', ""), &cwd).or_else(|| secret_in(h, n, &cwd)),
                    None if flag(re!(r"(?i)^(-r\w*|/s)$")) => {
                        let dir = args.iter().find(|a| !a.starts_with(['-', '/'])).cloned().unwrap_or_else(|| ".".into());
                        folder_secrets(h, &[dir], &cwd, &[], 1).into_iter().next()
                    }
                    None => args.iter().find_map(|a| secret_in(h, a, &cwd)),
                };
            }
            _ if PS_READS.contains(&p) => {
                if listed.is_some() {
                    return listed;
                }
                if let Some(hit) = args.iter().find_map(|a| secret_in(h, a, &cwd)) {
                    return Some(hit);
                }
            }
            "copy-item" | "copy" | "cpi" | "cp" | "move-item" | "move" | "mi" | "mv" => {
                let from: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
                if let Some(hit) = from.iter().take(from.len().saturating_sub(1).max(1)).find_map(|a| secret_in(h, a, &cwd)) {
                    return Some(hit);
                }
            }
            _ if PS_HARMLESS.contains(&p) => {}
            // other cmdlets, and values on their own
            _ if p.contains('-') && re!(r"^[a-z]+-[a-z]+$").is_match(p) && !HARMLESS.contains(&p) => {
                if let Some(hit) = args.iter().find_map(|a| secret_in(h, a, &cwd)) {
                    return Some(hit);
                }
            }
            // an ordinary program: the same rules as in a POSIX shell
            _ => {
                let line = words.iter().map(|w| if re!(r"^[<>]+$").is_match(w) { w.clone() } else { posix_quote(w) }).collect::<Vec<_>>().join(" ");
                let line = if p == "rg" && re!(r"\|\s*rg\b").is_match(cmd) { format!("_ | rg {}", &line[posix_quote(&words[0]).len()..]) } else { line }; // it reads the pipe
                if let Some(hit) = check_command(h, &line, &cwd, depth + 1) {
                    return Some(hit);
                }
            }
        }
    }
    None
}

/// The keys a git commit or push in this command would put into the repo: "file:line: kind".
/// The second part: git failed to say for some of it.
pub fn check_git(h: &Host, cmd: &str, cwd: &str) -> (Vec<String>, bool) {
    if !re!(r"\bgit\b[^\n]*\b(commit|push)\b").is_match(cmd) {
        return (vec![], false);
    }
    let (mut cwd, mut found, mut added, mut unchecked) = (cwd.to_string(), vec![], false, false);
    let mut todo: std::collections::VecDeque<_> = segments_or_words(&without_heredocs(cmd)).into();
    let mut left = 200;
    while let Some(words) = todo.pop_front().filter(|_| left > 0) {
        left -= 1;
        let skip = words.iter().take_while(|w| WRAPPERS.contains(&w.as_str()) || assignment(w) || re!(r"^\d+[smh]?$").is_match(w)).count();
        let words = &words[skip..];
        if words.len() > 1 && ["cd", "Set-Location"].contains(&words[0].as_str()) {
            cwd = h.join(&cwd, &words[1]);
        }
        // what bash -c "…" and wsl … run comes next in line
        let prog = words.first().map_or(String::new(), |w| program(h, w));
        let mut inner = vec![];
        if prog == "wsl" {
            let (cmds, at) = wsl_command(h, &words[1..], &cwd);
            cwd = at;
            inner = segments_or_words(&cmds[usize::from(words.len() == 2)]); // one word: wsl "git commit -m x"
        } else if SHELLS.contains(&prog.as_str()) || ["powershell", "pwsh"].contains(&prog.as_str()) {
            inner = words[1..].iter().filter(|a| a.contains(char::is_whitespace)).flat_map(|a| segments_or_words(a)).collect();
        }
        for w in inner.into_iter().rev() {
            todo.push_front(w);
        }
        if words.is_empty() || program(h, &words[0]) != "git" {
            continue;
        }
        let (mut at, mut args) = (cwd.clone(), &words[1..]);
        while args.first().is_some_and(|a| a.starts_with('-')) {
            // git -C folder -c name=value …
            if args[0] == "-C" && args.len() > 1 {
                at = h.join(&at, &args[1]);
            }
            args = &args[if ["-C", "-c"].contains(&args[0].as_str()) { 2.min(args.len()) } else { 1 }..];
        }
        match args.first().map(String::as_str) {
            Some("add") => added = true, // not staged yet while we look, so look at every change
            Some("commit") => {
                // commit -a, or commit file.py: takes changes that aren't staged
                let paths = args[1..].iter().any(|a| re!(r"^(-[a-zA-Z]*a|--all|--include|--only|--$)").is_match(a) || h.exists(&h.join(&at, a)));
                match scan_staged(h, &at, added || paths) {
                    Some(keys) => found.extend(keys),
                    None => unchecked |= h.git(&at, &["rev-parse", "--git-dir"], None, Duration::from_secs(2)).is_some(),
                }
            }
            Some("push") => match scan_push(h, &at, None) {
                Some(keys) => found.extend(keys),
                None => unchecked |= h.git(&at, &["rev-parse", "--verify", "-q", "HEAD"], None, Duration::from_secs(2)).is_some(),
            },
            _ => {}
        }
    }
    (unique(found), unchecked) // without a repo, or a commit to push, git itself will refuse
}
