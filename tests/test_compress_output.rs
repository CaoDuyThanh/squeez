use squeez::commands::compress_output::compute_rewrite;
use squeez::config::Config;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn tmp() -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!(
        "squeez_co_test_{}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        n
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cfg() -> Config {
    squeez::config::Config { mode: squeez::config::Mode::Ultra, ..squeez::config::Config::default() }
}

fn make_json(content: &str) -> String {
    // Escape for JSON string embedding
    let escaped = content.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    format!(r#"{{"tool_name":"Read","tool_result":{{"content":"{escaped}"}}}}"#)
}

// ── passthrough ──────────────────────────────────────────────────────────────

#[test]
fn empty_raw_returns_none() {
    let dir = tmp();
    assert!(compute_rewrite("", "Read", &cfg()).is_none());
    assert!(compute_rewrite("   ", "Read", &cfg()).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_content_field_returns_none() {
    let dir = tmp();
    let json = r#"{"tool_name":"Read","tool_result":{}}"#;
    assert!(compute_rewrite(json, "Read", &cfg()).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn small_content_returns_none() {
    let cfg = cfg();
    // 5 distinct lines: small, no summarize → passthrough
    let content = "alpha\nbeta\ngamma\ndelta\nepsilon";
    let json = make_json(content);
    assert!(compute_rewrite(&json, "Read", &cfg).is_none());
}

// ── exact redundancy dedup ────────────────────────────────────────────────────

// ── summarize large outputs ───────────────────────────────────────────────────

#[test]
fn large_read_output_is_never_summarized() {
    // Regression test: source code Read output must never be replaced by the
    // dense log summarizer. Real source files routinely mention "error",
    // "failed", "panic" as ordinary code/comments (this crate's own
    // is_benign() is a prime example) — that used to flip is_benign() to
    // false, collapse the relaxed threshold, and hand the summarizer a
    // source file, which kept only a tail slice and discarded the rest of
    // the file the model needed to reason about or Edit.
    let dir = tmp();
    // The summarizer and its thresholds are gone (T-271): the hook never replaces
    // a tool result for these inputs, so the assertion below holds by construction.
    let cfg = cfg();

    let mut lines: Vec<String> = (0..80)
        .map(|i| format!("fn helper_{i}() {{ /* unique source line {i} */ }}"))
        .collect();
    lines.push("// handles the \"failed\" and \"panic\" error paths".to_string());
    let content = lines.join("\n");
    let json = make_json(&content);

    let result = compute_rewrite(&json, "Read", &cfg);
    assert!(
        result.is_none(),
        "Read output must pass through untouched, not be summarized"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ── redundancy disabled ───────────────────────────────────────────────────────

// ── tool name in note ─────────────────────────────────────────────────────────

// ── net-win gate on dedup markers ────────────────────────────────────────────

