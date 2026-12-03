// PostToolUse rewrite hook — Claude Code v2.1.119+ added `updatedToolOutput`
// to PostToolUse for all tools, not just MCP. This command reads the
// PostToolUse JSON from stdin and prints a hookSpecificOutput JSON blob when the
// content can be compressed. Exits 0 with no stdout when no rewrite is needed
// (Claude Code sees the original result unchanged).
//
// Stateless (T-263): the rewrite depends only on the tool output and the config.
// No cross-call pointer, read diff or session-long dedup exists here.
//
// Called from hooks/posttooluse.sh for Read / Grep / Glob / Edit / Write
// tool calls. Bash compression is handled at PreToolUse via `squeez wrap`.

use std::io::Read;
use std::path::Path;

use crate::config::Config;
use crate::session;

const MAX_CONTENT_BYTES: usize = 256 * 1024;
/// Minimum byte saving required before emitting an Edit/Write preamble-strip
/// rewrite. Smaller wins aren't worth the rewrite plumbing overhead.
const EDIT_STRIP_MIN_SAVINGS: usize = 30;

pub fn run(tool: &str) -> i32 {
    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_err() {
        return 0;
    }
    let dir = session::sessions_dir();
    let cfg = Config::load();
    run_with(&buf, tool, &dir, &cfg)
}

pub fn run_with(raw: &str, tool: &str, sessions_dir: &Path, cfg: &Config) -> i32 {
    // SubagentStop can't rewrite the sub-agent's returned message (the platform
    // has no `updatedToolOutput` for Stop-family events — verified against the
    // hooks reference), so token-saving condensation is impossible here: the
    // message flows to the parent unchanged. The one supported lever is
    // `additionalContext` — used to append a one-shot behavioral nudge steering
    // future sub-agents to return a small summary + file path instead of a wall
    // of text. Never touches the message itself.
    let out = render_for_test(raw, tool, sessions_dir, cfg);
    if !out.is_empty() {
        println!("{}", out);
    }
    0
}

/// The full PostToolUse decision, returned rather than printed.
///
/// `run_with` is a thin printer over this so the emitted JSON can be asserted
/// on directly; an empty string means "emit nothing and leave the tool result
/// untouched".
pub fn render_for_test(raw: &str, tool: &str, sessions_dir: &Path, cfg: &Config) -> String {
    if tool == "SubagentStop" {
        // An oversized sub-agent return is advisory, not tool output (marker
        // allowlist): recorded, nothing emitted.
        if let Some(content) = extract_content(raw).filter(|c| !c.trim().is_empty()) {
            let now = crate::session::unix_now();
            if let Some(w) = crate::economy::advisories::subagent_size_text(
                content.len() / 4,
                cfg.subagent_result_warn_tokens,
            ) {
                crate::economy::advisories::record(sessions_dir, "subagent_size", &w, now);
            }
        }
        return String::new();
    }
    let rewrite = compute_rewrite(raw, tool, cfg);
    if rewrite.is_none() {
        // Oversized screenshots: same block array, smaller image (image_diet).
        let store = sessions_dir.parent().unwrap_or(sessions_dir).join("images");
        if let Some(out) = super::image_diet::rewrite(raw, tool, cfg, &store) {
            return out;
        }
    }
    // Economy advisories must not depend on a Bash command happening to run:
    // an Agent/WebFetch/WebSearch fan-out never runs Bash. They are recorded for
    // the statusline, `squeez status` and `squeez doctor`, never printed.
    economy_advisories(sessions_dir, cfg);
    match rewrite {
        Some(out) => render_updated_output(raw, tool, &out),
        None => String::new(),
    }
}

/// Record the session-state advisories (budget, agents, bursts) and any warnings
/// observers queued since the last drain. One read-modify-write of the context.
fn economy_advisories(sessions_dir: &Path, cfg: &Config) {
    use crate::context::cache::SessionContext;
    use crate::economy::advisories;
    SessionContext::update(sessions_dir, |ctx| {
        let now = crate::session::unix_now();
        for (kind, text) in advisories::economy(ctx, cfg) {
            advisories::record(sessions_dir, kind, &text, now);
        }
        for w in ctx.drain_warnings() {
            advisories::record(sessions_dir, advisories::classify(&w), &w, now);
        }
    });
}

/// Core logic: returns the rewritten content string if compression applies,
/// or `None` if the original should be kept as-is. Exposed for testing.
///
/// Stateless: reads and writes no session state, so the same output and config
/// always give the same rewrite (T-263).
pub fn compute_rewrite(raw: &str, tool: &str, cfg: &Config) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }

    // Normal is lossless and never replaces a tool result. Everything below
    // swaps the output for a summary, and that drops content (T-243 Q1). So in
    // Normal the hook leaves the result as the tool produced it.
    if cfg.mode != crate::config::Mode::Ultra {
        return None;
    }

    let raw_content = extract_content(raw).filter(|c| !c.trim().is_empty())?;
    let content: String = raw_content.chars().take(MAX_CONTENT_BYTES).collect();

    // Edit/Write: strip the verbose cat -n preamble that Claude Code emits.
    // Saves ~70-100B per call across many edits; only applied when the gain
    // exceeds EDIT_STRIP_MIN_SAVINGS to avoid noisy rewrites for tiny results.
    if cfg.strip_edit_preamble && (tool == "Edit" || tool == "Write") {
        if let Some(stripped) = strip_edit_preamble(&content) {
            let saved = content.len().saturating_sub(stripped.len());
            if saved >= EDIT_STRIP_MIN_SAVINGS {
                return Some(stripped);
            }
        }
        return None;
    }

    // Large outputs are no longer summarized here (T-271): the JSON summary envelope
    // is removed, and a tool result is left as the tool produced it apart from the
    // Edit/Write preamble above.
    None
}

/// Compress the Edit/Write tool preamble. Claude Code emits the boilerplate
/// `"The file <path> has been updated successfully. Here's the result of
/// running `cat -n` on a snippet of the edited file:"` (or similar for Write),
/// which costs ~70-100 tokens per call. Returns `Some(shortened)` when a
/// strip is possible, `None` if the preamble is missing.
fn strip_edit_preamble(content: &str) -> Option<String> {
    // Look for the verbose phrase. Multiple variants exist depending on
    // tool/version (Edit, Write, NotebookEdit). Match on the most stable
    // anchor: "Here's the result of running `cat -n` on".
    let anchor = "Here's the result of running `cat -n`";
    let idx = content.find(anchor)?;
    // Find end of preamble line (the colon + newline that introduces the snippet).
    let after_anchor = &content[idx..];
    let line_end_rel = after_anchor.find(":\n")?;
    let snippet_start = idx + line_end_rel + 2;
    let snippet = &content[snippet_start..];
    let prefix = content[..idx].trim_end();
    // Keep the leading status line (e.g. "The file X has been updated.") but
    // drop the verbose cat -n explanation.
    Some(format!("{}\n{}", prefix, snippet))
}

/// Claude Code validates `updatedToolOutput` against the rewritten tool's own
/// output schema. Read's output is an object (`{"type":"text","file":{...}}`),
/// so a plain-string rewrite is rejected with "expected object, received
/// string" — the hook warning appears and the compression is discarded. Wrap
/// Read rewrites in that object shape, mirroring the original response's
/// metadata; other rewritten tools accept string output.
fn render_updated_output(raw: &str, tool: &str, content: &str) -> String {
    let escaped = crate::json_util::escape_str(content);
    if tool == "Read" {
        // file_path arrives JSON-escaped in tool_input; re-embed verbatim.
        let path = extract_string_field(raw, "file_path").unwrap_or_default();
        let num_lines = content.lines().count().max(1);
        let total_lines =
            crate::json_util::extract_u64(raw, "totalLines").unwrap_or(num_lines as u64);
        format!(
            r#"{{"hookSpecificOutput":{{"hookEventName":"PostToolUse","updatedToolOutput":{{"type":"text","file":{{"filePath":"{}","content":"{}","numLines":{},"startLine":1,"totalLines":{}}}}}}}}}"#,
            path, escaped, num_lines, total_lines
        )
    } else {
        format!(
            r#"{{"hookSpecificOutput":{{"hookEventName":"PostToolUse","updatedToolOutput":"{}"}}}}"#,
            escaped
        )
    }
}


/// Extract the tool result content from the PostToolUse JSON.
/// Handles both `"content":"…"` and Anthropic content-block format.
fn extract_content(raw: &str) -> Option<String> {
    // Try plain string first
    if let Some(s) = extract_string_field(raw, "content") {
        if !s.trim().is_empty() {
            return Some(crate::json_util::unescape_str(&s));
        }
    }
    // Try `"text":"…"` (Anthropic content-block format)
    let mut out = String::new();
    let mut rest = raw;
    while let Some(idx) = rest.find("\"text\":") {
        let after = &rest[idx + 7..];
        let after = after.trim_start();
        if let Some(stripped) = after.strip_prefix('"') {
            if let Some(end) = find_unescaped_quote(stripped) {
                out.push_str(&crate::json_util::unescape_str(&stripped[..end]));
                out.push('\n');
            }
        }
        rest = &rest[idx + 7..];
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn extract_string_field(raw: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\":", key);
    let mut rest = raw;
    while let Some(idx) = rest.find(&pat) {
        let after = &rest[idx + pat.len()..];
        let after = after.trim_start();
        if let Some(stripped) = after.strip_prefix('"') {
            if let Some(end) = find_unescaped_quote(stripped) {
                let val = &stripped[..end];
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
        rest = &rest[idx + pat.len()..];
    }
    None
}

/// Byte offset of the first `"` in `s` that terminates a JSON string — i.e. the
/// first `"` not part of an escape sequence. A naive `find('"')` stops at the
/// escaped quote inside values like `class=\"grid\"`, truncating the content to
/// its pre-first-quote prefix; for DOM snapshots that prefix is constant across
/// calls, so distinct snapshots would all be cut to the same body.
fn find_unescaped_quote(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2, // skip the escaped char (\" or \\ etc.)
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn read_rewrite_is_object_shaped() {
        let raw = r#"{"tool_name":"Read","tool_input":{"file_path":"/tmp/a.rs"},"tool_response":{"type":"text","file":{"filePath":"/tmp/a.rs","content":"x","numLines":900,"startLine":1,"totalLines":900}}}"#;
        let out = render_updated_output(raw, "Read", "line1\nline2");
        assert!(
            out.contains(r#""updatedToolOutput":{"type":"text","file":{"filePath":"/tmp/a.rs""#)
        );
        assert!(out.contains(r#""content":"line1\nline2""#));
        assert!(out.contains(r#""numLines":2"#));
        assert!(out.contains(r#""totalLines":900"#));
    }

    #[test]
    fn non_read_rewrite_stays_string() {
        let out = render_updated_output("{}", "Grep", "note");
        assert!(out.contains(r#""updatedToolOutput":"note""#));
    }

    fn tmp() -> std::path::PathBuf {
        static CTR: AtomicU64 = AtomicU64::new(0);
        let n = CTR.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "squeez_compress_output_{}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            n
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn empty_input_exits_cleanly() {
        let dir = tmp();
        let cfg = Config::default();
        assert_eq!(run_with("", "Read", &dir, &cfg), 0);
        assert_eq!(run_with("  ", "Read", &dir, &cfg), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_content_field_exits_cleanly() {
        let dir = tmp();
        let cfg = Config::default();
        let json = r#"{"tool_name":"Read","tool_result":{}}"#;
        assert_eq!(run_with(json, "Read", &dir, &cfg), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_escape_handles_special_chars() {
        assert_eq!(crate::json_util::escape_str("a\"b"), r#"a\"b"#);
        assert_eq!(crate::json_util::escape_str("a\nb"), r"a\nb");
        assert_eq!(crate::json_util::escape_str("a\\b"), r"a\\b");
    }

    #[test]
    fn small_content_not_compressed() {
        let dir = tmp();
        let cfg = Config::default();
        let json = r#"{"tool_name":"Read","tool_result":{"content":"hello world"}}"#;
        // Small content: no summarize → exit 0, no stdout
        assert_eq!(run_with(json, "Read", &dir, &cfg), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_preamble_is_stripped() {
        let dir = tmp();
        let cfg = Config { mode: crate::config::Mode::Ultra, ..Config::default() };
        let content = "The file /a/b.rs has been updated successfully. Here's the result of running `cat -n` on a snippet of the edited file:\n     1\thello\n     2\tworld";
        let json = format!(
            r#"{{"tool_name":"Edit","tool_result":{{"content":"{}"}}}}"#,
            content
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        );
        let rewrite = compute_rewrite(&json, "Edit", &cfg);
        assert!(rewrite.is_some(), "Edit preamble should be stripped");
        let out = rewrite.unwrap();
        assert!(
            !out.contains("Here's the result of running"),
            "verbose preamble survived: {}",
            out
        );
        assert!(out.contains("hello"), "snippet must remain");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_without_preamble_passes_through() {
        let dir = tmp();
        let cfg = Config::default();
        let json = r#"{"tool_name":"Edit","tool_result":{"content":"File written."}}"#;
        // No verbose preamble → no rewrite emitted.
        assert!(compute_rewrite(json, "Edit", &cfg).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_strip_disabled_by_config() {
        let dir = tmp();
        let cfg = Config { strip_edit_preamble: false, ..Config::default() };
        let content = "The file /a.rs has been updated successfully. Here's the result of running `cat -n` on a snippet of the edited file:\n     1\thi";
        let json = format!(
            r#"{{"tool_name":"Edit","tool_result":{{"content":"{}"}}}}"#,
            content
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        );
        // With strip disabled: Edit returns None (no other compression for Edit).
        assert!(compute_rewrite(&json, "Edit", &cfg).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_is_never_summarized_even_with_error_marker() {
        // Read is a structured payload (source/config/data), not log output —
        // see the is_structured_payload comment above. A stray "error:" line
        // (e.g. a comment, a string literal) must not trigger the dense
        // log summarizer regardless of line count or threshold.
        let dir = tmp();
        let cfg = Config::default();
        let mut lines = Vec::with_capacity(200);
        lines.push("error: synthetic".to_string());
        for i in 1..200 {
            lines.push(format!("line {}", i));
        }
        let content = lines.join("\n");
        let json = format!(
            r#"{{"tool_name":"Read","tool_result":{{"content":"{}"}}}}"#,
            content
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        );
        let rewrite = compute_rewrite(&json, "Read", &cfg);
        assert!(
            rewrite.is_none(),
            "Read must never be replaced by the dense summarizer"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_edit_preamble_helper_handles_missing_anchor() {
        assert!(strip_edit_preamble("just a plain message").is_none());
        assert!(strip_edit_preamble("").is_none());
    }

}
