//! Stateless output (T-263). For a given mode, a command's squeez output depends
//! only on the command's own output and the mode. The same command run twice in
//! a row gives byte-identical output, and so does the same command after the
//! context state (`context.json`, `sessions/ctx/*`) is deleted. A re-read of a
//! file returns the full text again: no "identical to" pointer, no hunk.

use std::path::{Path, PathBuf};
use std::process::Command;

use squeez::commands::compress_output::render_for_test;
use squeez::config::{Config, Mode};

fn bin() -> String {
    env!("CARGO_BIN_EXE_squeez").to_string()
}

fn state_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "squeez_stateless_{}_{}_{}",
        label,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("sessions")).unwrap();
    std::fs::create_dir_all(dir.join("memory")).unwrap();
    dir
}

/// One `squeez wrap` call in `dir` with the given mode.
fn wrap_in(dir: &Path, mode: &str, cmd: &str) -> String {
    std::fs::write(
        dir.join("config.ini"),
        format!("mode = {mode}\nnet_win_min_tokens = 0\n"),
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// Delete the context state a second run could read: the single context file
/// and every per-session context.
fn forget_context_state(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("sessions").join("context.json"));
    let _ = std::fs::remove_dir_all(dir.join("sessions").join("ctx"));
}

/// Commands that produce a large repetitive output (Ultra compresses it) and a
/// short one (both modes pass it through or shorten it).
const COMMANDS: &[&str] = &[
    "seq 1 2000",
    "for i in $(seq 1 400); do echo 'identical repeated progress line'; done",
    "echo hello",
];

#[test]
fn same_command_twice_in_one_session_gives_identical_output() {
    for mode in ["normal", "ultra"] {
        for cmd in COMMANDS {
            let dir = state_dir("twice");
            let first = wrap_in(&dir, mode, cmd);
            let second = wrap_in(&dir, mode, cmd);
            assert_eq!(first, second, "mode {mode}, `{cmd}`: second run differs");
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}

#[test]
fn output_is_the_same_after_the_context_state_is_deleted() {
    for mode in ["normal", "ultra"] {
        for cmd in COMMANDS {
            let dir = state_dir("forget");
            let first = wrap_in(&dir, mode, cmd);
            // A second run with history, then a run after the history is gone.
            let _history = wrap_in(&dir, mode, cmd);
            forget_context_state(&dir);
            let fresh = wrap_in(&dir, mode, cmd);
            assert_eq!(first, fresh, "mode {mode}, `{cmd}`: output depends on context state");
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}

fn read_payload(path: &str, content: &str) -> String {
    let escaped = content.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    format!(
        r#"{{"tool_name":"Read","tool_input":{{"file_path":"{path}"}},"tool_result":{{"content":"{escaped}"}}}}"#
    )
}

fn ultra() -> Config {
    Config { mode: Mode::Ultra, ..Config::default() }
}

#[test]
fn a_reread_returns_the_full_text_with_no_pointer_and_no_hunk() {
    let dir = state_dir("reread");
    let cfg = ultra();
    let body: String = (0..300).map(|i| format!("pub fn f{i}() -> u32 {{ {i} }}\n")).collect();

    // First read, a repeat read, and a re-read after a one-line edit.
    let first = render_for_test(&read_payload("/p/a.rs", &body), "Read", &dir, &cfg);
    let again = render_for_test(&read_payload("/p/a.rs", &body), "Read", &dir, &cfg);
    let edited = body.replacen("f10()", "f10_renamed()", 1);
    let changed = render_for_test(&read_payload("/p/a.rs", &edited), "Read", &dir, &cfg);

    for (label, out) in [("first", &first), ("repeat", &again), ("after edit", &changed)] {
        assert!(!out.contains("identical to"), "{label}: pointer emitted: {out}");
        assert!(!out.contains("unchanged since"), "{label}: hunk note emitted: {out}");
        assert!(!out.contains("similar to"), "{label}: fuzzy pointer emitted: {out}");
    }
    // Full text: nothing is rewritten, so Claude Code keeps the whole file.
    assert_eq!(first, again, "a repeat read is answered the same way as the first");
    assert_eq!(first, "", "a Read is passed through in full (no rewrite)");
    assert_eq!(changed, "", "a re-read after an edit is passed through in full");
    std::fs::remove_dir_all(&dir).ok();
}
