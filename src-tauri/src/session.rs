//! The session file when several windows are open. The first window's tabs are the ones saved; a window
//! opened meanwhile starts fresh and leaves them alone. Settings (favourites, snippets, switches) are
//! shared: each window writes only what it changed, so none undoes another's.

use serde_json::{Map, Value};
use std::fs::{File, TryLockError};
use std::io::Result;
use std::time::Duration;

fn lock_file(name: &str) -> Result<File> {
    let f = crate::paths::session_file().with_file_name(name);
    std::fs::create_dir_all(f.parent().unwrap())?;
    File::options().create(true).truncate(false).write(true).open(f)
}

/// The right to save tabs, held until this window closes (or gives it up); None if another window has it.
pub fn claim() -> Option<File> {
    let f = lock_file("window.lock").ok()?;
    for _ in 0..4 {
        match f.try_lock() {
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)), // a window just closing
            _ => return Some(f), // ours, or no locking here (some network folders): carry on without it
        }
    }
    None
}

fn object(v: Value) -> Map<String, Value> {
    if let Value::Object(o) = v { o } else { Map::new() }
}

/// What to write: this window's settings under the saved ones, with what changed here on top.
fn merge(saved: Value, settings: Value, changed: Value, window: Option<Value>) -> Value {
    let mut d = object(settings);
    for part in [saved, changed, window.unwrap_or_default()] {
        d.extend(object(part));
    }
    Value::Object(d)
}

pub fn save(settings: Value, changed: Value, window: Option<Value>) -> Result<()> {
    if window.is_none() && changed.as_object().is_none_or(Map::is_empty) {
        return Ok(());
    }
    // one window at a time, e.g. when logging out closes them all
    let lock = lock_file("save.lock")?;
    let _ = lock.lock();
    let f = crate::paths::session_file();
    let saved = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    crate::paths::write_atomic(&f, serde_json::to_string_pretty(&merge(saved, settings, changed, window)).unwrap().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_extra_window_changes_only_its_settings() {
        let saved = json!({"tabs": [1, 2], "sounds": false, "snippets": ["a"]});
        let d = merge(saved.clone(), json!({"sounds": true, "snippets": [], "recap": true}), json!({"recap": false}), None);
        assert_eq!(d, json!({"sounds": false, "snippets": ["a"], "recap": false, "tabs": [1, 2]}));
        let d = merge(saved, json!({"sounds": true}), json!({}), Some(json!({"tabs": [3]})));
        assert_eq!((&d["tabs"], &d["sounds"]), (&json!([3]), &json!(false)));
        assert_eq!(merge(Value::Null, json!({"sounds": true}), json!({}), None), json!({"sounds": true}));
    }
}
