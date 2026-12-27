use std::path::Path;
use crate::common::tmp::tmp;

fn seed_session(dir: &Path, filename: &str) {
    let s = squeez::session::CurrentSession {
        session_file: filename.to_string(),
        total_tokens: 0,
        tokens_saved: 0,
        total_calls: 0,
        state_warned: false,
        start_ts: 1_000,
        overhead_tokens: 0,
        host_session_id: String::new(),
        cwd: String::new(),
    };
    s.save(dir);
}

#[test]
fn test_track_accumulates_tokens() {
    let dir = tmp("accum");
    seed_session(&dir, "2026-03-23-14.jsonl");

    squeez::commands::track::run_with_dir("Read", "4000", &dir); // 4000/4 = 1000 tk
    squeez::commands::track::run_with_dir("Bash", "8000", &dir); // 8000/4 = 2000 tk

    let s = squeez::session::CurrentSession::load(&dir).unwrap();
    assert_eq!(s.total_tokens, 3_000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_track_appends_event() {
    let dir = tmp("event");
    seed_session(&dir, "2026-03-23-14.jsonl");
    squeez::commands::track::run_with_dir("Grep", "400", &dir);
    let log = std::fs::read_to_string(dir.join("2026-03-23-14.jsonl")).unwrap();
    assert!(log.contains("Grep"), "got: {}", log);
    assert!(log.contains("tokens_est"), "got: {}", log);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_track_no_session_is_noop() {
    let dir = tmp("noop");
    // No current.json — should succeed silently
    let code = squeez::commands::track::run_with_dir("Read", "1000", &dir);
    assert_eq!(code, 0);
    assert!(!dir.join("current.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_track_zero_bytes_adds_zero_tokens() {
    let dir = tmp("zero");
    seed_session(&dir, "2026-03-23-14.jsonl");
    squeez::commands::track::run_with_dir("Read", "0", &dir);
    let s = squeez::session::CurrentSession::load(&dir).unwrap();
    assert_eq!(s.total_tokens, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_track_non_numeric_bytes_no_panic() {
    let dir = tmp("nonnumeric");
    seed_session(&dir, "2026-03-23-14.jsonl");
    // Non-numeric bytes must not panic — unwrap_or(0) gives 0 tokens
    let code = squeez::commands::track::run_with_dir("Read", "not_a_number", &dir);
    assert_eq!(code, 0);
    let s = squeez::session::CurrentSession::load(&dir).unwrap();
    assert_eq!(s.total_tokens, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
