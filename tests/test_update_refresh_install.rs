//! End to end with the real binary: `squeez update` refreshes a stale installed
//! hook with the script this build embeds.
//!
//! Its own test binary, on purpose. It sets HOME for the whole process, and it
//! spawns processes. Kept apart from `test_update_refresh.rs`, whose fake-binary
//! tests fork in parallel, so no other test thread runs while HOME is replaced.

use std::path::{Path, PathBuf};

use squeez::commands::update::refresh_hooks;

fn tmp(label: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "squeez_update_refresh_{label}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn refresh_replaces_stale_hook_scripts() {
    let home = tmp("home");
    let hooks = home.join(".claude").join("squeez").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("session-start.sh"), "# stale script from the old binary\n").unwrap();
    std::env::set_var("HOME", &home);
    std::env::remove_var("SQUEEZ_DIR");

    refresh_hooks(Path::new(env!("CARGO_BIN_EXE_squeez"))).expect("refresh must succeed");

    assert_eq!(
        std::fs::read_to_string(hooks.join("session-start.sh")).unwrap(),
        include_str!("../hooks/session-start.sh")
    );
    let settings = std::fs::read_to_string(home.join(".claude").join("settings.json")).unwrap();
    assert!(settings.contains("session-start.sh"), "{settings}");
    let _ = std::fs::remove_dir_all(&home);
}
