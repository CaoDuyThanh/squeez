#![allow(dead_code)]

pub mod git_layout;
pub mod rewrite;
pub mod spawn;
pub mod testcase;
pub mod tmp;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// The lines of a captured text, as owned strings: the one helper the integration tests use.
pub fn text_lines(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

/// Every variable a test under `tests/env/` changes.
const SHARED_VARS: [&str; 7] = [
    "HOME",
    "USERPROFILE",
    "SQUEEZ_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "HERMES_HOME",
    "PATH",
];

/// Held for the whole of a test that changes the process environment or working
/// directory, or shares a program with one that does. Dropping it, on a panic
/// too, puts both back.
pub struct EnvLock {
    vars: [(&'static str, Option<OsString>); 7],
    cwd: Option<PathBuf>,
    _guard: MutexGuard<'static, ()>,
}

pub fn env_lock() -> EnvLock {
    static ENV: Mutex<()> = Mutex::new(());
    let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
    EnvLock {
        vars: SHARED_VARS.map(|key| (key, std::env::var_os(key))),
        cwd: std::env::current_dir().ok(),
        _guard: guard,
    }
}

impl Drop for EnvLock {
    fn drop(&mut self) {
        for (key, value) in &self.vars {
            match value {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
        if let Some(cwd) = &self.cwd {
            let _ = std::env::set_current_dir(cwd);
        }
    }
}
