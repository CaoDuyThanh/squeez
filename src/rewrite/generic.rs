//! Generic renderers for unknown commands and unparsable output
//! (`docs/command-formats.md` section 4).
//!
//! - Normal: the existing lossless pass (ANSI, last CR segment, trailing
//!   whitespace, spinner-only lines, consecutive repeats as `line  [xN]`).
//! - Ultra: the first 10 lines, every line matching a failure word with one
//!   line of context (prefixed `L<n>:`, at most 40 matches), and the last 10.
//!   The `N lines` header is printed by wrap, not here.

use super::columns::counted;
use super::columns::more_counted;
use std::collections::BTreeMap;

use crate::rewrite::Level;
use crate::strategies::normal;

const HEAD: usize = 10;
const TAIL: usize = 10;
const MAX_MATCHES: usize = 40;
/// The message lines an Ultra keeps of one failing unit: its first line and seven more. One value
/// for the build and test families (T-298: eight families had their own copy).
pub const ULTRA_MESSAGE_LINES: usize = 8;
/// The raw lines an Ultra keeps at the end of a failing run (T-298: one copy, here).
pub const ULTRA_TAIL_LINES: usize = 15;
const FAILURE_WORDS: &[&str] = &[
    "error", "fail", "fatal", "panic", "exception", "traceback", "warning",
];

/// The generic rendering of `lines` at `level`.
pub fn render(lines: &[String], level: Level) -> Vec<String> {
    match level {
        Level::Normal => normal::apply(lines.to_vec()),
        Level::Ultra => ultra(lines),
    }
}

/// Section 4, Ultra. Head and tail verbatim; matched lines and their one line of
/// context prefixed `L<n>:` (1-based); `... +N lines` where N lines were skipped.
pub fn ultra(lines: &[String]) -> Vec<String> {
    let n = lines.len();
    // index -> true when the line is a match or its context (prefixed)
    let mut chosen: BTreeMap<usize, bool> = BTreeMap::new();
    for i in 0..n.min(HEAD) {
        chosen.insert(i, false);
    }
    for i in n.saturating_sub(TAIL)..n {
        chosen.entry(i).or_insert(false);
    }
    let hits: Vec<usize> = (0..n).filter(|&i| is_failure_line(&lines[i])).collect();
    for &i in hits.iter().take(MAX_MATCHES) {
        for j in [i.saturating_sub(1), i, i + 1] {
            if j < n {
                chosen.insert(j, true);
            }
        }
    }
    let mut out = Vec::with_capacity(chosen.len() + 2);
    let mut prev: Option<usize> = None;
    for (&i, &prefixed) in &chosen {
        if let Some(p) = prev {
            if i > p + 1 {
                out.push(format!("... +{}", counted(i - p - 1, "line", "lines")));
            }
        }
        if prefixed {
            out.push(format!("L{}:{}", i + 1, lines[i]));
        } else {
            out.push(lines[i].clone());
        }
        prev = Some(i);
    }
    if hits.len() > MAX_MATCHES {
        out.push(more_counted(hits.len() - MAX_MATCHES, "more matching line", "more matching lines"));
    }
    out
}

fn is_failure_line(line: &str) -> bool {
    let lc = line.to_lowercase();
    FAILURE_WORDS.iter().any(|w| lc.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_output_is_returned_whole() {
        let lines: Vec<String> = (0..5).map(|i| format!("line {i}")).collect();
        assert_eq!(ultra(&lines), lines);
    }

    #[test]
    fn head_and_tail_are_kept_and_the_middle_is_skipped() {
        let lines: Vec<String> = (0..50).map(|i| format!("row {i}")).collect();
        let out = ultra(&lines);
        assert_eq!(out.first().unwrap(), "row 0");
        assert_eq!(out.last().unwrap(), "row 49");
        // Rows 10..=39 are skipped: 30 lines, counted on the marker.
        assert!(out.contains(&"... +30 lines".to_string()), "{out:?}");
        assert!(out.len() < lines.len());
    }

    #[test]
    fn a_failure_line_keeps_one_line_of_context_with_its_number() {
        let mut lines: Vec<String> = (0..40).map(|i| format!("ok {i}")).collect();
        lines[20] = "error: disk full".to_string();
        let out = ultra(&lines);
        // index 20 is line 21 (1-based); its neighbours are the context lines.
        assert!(out.contains(&"L21:error: disk full".to_string()));
        assert!(out.contains(&"L20:ok 19".to_string()));
        assert!(out.contains(&"L22:ok 21".to_string()));
    }

    #[test]
    fn matches_are_capped_and_the_rest_is_counted() {
        let lines: Vec<String> = (0..100).map(|i| format!("panic at {i}")).collect();
        let out = ultra(&lines);
        assert!(out.contains(&"+60 more matching lines".to_string()));
    }

    #[test]
    fn normal_is_the_lossless_pass() {
        let lines = vec!["x  ".to_string(), "\x1b[31mred\x1b[0m".to_string()];
        assert_eq!(render(&lines, Level::Normal), vec!["x".to_string(), "red".to_string()]);
    }
}
