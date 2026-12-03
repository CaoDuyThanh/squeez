//! Advisories: squeez's warnings about the session (budget pressure, agent cost,
//! bursts, cache state, nudges, observer warnings, sensitive paths, refused
//! stashes). None of them is tool output. Each one is appended to
//! `sessions/advisories.jsonl`, and only the statusline, `squeez status` and
//! `squeez doctor` read it back. Nothing here reaches the model unless the
//! person runs one of those commands.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::context::cache::SessionContext;
use crate::json_util::{self, JsonValue};

/// File name under the sessions directory.
pub const LOG_FILE: &str = "advisories.jsonl";
/// Lines kept. Past this, the oldest entries are dropped on the next write.
const KEEP: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advisory {
    pub ts: u64,
    pub kind: String,
    pub text: String,
}

pub fn log_path(sessions_dir: &Path) -> PathBuf {
    sessions_dir.join(LOG_FILE)
}

/// One JSONL line, without the newline. The kind is a fixed slug, so only the
/// text needs escaping.
pub fn encode(a: &Advisory) -> String {
    format!(
        "{{\"ts\":{},\"kind\":\"{}\",\"text\":\"{}\"}}",
        a.ts,
        a.kind,
        json_util::escape_str(&a.text)
    )
}

/// Parse one line written by `encode`. `None` for anything malformed.
pub fn decode(line: &str) -> Option<Advisory> {
    let v = json_util::parse_value(line.trim()).filter(JsonValue::is_obj)?;
    let ts = match v.get("ts")? {
        JsonValue::Num(n) if *n >= 0.0 && n.fract() == 0.0 => *n as u64,
        _ => return None,
    };
    Some(Advisory {
        ts,
        kind: v.get("kind")?.as_str()?.to_string(),
        text: v.get("text")?.as_str()?.to_string(),
    })
}

/// The kind of a warning an observer queued. Queued warnings carry no kind of
/// their own, so it is read from the text.
pub fn classify(text: &str) -> &'static str {
    const RULES: &[(&str, &str)] = &[
        ("host payload changed", "host_canary"),
        ("quota/plan-limit", "quota"),
        ("HIGH CALL RATE", "call_rate"),
        ("revisiting ", "repeated_navigate"),
        ("cross-agent dup", "cross_agent_dup"),
        ("cumulative sub-agent output", "subagent_total"),
        ("sensitive-looking path", "sensitive_path"),
    ];
    RULES
        .iter()
        .find(|(needle, _)| text.contains(needle))
        .map(|(_, kind)| *kind)
        .unwrap_or("other")
}

/// Append one advisory. Skipped when the newest entry of the same kind has the
/// same text, so a standing condition is recorded once, not on every call.
/// Fail-open: a write error loses the advisory, never the tool call.
pub fn record(sessions_dir: &Path, kind: &str, text: &str, now: u64) {
    let path = log_path(sessions_dir);
    let body = std::fs::read_to_string(&path).unwrap_or_default();
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    let newest_same_kind = lines
        .iter()
        .rev()
        .filter_map(|l| decode(l))
        .find(|a| a.kind == kind);
    if newest_same_kind.is_some_and(|a| a.text == text) {
        return;
    }
    let line = encode(&Advisory {
        ts: now,
        kind: kind.to_string(),
        text: text.to_string(),
    });
    if lines.len() < KEEP {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| writeln!(f, "{line}"));
    } else {
        let mut out = String::new();
        for kept in &lines[lines.len() + 1 - KEEP..] {
            out.push_str(kept);
            out.push('\n');
        }
        out.push_str(&line);
        out.push('\n');
        let _ = std::fs::write(&path, out);
    }
}

/// Every readable entry, oldest first.
pub fn read_all(sessions_dir: &Path) -> Vec<Advisory> {
    std::fs::read_to_string(log_path(sessions_dir))
        .unwrap_or_default()
        .lines()
        .filter_map(decode)
        .collect()
}

/// Entries written at or after `session_start`. A zero start means no session
/// is known, so every entry counts.
pub fn this_session(entries: &[Advisory], session_start: u64) -> Vec<&Advisory> {
    entries.iter().filter(|a| a.ts >= session_start).collect()
}

/// The statusline segment. `None` when nothing is recorded, so a quiet session
/// shows nothing.
pub fn statusline_segment(count: usize) -> Option<String> {
    (count > 0).then(|| format!("| ! {count} advisories"))
}

/// Age of an entry relative to `now`, e.g. `40s ago`, `3m ago`, `2h ago`.
pub fn age(now: u64, ts: u64) -> String {
    let s = now.saturating_sub(ts);
    match s {
        0..=59 => format!("{s}s ago"),
        60..=3599 => format!("{}m ago", s / 60),
        _ => format!("{}h ago", s / 3600),
    }
}

/// `squeez status` advisory block: the count, then the newest `limit` entries
/// first, one line each.
pub fn status_report(entries: &[&Advisory], now: u64, limit: usize) -> String {
    if entries.is_empty() {
        return "advisories this session: none\n".to_string();
    }
    let mut out = format!("advisories this session: {}\n", entries.len());
    for a in entries.iter().rev().take(limit) {
        out.push_str(&format!("  {} {}: {}\n", age(now, a.ts), a.kind, a.text));
    }
    out
}

/// One `squeez doctor` line: how many advisories this session recorded, by kind.
pub fn doctor_line(entries: &[&Advisory]) -> String {
    if entries.is_empty() {
        return "advisories this session: 0".to_string();
    }
    let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
    for a in entries {
        *by_kind.entry(a.kind.as_str()).or_insert(0) += 1;
    }
    let kinds = by_kind
        .iter()
        .map(|(k, n)| format!("{k} {n}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "advisories this session: {} recorded ({kinds}); shown here, never in tool output",
        entries.len()
    )
}

/// Advisories derived from session state alone: budget pressure, agent cost and
/// bursts. Shared by the Bash wrap and the PostToolUse path, so they fire for
/// every tool (a fan-out of Agent or WebFetch calls never runs Bash).
pub fn economy(ctx: &SessionContext, cfg: &Config) -> Vec<(&'static str, String)> {
    use crate::economy::{agent_tracker, burn_rate};
    let mut out = Vec::new();
    if let Some(w) = burn_rate::pressure_warning(ctx, cfg) {
        out.push(("budget", w));
    }
    if let Some(w) = agent_tracker::agent_cost_warning(ctx, cfg) {
        out.push(("agents", w));
    }
    if let Some(w) = agent_tracker::burst_warning(ctx, cfg) {
        out.push(("burst", w));
    }
    out
}

/// Cache-idle text once the idle time reaches the threshold (0 disables).
pub fn cache_idle_text(idle_secs: u64, threshold_secs: u64) -> Option<String> {
    (threshold_secs > 0 && idle_secs >= threshold_secs).then(|| {
        format!(
            "cache idle {idle_secs}s — 5-min ephemeral cache may have expired; \
             next turn re-creates context at full write cost"
        )
    })
}

/// High cache-read text: cache reads past 10K tokens and at least 50x the
/// non-cached I/O. Callers claim the once-per-session nudge themselves.
pub fn cache_ratio_text(cache_read: u64, io: u64) -> Option<String> {
    let io = io.max(1);
    (cache_read > 10_000 && cache_read / io >= 50).then(|| {
        format!(
            "HIGH CACHE RATIO — cache_read {}K vs I/O {}K (~{}×) — context is very large; \
             consider /compact or trimming CLAUDE.md",
            cache_read / 1000,
            io / 1000,
            cache_read / io
        )
    })
}

/// Oversized sub-agent return text, when the content exceeds `warn_tokens`
/// (0 disables).
pub fn subagent_size_text(content_tokens: usize, warn_tokens: usize) -> Option<String> {
    (warn_tokens > 0 && content_tokens > warn_tokens).then(|| {
        format!(
            "sub-agent returned ~{}K tokens into the parent context; next time have it \
             write detail to a file and return a <=2K summary + path",
            (content_tokens / 1000).max(1)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ts: u64, kind: &str, text: &str) -> Advisory {
        Advisory {
            ts,
            kind: kind.into(),
            text: text.into(),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("squeez-advisories-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn encode_decode_round_trips_quotes_newlines_and_unicode() {
        let a = entry(1_700_000_000, "nudge", "a \"quoted\"\nline\twith ×3 and — dash");
        assert_eq!(decode(&encode(&a)), Some(a));
    }

    #[test]
    fn decode_rejects_malformed_lines() {
        assert_eq!(decode("not json"), None);
        assert_eq!(decode(r#"{"ts":-1,"kind":"x","text":"y"}"#), None);
        assert_eq!(decode(r#"{"ts":1.5,"kind":"x","text":"y"}"#), None);
        assert_eq!(decode(r#"{"ts":1,"kind":"x"}"#), None);
    }

    #[test]
    fn classify_maps_each_observer_warning_and_defaults_to_other() {
        assert_eq!(classify("[squeez: host payload changed (pre-tool-use: x)]"), "host_canary");
        assert_eq!(classify("quota/plan-limit error seen ×2 via Bash"), "quota");
        assert_eq!(classify("HIGH CALL RATE — 40 tool calls in 60s"), "call_rate");
        assert_eq!(classify("revisiting app.co/dash (30s since last visit)"), "repeated_navigate");
        assert_eq!(classify("cross-agent dup — 2 file(s) already read"), "cross_agent_dup");
        assert_eq!(classify("cumulative sub-agent output ~90K tokens"), "subagent_total");
        assert_eq!(classify("path .env references a sensitive-looking path"), "sensitive_path");
        assert_eq!(classify("something new"), "other");
    }

    #[test]
    fn record_appends_and_skips_a_repeat_of_the_newest_same_kind() {
        let d = dir("dedup");
        record(&d, "budget", "budget low", 10);
        record(&d, "budget", "budget low", 11); // same kind, same text: skipped
        record(&d, "nudge", "hint", 12);
        record(&d, "budget", "budget lower", 13); // text changed: kept
        let all = read_all(&d);
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0].ts, 10);
        assert_eq!(all[2].text, "budget lower");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn record_keeps_only_the_newest_entries_past_the_cap() {
        let d = dir("cap");
        for i in 0..(KEEP as u64 + 20) {
            record(&d, "nudge", &format!("hint {i}"), i);
        }
        let all = read_all(&d);
        assert_eq!(all.len(), KEEP, "one cap-sized window");
        assert_eq!(all.last().unwrap().text, format!("hint {}", KEEP as u64 + 19));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn this_session_counts_from_the_session_start_and_zero_means_all() {
        let es = vec![entry(5, "a", "x"), entry(10, "a", "y"), entry(20, "b", "z")];
        assert_eq!(this_session(&es, 10).len(), 2);
        assert_eq!(this_session(&es, 0).len(), 3);
        assert!(this_session(&es, 99).is_empty());
    }

    #[test]
    fn statusline_segment_is_silent_when_nothing_is_recorded() {
        assert_eq!(statusline_segment(0), None);
        assert_eq!(statusline_segment(3).as_deref(), Some("| ! 3 advisories"));
    }

    #[test]
    fn status_report_lists_newest_first_and_respects_the_limit() {
        let a = entry(100, "budget", "first");
        let b = entry(400, "nudge", "second");
        let c = entry(700, "burst", "third");
        let refs = vec![&a, &b, &c];
        let out = status_report(&refs, 760, 2);
        assert!(out.starts_with("advisories this session: 3\n"), "{out}");
        assert!(out.contains("  1m ago burst: third"), "{out}");
        assert!(out.contains("  6m ago nudge: second"), "{out}");
        assert!(!out.contains("first"), "limit 2 keeps only the newest two: {out}");
        assert_eq!(status_report(&[], 0, 5), "advisories this session: none\n");
    }

    #[test]
    fn age_picks_the_coarsest_unit_that_fits() {
        assert_eq!(age(30, 10), "20s ago");
        assert_eq!(age(200, 10), "3m ago");
        assert_eq!(age(7300, 10), "2h ago");
        assert_eq!(age(5, 10), "0s ago", "a future timestamp does not underflow");
    }

    #[test]
    fn doctor_line_counts_by_kind() {
        let a = entry(1, "budget", "x");
        let b = entry(2, "nudge", "y");
        let c = entry(3, "nudge", "z");
        let line = doctor_line(&[&a, &b, &c]);
        assert!(line.contains("3 recorded"), "{line}");
        assert!(line.contains("budget 1, nudge 2"), "{line}");
        assert_eq!(doctor_line(&[]), "advisories this session: 0");
    }

    #[test]
    fn cache_idle_needs_the_threshold_and_a_nonzero_setting() {
        assert_eq!(cache_idle_text(299, 300), None);
        assert!(cache_idle_text(300, 300).unwrap().starts_with("cache idle 300s"));
        assert_eq!(cache_idle_text(10_000, 0), None, "0 disables");
    }

    #[test]
    fn cache_ratio_needs_size_and_a_fifty_times_ratio() {
        assert_eq!(cache_ratio_text(10_000, 1), None, "not above 10K");
        assert_eq!(cache_ratio_text(60_000, 2_000), None, "30x is below 50x");
        let w = cache_ratio_text(600_000, 4_000).unwrap();
        assert!(w.contains("~150×") && w.contains("HIGH CACHE RATIO"), "{w}");
        assert!(cache_ratio_text(600_000, 0).is_some(), "io of 0 floors to 1, no panic");
    }

    #[test]
    fn subagent_size_needs_a_nonzero_threshold_and_an_excess() {
        assert_eq!(subagent_size_text(5_000, 5_000), None);
        assert_eq!(subagent_size_text(90_000, 0), None, "0 disables");
        let w = subagent_size_text(90_000, 5_000).unwrap();
        assert!(w.contains("~90K tokens"), "{w}");
    }
}
