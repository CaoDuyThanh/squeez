//! Lossless "normal" mode: the only transform Normal runs (see
//! `docs/lossless-normal-mode.md`, section 8).
//!
//! Information is kept: every line's text and order, blank lines included.
//! Noise is removed or rewritten:
//!   - ANSI escape sequences;
//!   - carriage-return progress frames: only the last `\r`-separated segment
//!     of a line is what the terminal showed, so only that segment is kept;
//!   - trailing whitespace;
//!   - lines made of spinner glyphs only.
//!
//! A run of identical consecutive lines is written once as `line  [×N]` when
//! that is strictly shorter than the run, so the position and value of every
//! line survive. Non-adjacent repeats are never merged.
//!
//! Nothing here truncates, summarizes, groups, ranks or templates. The output
//! is never larger than the input.

use super::smart_filter::strip_ansi;

const SPINNER_CHARS: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// The lossless pass over a command's output lines.
pub fn apply(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut run: Option<(String, usize)> = None;
    for raw in &lines {
        let Some(line) = clean(raw) else { continue };
        match run.as_mut() {
            Some((prev, n)) if *prev == line => *n += 1,
            _ => {
                if let Some((prev, n)) = run.take() {
                    emit(&mut out, prev, n);
                }
                run = Some((line, 1));
            }
        }
    }
    if let Some((prev, n)) = run.take() {
        emit(&mut out, prev, n);
    }
    out
}

/// The lossless cleaning of each line, without the repeat collapse: what a
/// rewriter's parser reads (T-264). Lines that are pure noise are dropped.
pub fn clean_lines(lines: &[String]) -> Vec<String> {
    lines.iter().filter_map(|raw| clean(raw)).collect()
}

/// The size of a listing in bytes, each line counted with its newline: the measure every
/// never-larger guard uses (T-298: one copy, here).
pub fn bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

/// One input line with noise removed, or `None` when the whole line is noise.
fn clean(raw: &str) -> Option<String> {
    let mut s = strip_ansi(raw);
    if s.ends_with('\r') {
        s.pop();
    }
    if let Some(idx) = s.rfind('\r') {
        s = s[idx + 1..].to_string();
    }
    let s = s.trim_end().to_string();
    if is_spinner_only(&s) {
        return None;
    }
    Some(s)
}

/// Push a run of `n` copies of `line`, as a count tag only when that is
/// strictly shorter than writing the copies out (bytes, separators included).
fn emit(out: &mut Vec<String>, line: String, n: usize) {
    if n >= 2 {
        let tag = format!("{line}  [×{n}]");
        if tag.len() < n * line.len() + (n - 1) {
            out.push(tag);
            return;
        }
    }
    for _ in 0..n {
        out.push(line.clone());
    }
}

/// True when the line holds at least one spinner glyph and nothing but spinner
/// glyphs and whitespace. A spinner next to text is text, so it stays.
fn is_spinner_only(s: &str) -> bool {
    let mut glyphs = 0usize;
    for c in s.chars() {
        if SPINNER_CHARS.contains(&c) {
            glyphs += 1;
        } else if !c.is_whitespace() {
            return false;
        }
    }
    glyphs > 0
}

#[cfg(test)]
mod tests {
    use super::{apply, bytes};
    use crate::rewrite::testutil::v;

    #[test]
    fn ordinary_lines_pass_through_in_order() {
        let input = v(&["a", "", "b  c", "  indented", "d"]);
        assert_eq!(apply(input.clone()), input);
    }

    #[test]
    fn ansi_is_removed_text_is_kept() {
        assert_eq!(apply(v(&["\x1b[31mERROR\x1b[0m: boom"])), v(&["ERROR: boom"]));
    }

    #[test]
    fn carriage_return_frames_keep_only_the_last_segment() {
        assert_eq!(apply(v(&["10%\r50%\r100% done"])), v(&["100% done"]));
    }

    #[test]
    fn crlf_line_endings_lose_only_the_cr() {
        assert_eq!(apply(v(&["first\r", "second"])), v(&["first", "second"]));
    }

    #[test]
    fn trailing_whitespace_is_trimmed() {
        assert_eq!(apply(v(&["x   ", "\t"])), v(&["x", ""]));
    }

    #[test]
    fn spinner_only_lines_are_dropped_but_spinner_text_stays() {
        assert_eq!(
            apply(v(&["⠋", "⠙ ⠹", "⠋ installing deps"])),
            v(&["⠋ installing deps"])
        );
    }

    #[test]
    fn consecutive_identical_lines_collapse_only_when_shorter() {
        let long = "x".repeat(40);
        let input: Vec<String> = std::iter::repeat_n(long.clone(), 5).collect();
        let out = apply(input);
        assert_eq!(out, vec![format!("{long}  [×5]")]);
    }

    #[test]
    fn short_runs_are_written_out_in_full() {
        // "a  [×2]" is longer than "a\na": keep both lines.
        assert_eq!(apply(v(&["a", "a"])), v(&["a", "a"]));
    }

    #[test]
    fn non_adjacent_repeats_are_never_merged() {
        let input = v(&["same line here", "other", "same line here"]);
        assert_eq!(apply(input.clone()), input);
    }

    #[test]
    fn output_is_never_longer_than_input() {
        let input: Vec<String> = (0..300)
            .map(|i| if i % 7 < 3 { "repeat me please".to_string() } else { format!("line {i}") })
            .collect();
        let raw: usize = bytes(&input);
        let out = apply(input);
        let lean: usize = bytes(&out);
        assert!(lean <= raw, "{lean} > {raw}");
    }

    /// Acceptance: a huge output is sent in full. A 14397-line diff with no
    /// noise comes back line for line, in order.
    #[test]
    fn fourteen_thousand_lines_survive_in_full_and_in_order() {
        let input: Vec<String> = (0..14_397)
            .map(|i| format!("+    let value_{i} = compute({i}, \"path/{i}.rs\");"))
            .collect();
        assert_eq!(apply(input.clone()), input);
    }
}
