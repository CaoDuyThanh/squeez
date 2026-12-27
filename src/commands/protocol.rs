//! Auto-teach payload that documents squeez to the LLM consuming its output.
//!
//! Ships a hardcoded "memory protocol" + marker spec inside the response so
//! the calling LLM learns the rules of the system on first contact rather than
//! via configuration files.
//!
//! These constants are intentionally short — they live inside every status /
//! protocol response, so any bloat is paid on every call. Keep under ~1500
//! characters combined.

/// High-level protocol the LLM should follow when reading squeez output.
pub const SQUEEZ_PROTOCOL: &str = "\
squeez protocol (read once per session):

1. `# squeez [...]` header — one line: token IN→OUT and line count. Its
   `| squeez_retrieve key=\"K\"` tail means the original is stashed (MCP
   `squeez_retrieve`, or Bash `squeez retrieve K`). No header = raw output.
2. `squeez:summary` — dense summaries for huge outputs. Original at
   `~/.claude/squeez/sessions/{date}.jsonl`. Errors + last 20 lines verbatim.
3. MCP tools (use before re-running):
   Context: `squeez_recent_calls` `squeez_seen_files` `squeez_seen_errors`
   `squeez_seen_error_details` `squeez_context_pressure`
   Session: `squeez_session_summary` `squeez_session_detail` `squeez_session_stats`
   `squeez_session_efficiency` `squeez_agent_costs`
   History: `squeez_prior_summaries` `squeez_search_history` `squeez_file_history`
   `squeez_protocol`
   Retrieve: `squeez_retrieve` (expand a stashed key, optional start_line/count
   slice) `squeez_stash_search` (find a stashed key by meaning, no exact key needed)
6. Browser verify: screenshots cost ~20-90K tokens each and cannot be
   compressed. Prefer read_page/DOM text; never navigate+screenshot a URL
   already loaded unless pixels changed.
7. Do not self-pipe test/build output (`npm test | tail`). Run plain —
   squeez condenses failures-only; piping through tail or head only drops lines it already chose.
";

/// Specification of the structured markers squeez may inject into output.
pub const SQUEEZ_MARKERS_SPEC: &str = "\
markers:

* `# squeez [cmd] IN→OUT tok (N lines) | squeez_retrieve key=\"K\"` — Header.
  The key tail is present only when the original is stashed.
* `squeez:summary cmd=<short>` — Dense summary (total_lines, unique_files,
  errors, test_summary, tail_preserved=N + verbatim last N lines).
* `# read a body: sed -n A,Bp <path>` — Signature-only view; read bodies with sed.
* `{\"squeez\":\"summary\",...}` — JSON envelope (cmd, total, files, errors).
* Success collapse (`ok git push (…)`) and `<file>: N matches` lines are content.
* Anything else squeez-authored is not tool output: advisories live in the
  statusline, `squeez status` and `squeez doctor`.
";

/// Combined payload returned by the MCP `squeez_protocol` tool and by
/// `squeez status --for-llm`. Single allocation, no formatting at call time.
///
/// **Cache stability (P3, issue #7):** this function must be byte-stable
/// across calls — its output lives in tool-result text that is cached by
/// Claude. Any drift would push us off the cache. The two consts above are
/// `&'static str`, and the formatting is purely concatenative; tests in
/// `tests/it/test_cache_stability.rs` lock the invariant in.
pub fn full_payload() -> String {
    let mut s = String::with_capacity(SQUEEZ_PROTOCOL.len() + SQUEEZ_MARKERS_SPEC.len() + 2);
    s.push_str(SQUEEZ_PROTOCOL);
    s.push('\n');
    s.push_str(SQUEEZ_MARKERS_SPEC);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_is_nonempty() {
        assert!(SQUEEZ_PROTOCOL.len() > 200);
        assert!(SQUEEZ_MARKERS_SPEC.len() > 200);
    }

    #[test]
    fn full_payload_includes_both() {
        let p = full_payload();
        assert!(p.contains("squeez protocol"));
        assert!(p.contains("markers:"));
    }

    #[test]
    fn payload_under_3kb() {
        // Hard ceiling so this never bloats unnoticed. Current size ~2.4 KB.
        // Bump deliberately if you add a documented marker; do not bump
        // because of phrasing creep.
        let n = full_payload().len();
        assert!(n < 3072, "payload too large: {} bytes", n);
    }

    #[test]
    fn payload_documents_all_mcp_tools() {
        let p = full_payload();
        for tool in [
            "squeez_recent_calls",
            "squeez_seen_files",
            "squeez_seen_errors",
            "squeez_seen_error_details",
            "squeez_context_pressure",
            "squeez_session_summary",
            "squeez_session_detail",
            "squeez_session_stats",
            "squeez_session_efficiency",
            "squeez_agent_costs",
            "squeez_prior_summaries",
            "squeez_search_history",
            "squeez_file_history",
            "squeez_protocol",
            "squeez_retrieve",
            "squeez_stash_search",
        ] {
            assert!(p.contains(tool), "payload missing mention of {}", tool);
        }
    }

    #[test]
    fn payload_documents_us001_sig_mode_marker() {
        // US-001: the signature-only view documents its sed hint.
        let p = full_payload();
        assert!(
            p.contains("# read a body: sed -n A,Bp"),
            "payload missing the sig-mode sed hint from US-001"
        );
    }

    #[test]
    fn payload_documents_us002_memory_file_warning() {
        // US-002: the memory-file size warning is not a tool-output marker any more.
        let p = full_payload();
        assert!(
            !p.contains("memory file over"),
            "removed size warning must not be documented as a tool-output marker"
        );
    }

    #[test]
    fn payload_documents_e4_stash_search() {
        // E4: stash search + slice-retrieve capability.
        let p = full_payload();
        assert!(p.contains("squeez_stash_search"), "payload missing squeez_stash_search mention");
        assert!(p.contains("start_line"), "payload missing retrieve slicing mention");
    }

    #[test]
    fn payload_documents_us003_structured_summary_json() {
        // US-003: structured summary JSON envelope marker.
        let p = full_payload();
        assert!(
            p.contains("\"squeez\":\"summary\""),
            "payload missing structured summary JSON marker from US-003"
        );
    }
}
