//! The generic fallback of `docs/command-formats.md` section 4, one test per mode
//! (T-271, item 3). A command with no family and no handler goes through it.

use squeez::config::{Config, Mode};
use squeez::filter;

fn compress(mode: Mode, lines: Vec<String>) -> Vec<String> {
    filter::compress("someunknowncommand --flag", lines, &Config { mode, ..Config::default() })
}

#[test]
fn normal_is_the_lossless_pass() {
    // ANSI codes, trailing spaces, a spinner-only line are removed; a run of the
    // same line is written once with its count. Nothing else changes.
    let lines = vec![
        "\x1b[31mred\x1b[0m   ".to_string(),
        "⠋".to_string(),
        "same".to_string(),
        "same".to_string(),
        "same".to_string(),
        "end".to_string(),
    ];
    assert_eq!(
        compress(Mode::Normal, lines),
        vec!["red".to_string(), "same  [×3]".to_string(), "end".to_string()]
    );
}

#[test]
fn ultra_is_head_failures_and_tail_with_gaps_marked() {
    // 60 lines: the first 10 and the last 10 are kept; a failure line in the middle
    // is kept with one line of context and its line number; the rest is `...`.
    let mut lines: Vec<String> = (1..=60).map(|i| format!("step {i}")).collect();
    lines[29] = "error: disk full".to_string();
    let out = compress(Mode::Ultra, lines);

    assert_eq!(out[0], "step 1");
    assert_eq!(out[9], "step 10");
    assert!(out.contains(&"L30:error: disk full".to_string()), "{out:?}");
    assert!(out.contains(&"L29:step 29".to_string()), "the context line is numbered too: {out:?}");
    assert!(out.iter().any(|l| l.starts_with("... +") && l.ends_with(" lines")), "gaps are marked with their count: {out:?}");
    assert_eq!(out[out.len() - 1], "step 60");
    assert_eq!(out[out.len() - 10], "step 51");
    assert!(out.len() < 60, "the middle is dropped");
}
