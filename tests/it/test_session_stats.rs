/// Tests for phase 6: compression statistics tracking in SessionContext.
/// Dedup-hit counters were removed with the cross-call dedup (T-263).
use squeez::context::cache::SessionContext;

#[test]
fn intensity_ultra_increments_counter() {
    let mut ctx = SessionContext::default();
    assert_eq!(ctx.intensity_ultra_calls, 0);
    ctx.note_intensity_ultra();
    assert_eq!(ctx.intensity_ultra_calls, 1);
}

#[test]
fn stat_counters_survive_json_round_trip() {
    let mut ctx = SessionContext::default();
    ctx.note_intensity_ultra();
    ctx.note_intensity_ultra();

    let json = ctx.to_json();
    let loaded = SessionContext::from_json(&json);
    assert_eq!(loaded.intensity_ultra_calls, 2);
}

#[test]
fn legacy_json_without_stat_fields_loads_with_zero() {
    let json = r#"{"session_file":"test.jsonl","call_counter":0,
"call_log_n":[],"call_log_cmd":[],"call_log_hash":[],"call_log_len":[],
"call_log_short":[],"call_log_shingles":[],
"seen_files_path":[],"seen_files_size":[],"seen_files_last":[],
"seen_errors":[],"seen_git_refs":[],
"tokens_bash":100,"tokens_read":200,"tokens_other":50}"#;
    let ctx = SessionContext::from_json(json);
    assert_eq!(ctx.intensity_ultra_calls, 0);
    // Existing fields still load correctly.
    assert_eq!(ctx.tokens_bash, 100);
    assert_eq!(ctx.tokens_read, 200);
}

#[test]
fn a_state_file_with_the_removed_summarize_triggers_key_still_loads() {
    // A state file written before the counter was removed still has its key: the unknown key is
    // ignored, and every field around it loads as before.
    let json = r#"{"session_file":"test.jsonl","call_counter":4,"summarize_triggers":3,
"intensity_ultra_calls":2,"tokens_bash":100,"tokens_read":200,"tokens_other":50,
"call_log_n":[],"call_log_cmd":[],"call_log_hash":[],"call_log_len":[],"call_log_short":[]}"#;
    let ctx = SessionContext::from_json(json);
    assert_eq!(ctx.call_counter, 4);
    assert_eq!(ctx.intensity_ultra_calls, 2);
    assert_eq!(ctx.tokens_bash, 100);
    assert_eq!(ctx.tokens_read, 200);
}

