//! Keys kept in your system's keyring (Windows Credential Manager, the macOS Keychain, the Secret
//! Service on Linux), for commands and AI tools to use without seeing them. There is no command that
//! prints a key. When an AI tool runs it, or its output goes to a file or another program, `run` also
//! takes the key out of what the command prints.

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const HELP: &str = "Keys kept in your system keyring, for commands (and AI tools) to use without seeing them.

  sitegoose-key add NAME                      save a key (asks for it; or pipe it in)
  sitegoose-key list                          names of the saved keys
  sitegoose-key run NAME [NAME...] -- command run a command with those keys as env variables
  sitegoose-key remove NAME

There is no command that prints a key.";
/// set by the AI tools for the commands they run
const AI: [&str; 6] = ["CLAUDECODE", "GEMINI_CLI", "CODEX_CI", "CODEX_THREAD_ID", "CODEX_SANDBOX", "OPENCODE"];

pub fn valid_name(n: &str) -> bool {
    n.len() <= 100 && n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

const BAD_NAME: &str = "a name has only letters, digits and _, and doesn't start with a digit";

// ---- the keyring itself ----

#[cfg(windows)]
mod store {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn target(name: &str) -> Vec<u16> {
        wide(&format!("SiteGoose Terminal/{name}"))
    }
    fn failed() -> String {
        format!("Windows Credential Manager said no (error {})", unsafe { GetLastError() })
    }
    pub fn available() -> Result<(), String> {
        Ok(())
    }
    pub fn set(name: &str, value: &str) -> Result<(), String> {
        let (mut t, mut user) = (target(name), wide(name));
        let mut blob = value.as_bytes().to_vec();
        if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err(format!("it's too long for Windows Credential Manager ({} bytes at most)", CRED_MAX_CREDENTIAL_BLOB_SIZE));
        }
        let mut c: CREDENTIALW = unsafe { std::mem::zeroed() };
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = t.as_mut_ptr();
        c.UserName = user.as_mut_ptr();
        c.CredentialBlobSize = blob.len() as u32;
        c.CredentialBlob = blob.as_mut_ptr();
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        if unsafe { CredWriteW(&c, 0) } == 0 { Err(failed()) } else { Ok(()) }
    }
    pub fn get(name: &str) -> Result<Option<String>, String> {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                return if GetLastError() == ERROR_NOT_FOUND { Ok(None) } else { Err(failed()) };
            }
            let c = &*p;
            let v = if c.CredentialBlobSize == 0 { vec![] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec() };
            CredFree(p as *const _);
            String::from_utf8(v).map(Some).map_err(|_| "the saved key isn't text".into())
        }
    }
    pub fn remove(name: &str) -> Result<(), String> {
        unsafe {
            if CredDeleteW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0) == 0 && GetLastError() != ERROR_NOT_FOUND {
                return Err(failed());
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod store {
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
    const SERVICE: &str = "SiteGoose Terminal";
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound

    pub fn available() -> Result<(), String> {
        Ok(())
    }
    pub fn set(name: &str, value: &str) -> Result<(), String> {
        set_generic_password(SERVICE, name, value.as_bytes()).map_err(|e| e.to_string())
    }
    pub fn get(name: &str) -> Result<Option<String>, String> {
        match get_generic_password(SERVICE, name) {
            Ok(v) => String::from_utf8(v).map(Some).map_err(|_| "the saved key isn't text".into()),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn remove(name: &str) -> Result<(), String> {
        match delete_generic_password(SERVICE, name) {
            Err(e) if e.code() != NOT_FOUND => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// secret-tool (libsecret) does the talking; a key goes in through its stdin, never its arguments.
#[cfg(not(any(windows, target_os = "macos")))]
mod store {
    use super::*;

    fn tool(args: &[&str], input: Option<&str>) -> Result<(bool, Vec<u8>), String> {
        let mut c = Command::new("secret-tool").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| "it needs secret-tool: sudo apt install libsecret-tools".to_string())?;
        if let (Some(mut w), Some(i)) = (c.stdin.take(), input) {
            let _ = w.write_all(i.as_bytes());
        }
        let o = c.wait_with_output().map_err(|e| e.to_string())?;
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        if !o.status.success() && !err.is_empty() { Err(err) } else { Ok((o.status.success(), o.stdout)) }
    }
    pub fn available() -> Result<(), String> {
        let found = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("secret-tool").is_file()));
        if found { Ok(()) } else { Err("Needs secret-tool: sudo apt install libsecret-tools".into()) }
    }
    pub fn set(name: &str, value: &str) -> Result<(), String> {
        match tool(&["store", &format!("--label=SiteGoose Terminal: {name}"), "sitegoose-terminal-app", name], Some(value))? {
            (true, _) => Ok(()),
            _ => Err("the keyring didn't save it".into()),
        }
    }
    pub fn get(name: &str) -> Result<Option<String>, String> {
        let (ok, v) = tool(&["lookup", "sitegoose-terminal-app", name], None)?;
        Ok(ok.then(|| String::from_utf8_lossy(&v).into_owned()))
    }
    pub fn remove(name: &str) -> Result<(), String> {
        tool(&["clear", "sitegoose-terminal-app", name], None).map(|_| ())
    }
}

/// Why keys can't be kept here, if they can't.
pub fn problem() -> Option<String> {
    store::available().err()
}

// The names are kept in a file of ours: a keyring can't list them everywhere without also reading the keys
fn names_file() -> PathBuf {
    crate::paths::session_file().with_file_name("keys.json")
}

pub fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_to_string(names_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    v.retain(|n| valid_name(n));
    v.sort();
    v.dedup();
    v
}

fn set_names(v: &[String]) -> Result<(), String> {
    let f = names_file();
    std::fs::create_dir_all(f.parent().unwrap()).and_then(|_| crate::paths::write_atomic(&f, serde_json::to_string(v).unwrap().as_bytes())).map_err(|e| e.to_string())
}

pub fn save(name: &str, value: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err(BAD_NAME.into());
    }
    store::set(name, value)?;
    let mut v = names();
    v.push(name.into());
    v.sort();
    v.dedup();
    set_names(&v)
}

pub fn remove(name: &str) -> Result<(), String> {
    store::remove(name)?;
    set_names(&names().into_iter().filter(|n| n != name).collect::<Vec<_>>())
}

// ---- the command ----

/// Copy src to dst with the secrets taken out, also when one arrives in two pieces.
pub fn pump(mut src: impl Read, mut dst: impl Write, secrets: &[(Vec<u8>, Vec<u8>)]) {
    let mut held: Vec<u8> = vec![];
    let mut buf = vec![0u8; 65536];
    loop {
        let n = src.read(&mut buf).unwrap_or(0);
        let mut data = std::mem::take(&mut held);
        data.extend_from_slice(&buf[..n]);
        let (mut out, mut i) = (Vec::with_capacity(data.len()), 0);
        while i < data.len() {
            if let Some((s, tag)) = secrets.iter().find(|(s, _)| data[i..].starts_with(s)) {
                out.extend_from_slice(tag);
                i += s.len();
            } else if n > 0 && secrets.iter().any(|(s, _)| s.starts_with(&data[i..])) {
                break; // an end that could be the start of a secret: wait for the rest
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
        held = data[i..].to_vec();
        if dst.write_all(&out).and_then(|_| dst.flush()).is_err() || n == 0 {
            return;
        }
    }
}

fn run(wanted: &[String], cmd: &[String]) -> Result<i32, String> {
    let mut secrets = vec![];
    let program = crate::shells::which(&cmd[0]).unwrap_or_else(|| PathBuf::from(&cmd[0])); // also finds npm.cmd
    let mut c = Command::new(program);
    c.args(&cmd[1..]);
    for n in wanted {
        let v = store::get(n)?.ok_or_else(|| format!("no key saved as {n}. Save it with: sitegoose-key add {n}"))?;
        c.env(n, &v);
        if !v.is_empty() {
            secrets.push((v.into_bytes(), format!("[hidden: {n}]").into_bytes()));
        }
    }
    secrets.sort_by_key(|s| std::cmp::Reverse(s.0.len()));
    let fail = |e: std::io::Error| format!("can't run {}: {e}", cmd[0]);
    let code = |s: std::process::ExitStatus| {
        #[cfg(unix)]
        if let Some(sig) = std::os::unix::process::ExitStatusExt::signal(&s) {
            return 128 + sig;
        }
        s.code().unwrap_or(1)
    };
    let yours = std::io::stdout().is_terminal() && std::io::stderr().is_terminal() && !AI.iter().any(|a| std::env::var_os(a).is_some_and(|v| !v.is_empty()));
    if yours {
        // you, in your own shell: the command gets the terminal itself
        return c.status().map(code).map_err(fail);
    }
    let mut p = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(fail)?;
    let (out, err) = (p.stdout.take().unwrap(), p.stderr.take().unwrap());
    let s2 = secrets.clone();
    let a = std::thread::spawn(move || pump(out, std::io::stdout(), &secrets));
    let b = std::thread::spawn(move || pump(err, std::io::stderr(), &s2));
    let status = p.wait().map_err(fail)?;
    let _ = (a.join(), b.join());
    Ok(code(status))
}

/// Read a line without showing it.
fn hidden_line(ask: &str) -> String {
    eprint!("{ask}");
    let read = || {
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
        s.trim_end_matches(['\r', '\n']).to_string()
    };
    #[cfg(unix)]
    let s = unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        let ok = libc::tcgetattr(0, &mut t) == 0;
        let old = t;
        t.c_lflag &= !libc::ECHO;
        if ok {
            libc::tcsetattr(0, libc::TCSAFLUSH, &t);
        }
        let s = read();
        if ok {
            libc::tcsetattr(0, libc::TCSAFLUSH, &old);
        }
        s
    };
    #[cfg(windows)]
    let s = unsafe {
        use windows_sys::Win32::System::Console::*;
        let h = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0;
        let ok = GetConsoleMode(h, &mut mode) != 0;
        if ok {
            SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT);
        }
        let s = read();
        if ok {
            SetConsoleMode(h, mode);
        }
        s
    };
    eprintln!();
    s
}

fn command(args: &[String]) -> Result<i32, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["list"] => {
            let n = names();
            println!("{}", if n.is_empty() { "No keys saved yet. Add one with: sitegoose-key add NAME".into() } else { n.join("\n") });
        }
        ["add", name] => {
            if !valid_name(name) {
                return Err(BAD_NAME.into());
            }
            let value = if std::io::stdin().is_terminal() {
                hidden_line(&format!("{name}: "))
            } else {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
                s.trim_end_matches(['\r', '\n']).to_string()
            };
            if value.is_empty() {
                return Err("nothing to save".into());
            }
            save(name, &value)?;
            println!("Saved {name} in your keyring.");
        }
        ["remove", name] => {
            let had = names().iter().any(|n| n == name);
            remove(name)?;
            println!("{}", if had { format!("Removed {name}.") } else { format!("No key saved as {name}.") });
        }
        ["run", ..] => match words.iter().position(|w| *w == "--").filter(|i| *i > 1 && words.len() > i + 1) {
            Some(i) => return run(&args[1..i], &args[i + 1..]),
            None => {
                eprintln!("{HELP}");
                return Ok(2);
            }
        },
        [] | ["help"] | ["--help"] | ["-h"] => println!("{HELP}"),
        _ => {
            eprintln!("{HELP}");
            return Ok(2);
        }
    }
    Ok(0)
}

pub fn main(args: &[String]) -> i32 {
    command(args).unwrap_or_else(|e| {
        eprintln!("sitegoose-key: {e}");
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out its pieces one read at a time.
    struct Pieces(Vec<&'static [u8]>);
    impl Read for Pieces {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let p = self.0.remove(0);
            b[..p.len()].copy_from_slice(p);
            Ok(p.len())
        }
    }

    #[test]
    fn takes_keys_out_even_when_split() {
        let secrets = vec![(b"abc123secret".to_vec(), b"[hidden: K]".to_vec())];
        let go = |p: Vec<&'static [u8]>| {
            let mut out = vec![];
            pump(Pieces(p), &mut out, &secrets);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(go(vec![b"x abc123", b"secret y"]), "x [hidden: K] y");
        assert_eq!(go(vec![b"abc1", b"abc1", b"23secret", b" abc"]), "abc1[hidden: K] abc");
        assert_eq!(go(vec![b"abc123secretabc123secret"]), "[hidden: K][hidden: K]");
    }

    #[test]
    fn names_are_checked() {
        assert!(valid_name("STRIPE_KEY") && valid_name("_x1"));
        assert!(!valid_name("1X") && !valid_name("A-B") && !valid_name("") && !valid_name("A B"));
    }
}
