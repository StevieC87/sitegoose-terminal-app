//! Where things live: the status folder the hooks write to, the session file, and your home.

use std::path::PathBuf;

/// Your home folder. `SGT_HOME` overrides it, so tests and the self-test never touch the real one.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("SGT_HOME").filter(|h| !h.is_empty()) {
        return PathBuf::from(h);
    }
    #[cfg(windows)]
    let h = std::env::var_os("USERPROFILE");
    #[cfg(not(windows))]
    let h = std::env::var_os("HOME");
    h.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// The private folder each tab's hook writes its status to. Its own name, so it never mixes
/// with the old GTK app's `sitegoose-terminal` folder when both are installed.
pub fn status_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SGT_STATUS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Local"));
        base.join("sitegoose-terminal-app").join("status") // not "SiteGoose Terminal": that is where the installer puts the app
    }
    #[cfg(not(windows))]
    {
        match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
            Some(d) => PathBuf::from(d).join("sitegoose-terminal-app"),
            None => std::env::temp_dir().join(format!("sitegoose-terminal-app-{}", unsafe { libc::getuid() })),
        }
    }
}

/// Create the status folder, and refuse one that another user owns or could write to.
pub fn ensure_status_dir() -> Result<PathBuf, String> {
    let dir = status_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let md = std::fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
        if !md.is_dir() || md.uid() != unsafe { libc::getuid() } {
            return Err(format!("{} is not a folder owned by you; remove it and retry", dir.display()));
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// The session file: tabs, names, colours, favourites, snippets and settings.
pub fn session_file() -> PathBuf {
    if let Some(d) = std::env::var_os("SGT_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d).join("session.json");
    }
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming"));
    #[cfg(target_os = "macos")]
    let base = home().join("Library").join("Application Support");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    base.join("sitegoose-terminal-app").join("session.json")
}

/// A tab id is ours (hex from a uuid): checked before it becomes part of a file name.
pub fn valid_tab_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A Claude / Codex session id, checked before it goes into a command.
pub fn valid_session_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Write a file so a reader never sees half of it: a temporary file, then a rename over the old one.
/// Windows refuses the rename while someone has the file open, so it tries a few times.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}tmp", path.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()));
    let mut f = std::fs::File::create(&tmp)?;
    // a file only you can read stays that way; set before there's anything in it
    #[cfg(unix)]
    if let Ok(m) = std::fs::metadata(path) {
        f.set_permissions(m.permissions())?;
    }
    std::io::Write::write_all(&mut f, data)?;
    drop(f);
    let mut last = None;
    for _ in 0..10 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(last.unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid_tab_id("a1b2c3d4e5f6"));
        assert!(!valid_tab_id("../etc"));
        assert!(!valid_tab_id(""));
        assert!(valid_session_id("0b7c6f2e-1234-4abc-9def-001122334455"));
        assert!(!valid_session_id("short"));
        assert!(!valid_session_id("abc; rm -rf ~"));
    }

    #[test]
    fn atomic_write_replaces() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        write_atomic(&f, b"one").unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for mode in [0o600, 0o644] {
                std::fs::set_permissions(&f, std::fs::Permissions::from_mode(mode)).unwrap();
                write_atomic(&f, b"three").unwrap();
                assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, mode);
            }
        }
    }
}
