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
use crate::strategies::truncation;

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
    let (hits, around) = failure_context(lines);
    for j in around {
        chosen.insert(j, true);
    }
    let mut out = Vec::with_capacity(chosen.len() + 2);
    let mut prev: Option<usize> = None;
    for (&i, &prefixed) in &chosen {
        if let Some(p) = prev {
            if i > p + 1 {
                out.push(skipped(i - p - 1));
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

/// The failure lines Ultra keeps: every matching line (`hits`), and the indices that are kept with
/// them (`around`): the first `MAX_MATCHES` matches, each with the line before and after it.
fn failure_context(lines: &[String]) -> (Vec<usize>, Vec<usize>) {
    let n = lines.len();
    let hits: Vec<usize> = (0..n).filter(|&i| is_failure_line(&lines[i])).collect();
    let mut around = Vec::new();
    for &i in hits.iter().take(MAX_MATCHES) {
        for j in [i.saturating_sub(1), i, i + 1] {
            if j < n {
                around.push(j);
            }
        }
    }
    (hits, around)
}

/// The marker of a run of `n` skipped lines: `... +N lines`. Ultra and the shrink print it.
pub fn skipped(n: usize) -> String {
    format!("... +{}", counted(n, "line", "lines"))
}

/// The first and last lines a shrink never drops.
const SHRINK_EDGE: usize = 3;
/// The largest share of the bytes a shrink removes: the target is clamped to this.
pub const MAX_SHRINK: f64 = 0.95;

/// Lines of `lines` shrunk by about `target` (a fraction of the bytes), for output that has no
/// layout. Start from the lossless pass; when it is still over `(1 - target) * bytes(lines)`, drop
/// lines, lowest relevance first (`truncation::score`, equal scores: the later line first), until
/// the size, markers included, is at most that. A line is dropped only when that makes the output
/// smaller. Never dropped: the first and last `SHRINK_EDGE`
/// lines and the failure lines with their context (`failure_context`, Ultra's selection). Every run
/// of dropped lines is one `... +N lines` marker. Never larger than the input; a target of 0 (or
/// less) is the lossless pass.
pub fn shrink_to_target(lines: &[String], target: f64) -> Vec<String> {
    let base = normal::apply(lines.to_vec());
    // A target of 0 (or less, or NaN) is the lossless pass, as it is for any output.
    if target.is_nan() || target <= 0.0 {
        return base;
    }
    let out = shrink_lines(base, normal::bytes(lines), target);
    // The lossless pass can be larger than its input (a repeat written as `line  [xN]`): never larger.
    if normal::bytes(&out) > normal::bytes(lines) {
        return lines.to_vec();
    }
    out
}

/// The core of `shrink_to_target`, for a `base` that is already the lossless output of the command
/// (the Normal rendering, chain sections included: `filter::compress`). The target is a share of
/// `input` bytes, the bytes of the raw output, so a `base` already within `(1 - target) * input` is
/// returned as it is. A shrink that comes out larger than `base` returns `base`.
pub fn shrink_lines(base: Vec<String>, input: usize, target: f64) -> Vec<String> {
    let target = if target.is_nan() { 0.0 } else { target.clamp(0.0, MAX_SHRINK) };
    if target <= 0.0 || base.is_empty() {
        return base;
    }
    let limit = (1.0 - target) * input as f64;
    let base_bytes = normal::bytes(&base);
    if base_bytes as f64 <= limit {
        return base;
    }
    let n = base.len();
    let mut protected = vec![false; n];
    for i in (0..SHRINK_EDGE.min(n)).chain(n.saturating_sub(SHRINK_EDGE)..n) {
        protected[i] = true;
    }
    for j in failure_context(&base).1 {
        protected[j] = true;
    }
    // Each line is scored once; the drop order is lowest score first, the later line first on a tie.
    let scores: Vec<i32> = (0..n).map(|i| truncation::score(&base[i], &[], i, n)).collect();
    let mut order: Vec<usize> = (0..n).filter(|&i| !protected[i]).collect();
    order.sort_by_key(|&i| (scores[i], std::cmp::Reverse(i)));

    // The size of the output as lines are dropped: each line's bytes leave, and the run it joins
    // trades its marker for one of the new length. Runs are found from their two ends.
    let marker = |len: usize| (skipped(len).len() + 1) as f64;
    let mut dropped = vec![false; n];
    let mut run_end_at = vec![0usize; n];
    let mut run_start_at = vec![0usize; n];
    let mut size = base_bytes as f64;
    // Passes over the candidates, lowest score first. A line is dropped only when that makes the
    // output smaller: a line whose marker costs as much as it saves stays. A skipped line can become
    // worth dropping once its neighbours are dropped (two runs and the line between them become one
    // marker), so the skipped ones are tried again, until a pass drops nothing or the size is in.
    let mut pending = order;
    while size > limit {
        let mut skipped_now = Vec::new();
        for &i in &pending {
            if size <= limit {
                break;
            }
            let left = i > 0 && dropped[i - 1];
            let right = i + 1 < n && dropped[i + 1];
            let start = if left { run_start_at[i - 1] } else { i };
            let end = if right { run_end_at[i + 1] } else { i };
            let mut change = marker(end - start + 1) - (base[i].len() + 1) as f64;
            if left {
                change -= marker(i - start);
            }
            if right {
                change -= marker(end - i);
            }
            if change >= 0.0 {
                skipped_now.push(i);
                continue;
            }
            size += change;
            dropped[i] = true;
            run_end_at[start] = end;
            run_start_at[end] = start;
        }
        if skipped_now.len() == pending.len() {
            break;
        }
        pending = skipped_now;
    }

    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if dropped[i] {
            let from = i;
            while i < n && dropped[i] {
                i += 1;
            }
            out.push(skipped(i - from));
        } else {
            out.push(base[i].clone());
            i += 1;
        }
    }
    // Markers can outweigh the lines they replace (a short line, dropped alone): never larger than
    // the base they cut.
    if normal::bytes(&out) > base_bytes {
        return base;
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

    fn log(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("step {i:03} processed item {}", i * 7)).collect()
    }

    #[test]
    fn a_target_of_zero_is_the_lossless_pass() {
        let lines = log(100);
        assert_eq!(shrink_to_target(&lines, 0.0), normal::apply(lines.clone()));
    }

    #[test]
    fn a_target_of_thirty_percent_is_within_seventy_percent_plus_one_line() {
        let lines = log(100);
        let out = shrink_to_target(&lines, 0.3);
        let longest = lines.iter().map(|l| l.len() + 1).max().unwrap() as f64;
        assert!(normal::bytes(&out) as f64 <= 0.7 * normal::bytes(&lines) as f64 + longest, "{out:?}");
        assert!(out.len() < lines.len());
    }

    #[test]
    fn a_target_of_95_percent_keeps_the_edges_and_every_failure_with_its_context() {
        let mut lines = log(100);
        lines[40] = "error: disk full".to_string();
        lines[70] = "panic: index out of range".to_string();
        let out = shrink_to_target(&lines, 0.95);
        for i in [0, 1, 2, 39, 40, 41, 69, 70, 71, 97, 98, 99] {
            assert!(out.contains(&lines[i]), "line {i} was dropped: {out:?}");
        }
    }

    #[test]
    fn every_dropped_run_is_one_marker_and_its_count_is_the_lines_it_replaced() {
        let lines = log(100);
        let out = shrink_to_target(&lines, 0.5);
        let (mut kept, mut replaced, mut after_marker) = (0, 0, false);
        for l in &out {
            let count = l.strip_prefix("... +").and_then(|rest| {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                matches!(&rest[digits.len()..], " line" | " lines").then(|| digits.parse::<usize>().ok()).flatten()
            });
            match count {
                Some(n) => {
                    assert!(!after_marker, "two markers in a row: {out:?}");
                    replaced += n;
                    after_marker = true;
                }
                None => {
                    kept += 1;
                    after_marker = false;
                }
            }
        }
        assert_eq!(kept + replaced, lines.len(), "{out:?}");
    }

    #[test]
    fn a_blank_input_gives_a_blank_output_and_an_empty_one_gives_empty() {
        assert!(shrink_to_target(&[], 0.3).is_empty());
        let blank = vec![String::new(), "   ".to_string()];
        assert!(shrink_to_target(&blank, 0.3).iter().all(|l| l.trim().is_empty()));
    }

    #[test]
    fn the_result_is_never_larger_than_the_input_and_two_runs_agree() {
        let inputs = [log(100), vec!["a".to_string(); 9], (0..30).map(|i| format!("x{i}")).collect::<Vec<_>>()];
        for lines in &inputs {
            for target in [0.1, 0.3, 0.5, 0.95] {
                let out = shrink_to_target(lines, target);
                assert!(normal::bytes(&out) <= normal::bytes(lines), "target {target}: {out:?}");
                assert_eq!(out, shrink_to_target(lines, target));
            }
        }
    }

    /// The number of lines a `... +N lines` marker stands for, or `None` for any other line.
    fn marker_count(line: &str) -> Option<usize> {
        let rest = line.strip_prefix("... +")?;
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        matches!(&rest[digits.len()..], " line" | " lines").then(|| digits.parse().ok()).flatten()
    }

    /// For each marker of `out`: its bytes, and the bytes of the lines it replaced (counted in `base`,
    /// the lossless pass of the input). The other lines of `out` must be `base`'s lines, in order.
    fn replaced_per_marker(base: &[String], out: &[String]) -> Vec<(usize, usize)> {
        let (mut j, mut found) = (0, Vec::new());
        for l in out {
            match marker_count(l) {
                Some(k) => {
                    let replaced: usize = base[j..j + k].iter().map(|b| b.len() + 1).sum();
                    found.push((l.len() + 1, replaced));
                    j += k;
                }
                None => {
                    assert_eq!(&base[j], l, "a kept line is the input's line: {out:?}");
                    j += 1;
                }
            }
        }
        assert_eq!(j, base.len(), "every line is kept or counted by a marker: {out:?}");
        found
    }

    #[test]
    fn a_marker_always_replaces_more_bytes_than_it_costs() {
        let mut inputs = vec![log(100), (0..60).map(|i| format!("{i:03} {}", "x".repeat(60))).collect::<Vec<_>>()];
        inputs.push((0..80).map(|i| if i % 2 == 0 { "y".repeat(50 + i) } else { String::new() }).collect());
        for lines in &inputs {
            let base = normal::apply(lines.clone());
            for target in [0.1, 0.3, 0.5, 0.95] {
                let out = shrink_to_target(lines, target);
                for (marker, replaced) in replaced_per_marker(&base, &out) {
                    assert!(replaced > marker, "target {target}: a {marker}-byte marker for {replaced} bytes: {out:?}");
                }
            }
        }
    }

    #[test]
    fn a_base_already_within_the_target_is_returned_as_it_is() {
        let base: Vec<String> = (0..10).map(|i| format!("short {i}")).collect();
        // The raw output was much larger than the base (a layout that already dropped its padding).
        let input = normal::bytes(&base) + 1000;
        assert_eq!(shrink_lines(base.clone(), input, 0.3), base);
    }

    #[test]
    fn an_isolated_blank_line_is_never_replaced_by_a_marker_of_its_own() {
        // Long lines with a blank line between each pair: a blank line dropped alone would cost a
        // whole `... +1 line` marker, which is longer than the blank line it removes.
        let lines: Vec<String> = (0..40).flat_map(|i| [format!("row {i:02} {}", "z".repeat(70)), String::new()]).collect();
        let out = shrink_to_target(&lines, 0.3);
        assert_eq!(out.iter().filter(|l| l.is_empty()).count(), 40, "every blank line is kept: {out:?}");
        assert!(normal::bytes(&out) as f64 <= 0.7 * normal::bytes(&lines) as f64 + 80.0, "{out:?}");
    }
}
