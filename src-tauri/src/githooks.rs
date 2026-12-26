//! "Check this repo's commits and pushes for keys": our line in a repo's pre-commit and pre-push hooks.
//! The rest of those files stays as it is.

use crate::host::Host;
use crate::re;
use std::path::Path;
use std::time::Duration;

const MARK: &str = "# sitegoose secret guard";

/// (hooks folder, why it can't be used) of the repo this folder is in; None outside a repo.
pub fn find(cwd: &str) -> Option<(String, Option<String>)> {
    let h = Host::here();
    let out = h.git(cwd, &["rev-parse", "--show-toplevel", "--git-path", "hooks", "--git-common-dir"], None, Duration::from_secs(2))?;
    let l: Vec<&str> = out.lines().collect();
    if l.len() != 3 {
        return None;
    }
    let full = |p: &str| {
        let p = h.join(cwd, p);
        h.real(&p).unwrap_or(p)
    };
    let (hooks, common) = (full(l[1]), full(l[2]));
    let ok = hooks.starts_with(&format!("{common}/"));
    Some((hooks, (!ok).then(|| "This repo's hooks are in a folder of its own (e.g. husky), so add the check there yourself".into())))
}

pub fn is_on(hooks: &str) -> bool {
    std::fs::read_to_string(Path::new(hooks).join("pre-commit")).is_ok_and(|t| t.contains(MARK))
}

/// Add our line to both hooks, or take it out.
pub fn set(hooks: &str, helper: &str, on: bool) -> Result<(), String> {
    let dir = Path::new(hooks);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let x = format!("'{}'", helper.replace('\'', r"'\''"));
    let commit = format!("if [ -x {x} ]; then {x} --scan --staged || exit 1; fi  {MARK}");
    // git's list of what's pushed comes on stdin, once: keep it in a file, so the rest of the hook gets it too
    let push = format!(r#"if [ -x {x} ] && sg=$(mktemp); then cat > "$sg"; {x} --scan --push < "$sg" || {{ rm -f "$sg"; exit 1; }}; exec < "$sg"; rm -f "$sg"; fi  {MARK}"#);
    let mut new = vec![];
    for (name, line) in [("pre-commit", commit), ("pre-push", push)] {
        // check both before changing either
        let path = dir.join(name);
        let before = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) if !path.exists() => String::new(),
            Err(e) => return Err(format!("can't read {}: {e}", path.display())),
        };
        let mut lines: Vec<String> = before.lines().filter(|l| !l.contains(MARK)).map(str::to_string).collect();
        if !on && lines.len() == before.lines().count() {
            continue; // nothing of ours in it
        }
        if on {
            if path.is_symlink() {
                return Err(format!("{} is a link to another file, which may be shared, so add the check there yourself", path.display()));
            }
            if lines.first().is_some_and(|l| !re!(r"^#!.*\b(ba|da|z)?sh\b").is_match(l)) {
                return Err(format!("{} isn't a shell script, so the check can't be added to it", path.display()));
            }
            if lines.is_empty() {
                lines.push("#!/bin/sh".into());
            }
            lines.insert(1, line);
        } else if lines.iter().skip(1).all(|l| l.trim().is_empty()) {
            lines.clear(); // only our line was in it
        }
        new.push((path, lines));
    }
    for (path, lines) in new {
        let done = if lines.is_empty() { std::fs::remove_file(&path) } else { std::fs::write(&path, lines.join("\n") + "\n") };
        done.map_err(|e| format!("{}: {e}", path.display()))?;
        #[cfg(unix)]
        if !lines.is_empty() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_line_comes_and_goes() {
        let d = tempfile::tempdir().unwrap();
        let hooks = d.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        let (dir, own) = (hooks.to_string_lossy().to_string(), "#!/bin/bash\nnpm test\n");
        std::fs::write(hooks.join("pre-commit"), own).unwrap();
        set(&dir, "/x/sitegoose-key", true).unwrap();
        set(&dir, "/y/sitegoose-key", true).unwrap(); // moved: pointed at the new place, not doubled
        let t = std::fs::read_to_string(hooks.join("pre-commit")).unwrap();
        assert!(is_on(&dir) && t.matches(MARK).count() == 1 && t.contains("/y/") && t.ends_with("npm test\n"));
        set(&dir, "/y/sitegoose-key", false).unwrap();
        assert_eq!(std::fs::read_to_string(hooks.join("pre-commit")).unwrap(), own);
        assert!(!is_on(&dir) && !hooks.join("pre-push").exists());
        std::fs::write(hooks.join("pre-push"), "#!/usr/bin/env python3\n").unwrap();
        assert!(set(&dir, "/x", true).is_err() && !is_on(&dir), "neither is changed when one can't be");
    }
}
