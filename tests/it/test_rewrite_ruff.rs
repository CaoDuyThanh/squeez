//! Ruff rewriter (T-266, `docs/command-formats.md` section 2.2): golden renderings
//! and oracles. Both raw captures are real `ruff` 0.17.3 `check` runs (full output
//! format, the default): one with eight violations of which three are fixable, one
//! clean.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "ruff";
const CMD: &str = "ruff check app";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("ruff has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn full_format_golden_and_oracles() {
    let raw = raw_case(FAMILY, "full_errors");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "full_errors", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    // Every failure's rule, message and file. The Ultra rendering is the grouped
    // form or, when that is larger, the Normal listing (T-272), so the needles are
    // the parts both layouts carry.
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "F401",
            "`os` imported but unused",
            "`sys` imported but unused",
            "UP035",
            "`typing.List` is deprecated",
            "SIM115",
            "Use a context manager for opening files",
            "UP006",
            "B006",
            "Do not use mutable data structures for argument defaults",
            "E722",
            "Do not use bare `except`",
            "S110",
            "`try`-`except`-`pass` detected",
            "models.py",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn normal_keeps_each_violation_and_the_fixable_marker() {
    let raw = raw_case(FAMILY, "full_errors");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.contains(&"  1:8 error F401* `os` imported but unused".to_string()));
    assert!(normal.contains(&"  18:5 error E722 Do not use bare `except`".to_string()));
    assert_eq!(normal.last().unwrap(), "errors: 8 | files: 1 | fixable: 3");
}

#[test]
fn clean_run_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "clean");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "clean", &normal, &ultra);
    assert_eq!(ultra, vec!["ok: clean".to_string()]);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn unknown_shape_falls_back_to_the_generic_renderer() {
    let raw: Vec<String> = vec!["error: unrecognized subcommand".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Normal).unwrap(),
        generic::render(&raw, Level::Normal)
    );
}

#[test]
fn matches_ruff_check_only() {
    assert!(for_command("ruff check app").is_some());
    assert!(for_command("uv run ruff check .").is_some());
    assert!(for_command("ruff format .").is_none());
}
