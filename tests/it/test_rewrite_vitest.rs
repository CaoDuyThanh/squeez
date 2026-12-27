//! Vitest rewriter (T-265, `docs/command-formats.md` section 2.1): verbose-text
//! and `--reporter=json` goldens and the oracles. Every raw capture under
//! `tests/golden/rewrite/vitest/` is a real `vitest run` on a small project
//! with `test.each`, `test.skip`, `test.todo`, a failing assertion,
//! `console.log` and `console.error` output, and a test file that fails to load.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "vitest";
const CMD: &str = "npx vitest run";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("vitest has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn text_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "text_all");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "text_all", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL vt/math.test.js › add › add(0, 0) is 1  line 6",
            "AssertionError: expected +0 to be 1 // Object.is equality",
            "FAIL vt/math.test.js › add › prints and fails  line 15",
            "AssertionError: expected 5 to be 6 // Object.is equality",
            "FAIL vt/math.test.js › stderr is captured  line 21",
            "FAIL vt/broken.test.js",
            "Cannot find module './does-not-exist.js'",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn text_run_ultra_has_the_summary_and_no_console_output() {
    let raw = raw_case(FAMILY, "text_all");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ok: 4 | fail: 3 | skipped: 1 | todo: 1 | 0.283s");
    assert!(!ultra.iter().any(|l| l.contains("debug line")), "console output is not failure information");
    assert!(!ultra.iter().any(|l| l.contains("RUN")), "the run banner is dropped in Ultra");
}

#[test]
fn text_run_normal_lists_passing_and_skipped_titles_by_file() {
    let raw = raw_case(FAMILY, "text_all");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    let file = normal
        .iter()
        .position(|l| l == "vt/pass.test.js")
        .expect("passing titles are grouped under their file");
    assert!(normal[file + 1].starts_with("  basics › adds negatives "), "{normal:?}");
    assert!(normal[file + 2].starts_with("  basics › adds small numbers "), "{normal:?}");
    assert!(normal[file + 2].ends_with("ms"), "the duration is kept");
    // Vitest's text prints todo and skipped tests the same way: both are in
    // this group; the summary keeps the footer's split.
    assert!(normal.iter().any(|l| l == "skipped: 2"));
    assert!(normal.iter().any(|l| l == "  console.log" || l.contains("debug line from the test")));
}

#[test]
fn passing_run_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "text_pass_only");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "text_pass_only", &normal, &ultra);
    assert_eq!(ultra.len(), 1, "a success is one line: {ultra:?}");
    assert!(ultra[0].starts_with("ok: 2 | fail: 0 | "));
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn json_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "json_all");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "json_all", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    // The JSON reporter gives absolute file names; the needles match the
    // project-relative suffix. A failing test's location comes from its stack.
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "vt/math.test.js › add › add(0, 0) is 1  ",
            "AssertionError: expected +0 to be 1 // Object.is equality",
            "vt/math.test.js › add › prints and fails  ",
            "AssertionError: expected 5 to be 6 // Object.is equality",
            "vt/broken.test.js",
            "Cannot find module './does-not-exist.js'",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn json_run_normal_groups_passing_titles_by_file_with_durations() {
    let raw = raw_case(FAMILY, "json_all");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    let file = normal
        .iter()
        .position(|l| l.ends_with("vt/pass.test.js"))
        .expect("passing titles are grouped under their file");
    assert!(normal[file + 1].starts_with("  basics › adds negatives "), "{normal:?}");
    assert!(normal[file + 1].ends_with("ms"), "durations are kept");
}

#[test]
fn garbage_falls_back_to_the_generic_path() {
    let garbage: Vec<String> = ["{ not json", " ✓ nothing counted", "random"].iter().map(|s| s.to_string()).collect();
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &garbage, Level::Ultra).unwrap(),
        generic::render(&garbage, Level::Ultra)
    );
}

#[test]
fn the_family_matches_only_vitest_commands() {
    assert!(for_command("npx vitest run").is_some());
    assert!(for_command("vitest --reporter=json").is_some());
    // The registry may route other families for `grep`; this checks the vitest matcher itself.
    assert!(!squeez::rewrite::Rewriter::matches(&squeez::rewrite::vitest::Vitest, "grep vitest log.txt"));
}
