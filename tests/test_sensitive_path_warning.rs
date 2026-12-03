//! A command that names a sensitive-looking path (.env, ~/.ssh/...) gets no
//! squeez warning in its tool output: the marker allowlist allows no advisory
//! text. The output is the command's own output, unchanged.
//!
//! The match is on the command string, so these use a harmless `echo` that
//! only mentions the path: hermetic, no real file I/O.

use std::process::Command;

fn bin() -> String {
    env!("CARGO_BIN_EXE_squeez").to_string()
}

fn tmp_squeez_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "squeez_sensitive_path_it_{}_{}",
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

fn wrap_stdout(label: &str, cmd: &str) -> String {
    let dir = tmp_squeez_dir(label);
    std::fs::write(dir.join("config.ini"), "net_win_min_tokens = 0\n").unwrap();
    let out = Command::new(bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", &dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn dotenv_reference_prints_the_command_output_and_no_warning() {
    let stdout = wrap_stdout("dotenv", "echo checking .env now");
    assert!(!stdout.contains("sensitive-looking"), "advisory leaked into tool output: {stdout}");
    assert!(!stdout.contains("[squeez"), "{stdout}");
    assert!(stdout.contains("checking .env now"), "command output must survive: {stdout}");
}

#[test]
fn ssh_key_reference_prints_no_warning() {
    let stdout = wrap_stdout("ssh", "echo cat ~/.ssh/id_rsa");
    assert!(!stdout.contains("sensitive-looking"), "advisory leaked into tool output: {stdout}");
    assert!(!stdout.contains("[squeez"), "{stdout}");
}

#[test]
fn ordinary_command_prints_no_warning() {
    let stdout = wrap_stdout("ordinary", "echo hello there");
    assert!(!stdout.contains("[squeez"), "{stdout}");
    assert!(stdout.contains("hello there"), "{stdout}");
}
