//! Jest rewriter (T-265, `docs/command-formats.md` section 2.1): text and
//! `--json` goldens and the oracles. Every raw capture under
//! `tests/golden/rewrite/jest/` is a real `jest` run on a small project with
//! `test.each`, `test.skip`, `test.todo`, a failing assertion, `console.log` and
//! `console.error` output, and a test file that fails to load.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "jest";
const CMD: &str = "npx jest";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("jest has a family")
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
            "FAIL test/math.test.js › add › add(0, 0) is 1  line 5",
            "Expected: 1",
            "Received: 0",
            "FAIL test/math.test.js › add › prints and fails  line 14",
            "FAIL test/math.test.js › stderr is captured  line 20",
            "FAIL test/broken.test.js",
            "Cannot find module './does-not-exist' from 'test/broken.test.js'",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn text_run_ultra_has_the_summary_and_no_console_output() {
    let raw = raw_case(FAMILY, "text_all");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ok: 4 | fail: 3 | skipped: 1 | todo: 1 | 0.447s");
    assert!(!ultra.iter().any(|l| l.contains("debug line")), "console output is not failure information");
    assert!(!ultra.iter().any(|l| l.contains("Test Suites:")), "the footer is implied by the summary");
}

#[test]
fn text_run_normal_keeps_the_console_output_and_every_failure_block() {
    let raw = raw_case(FAMILY, "text_all");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l == "  console.log" || l.contains("debug line from the test")));
    assert!(normal.iter().any(|l| l == "  ● Test suite failed to run"));
    assert!(normal.iter().any(|l| l == "    Received: 0"), "expect/received text verbatim");
}

#[test]
fn text_run_without_passing_names_still_keeps_its_counts() {
    // Jest's text reporter lists no passing test: the counts are the facts.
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
    // The JSON reporter gives absolute file names, so the needles match the
    // project-relative suffix of each id.
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "test/math.test.js › add › add(0, 0) is 1  ",
            "Expected: 1",
            "Received: 0",
            "test/broken.test.js",
            "Cannot find module './does-not-exist' from 'test/broken.test.js'",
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
        .position(|l| l.ends_with("test/pass.test.js"))
        .expect("passing titles are grouped under their file");
    assert_eq!(normal[file + 1], "  basics › adds negatives 1ms");
    assert_eq!(normal[file + 2], "  basics › adds small numbers 2ms");
    assert!(normal.iter().any(|l| l == "skipped: 1"));
    assert!(normal.iter().any(|l| l == "todo: 1"));
}

#[test]
fn json_with_console_output_before_it_keeps_that_output_verbatim() {
    // Merged stdout and stderr: the text report and console output come before
    // the JSON object. The JSON is the parsed source; the rest is `pre`.
    let raw = raw_case(FAMILY, "json_merged_console");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "json_merged_console", &normal, &ultra);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &["test/math.test.js › add › add(0, 0) is 1  ", "Received: 0"],
    );
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
}

#[test]
fn garbage_falls_back_to_the_generic_path() {
    let garbage: Vec<String> = ["{ not json", "PASS but no footer", "random"].iter().map(|s| s.to_string()).collect();
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &garbage, Level::Ultra).unwrap(),
        generic::render(&garbage, Level::Ultra)
    );
}

#[test]
fn the_family_matches_only_jest_commands() {
    assert!(for_command("npx jest --json").is_some());
    assert!(for_command("node_modules/.bin/jest").is_some());
    // The registry may route other families for `grep`; this checks the jest matcher itself.
    assert!(!squeez::rewrite::Rewriter::matches(&squeez::rewrite::jest::Jest, "grep jest log.txt"));
}
