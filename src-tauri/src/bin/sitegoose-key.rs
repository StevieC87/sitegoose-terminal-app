//! `sitegoose-key`: the small console program next to the app. You and AI tools run it to use keys from
//! the keyring; Secret Guard's hooks run it as `--guard <tool>`, and a repo's git hooks as `--scan`.
//! It's separate because a windowed program on Windows has no console, and shells don't wait for one.
#![allow(dead_code)]

#[path = "../guard.rs"]
mod guard;
#[path = "../guard_cmd.rs"]
mod guard_cmd;
#[path = "../guard_files.rs"]
mod guard_files;
#[path = "../host.rs"]
mod host;
#[path = "../keys.rs"]
mod keys;
#[path = "../paths.rs"]
mod paths;
#[path = "../secrets.rs"]
mod secrets;
#[path = "../shells.rs"]
mod shells;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(secrets::helper(&args).unwrap_or_else(|| keys::main(&args)));
}
