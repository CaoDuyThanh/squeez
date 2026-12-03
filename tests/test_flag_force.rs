//! Integration tests for the formatting environment (E3), spawning the real
//! binary. `squeez wrap` never changes the command it runs: these tests pin the
//! env tier and assert the spawned argv through a shim on PATH.

use std::process::Command;

fn bin() -> String {
    env!("CARGO_BIN_EXE_squeez").to_string()
}

fn tmp_squeez_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "squeez_flag_force_it_{}_{}",
        label,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("sessions")).unwrap();
    std::fs::create_dir_all(dir.join("memory")).unwrap();
    dir
}

/// A directory containing an executable shell shim named `name`, meant to be
/// prepended to PATH. `body` is the shim's shell script body.
fn shim_dir(name: &str, label: &str, body: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "squeez_flag_force_shim_{}_{}",
        label,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let shim = dir.join(name);
    std::fs::write(&shim, format!("#!/bin/sh\n{}\n", body)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&shim).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&shim, perms).unwrap();
    }
    dir
}

fn path_with_shim(shim: &std::path::Path) -> String {
    format!("{}:{}", shim.display(), std::env::var("PATH").unwrap_or_default())
}

#[test]
fn tier_env_sets_safe_formatting_vars() {
    let dir = tmp_squeez_dir("env_on");
    std::fs::write(dir.join("config.ini"), "mode = ultra\nnet_win_min_tokens = 0\n").unwrap();

    // Clear these from the test process's own ambient environment first --
    // some dev/agent shells (this one included) already export NO_COLOR=1/
    // FORCE_COLOR=0, which would let the child inherit the "right" value
    // even if squeez's own env-tier logic were broken, masking a real
    // regression as a false-positive pass.
    let out = Command::new(bin())
        .args(["wrap", "echo \"NO_COLOR=[$NO_COLOR] FORCE_COLOR=[$FORCE_COLOR] LC_ALL=[$LC_ALL] GIT_PAGER=[$GIT_PAGER]\""])
        .env("SQUEEZ_DIR", &dir)
        .env_remove("NO_COLOR")
        .env_remove("FORCE_COLOR")
        .env_remove("LC_ALL")
        .env_remove("GIT_PAGER")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("NO_COLOR=[1]"), "got: {}", stdout);
    assert!(stdout.contains("FORCE_COLOR=[0]"), "got: {}", stdout);
    assert!(stdout.contains("LC_ALL=[C]"), "got: {}", stdout);
    assert!(stdout.contains("GIT_PAGER=[cat]"), "got: {}", stdout);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tier_off_sets_no_env_vars() {
    let dir = tmp_squeez_dir("off");
    std::fs::write(dir.join("config.ini"), "mode = ultra\nnet_win_min_tokens = 0\nflag_force = off\n").unwrap();

    // Explicitly clear these from the test process's own ambient
    // environment before spawning -- some dev/agent shells (this one
    // included) already export NO_COLOR=1/FORCE_COLOR=0 for their own
    // reasons, which the child would otherwise inherit regardless of
    // squeez's tier=off logic, making the assertion below environment-
    // dependent instead of actually testing what squeez does.
    let out = Command::new(bin())
        .args(["wrap", "echo \"NO_COLOR=[$NO_COLOR]\""])
        .env("SQUEEZ_DIR", &dir)
        .env_remove("NO_COLOR")
        .env_remove("FORCE_COLOR")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("NO_COLOR=[]"), "got: {}", stdout);

    std::fs::remove_dir_all(&dir).ok();
}

/// The spawned command is the one the agent typed. A shim `git` records its
/// argv: `status` must arrive alone, with no appended flag, in both modes.
fn spawned_argv_is_unchanged(mode: &str) {
    let dir = tmp_squeez_dir(&format!("argv_{mode}"));
    std::fs::write(dir.join("config.ini"), format!("mode = {mode}\nnet_win_min_tokens = 0\n")).unwrap();
    let shim = shim_dir("git", &format!("argv_{mode}"), "echo \"ARGV=[$*]\"");
    let out = Command::new(bin())
        .args(["wrap", "git status"])
        .env("SQUEEZ_DIR", &dir)
        .env("PATH", path_with_shim(&shim))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("ARGV=[status]"), "{mode}: spawned argv changed: {stdout}");
    assert!(!stdout.contains("porcelain"), "{mode}: a flag was appended: {stdout}");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&shim).ok();
}

#[test]
fn wrap_never_changes_the_command_in_normal() {
    spawned_argv_is_unchanged("normal");
}

#[test]
fn wrap_never_changes_the_command_in_ultra() {
    spawned_argv_is_unchanged("ultra");
}
