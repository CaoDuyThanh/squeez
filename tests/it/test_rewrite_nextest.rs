//! `cargo nextest run` rewriter (`docs/command-formats.md` section 2.1): golden
//! renderings and the oracles. Every raw capture under
//! `tests/golden/rewrite/nextest/` is real output of `cargo-nextest` 0.9.152 on a
//! throwaway crate (a lib with a parametrized-style set of tests, an integration
//! test binary, a captured-stdout failure, an ignored test and a build warning).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "nextest";
const CMD: &str = "cargo nextest run";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("cargo nextest run has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn mixed_run_no_fail_fast_golden_and_oracles() {
    let raw = raw_case(FAMILY, "mixed_no_fail_fast");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "mixed_no_fail_fast", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL nt tests::add_0_0_1  src/lib.rs:54:5",
            "assertion `left == right` failed",
            "left: 0 | right: 1",
            "FAIL nt::it integ_fail  tests/it.rs:10:5",
            "assertion `left == right` failed: integration sum",
            "left: 5 | right: 6",
            "FAIL nt tests::panics_index  src/lib.rs:10:5",
            "index out of bounds: the len is 0 but the index is 0",
            "FAIL nt tests::prints_then_fails  src/lib.rs:36:9",
            "assertion failed: add(1, 2) == 4",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn mixed_run_ultra_summary_counts_the_warning_and_drops_the_captured_stdout() {
    let raw = raw_case(FAMILY, "mixed_no_fail_fast");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ok: 5 | fail: 5 | skipped: 1 | warnings: 1 | 0.008s");
    assert!(!ultra.iter().any(|l| l.contains("debug line from the test")), "stdout is not in Ultra");
    assert!(!ultra.iter().any(|l| l.contains("RUST_BACKTRACE")), "the backtrace note is not in Ultra");
    assert!(!ultra.iter().any(|l| l.contains("add_1_2_3")), "passing names are not in Ultra");
}

#[test]
fn mixed_run_normal_keeps_the_warning_and_the_captured_output() {
    let raw = raw_case(FAMILY, "mixed_no_fail_fast");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l == "warning: function `unused_helper` is never used"));
    assert!(normal.iter().any(|l| l.trim() == "debug line from the test"), "captured stdout is kept");
    assert!(normal.iter().any(|l| l.starts_with("ok: 5 | fail: 5 | skipped: 1 | warnings: 1")));
}

#[test]
fn default_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "default_fail");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "default_fail", &normal, &ultra);

    assert_eq!(ultra[0], "ok: 5 | fail: 5 | skipped: 1 | 0.006s");
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL nt tests::add_0_0_1  src/lib.rs:50:5",
            "left: 0 | right: 1",
            "FAIL nt::it integ_fail  tests/it.rs:10:5",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn cancelled_run_keeps_the_cancel_note_and_the_skipped_count() {
    let raw = raw_case(FAMILY, "filtered_fail_fast_cancelled");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "filtered_fail_fast_cancelled", &normal, &ultra);

    assert!(normal.iter().any(|l| l == "Cancelling due to test failure"), "the cancel note is kept");
    assert_eq!(ultra[0], "ok: 5 | fail: 1 | skipped: 5 | warnings: 1 | 0.005s");
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &["FAIL nt tests::add_0_0_1  src/lib.rs:54:5", "left: 0 | right: 1"],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn passing_run_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "all_pass");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "all_pass", &normal, &ultra);
    assert_eq!(ultra, vec!["ok: 5 | fail: 0 | skipped: 6 | warnings: 1 | 0.005s".to_string()]);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn no_tests_run_keeps_the_footer_in_ultra() {
    let raw = raw_case(FAMILY, "no_tests_error");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "no_tests_error", &normal, &ultra);
    assert_eq!(ultra[0], "ok: 0 | fail: 0 | skipped: 11 | warnings: 1 | 0.000s");
    assert!(ultra.contains(&"error: no tests to run".to_string()));
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn compile_error_falls_back_to_the_generic_path() {
    let raw = raw_case(FAMILY, "compile_error");
    assert!(family().render(CMD, &raw, Level::Normal).is_none(), "must not be parsed");
    let normal = render_command(CMD, &raw, Level::Normal).unwrap();
    let ultra = render_command(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(normal, generic::render(&raw, Level::Normal));
    assert_eq!(ultra, generic::render(&raw, Level::Ultra));
    assert_golden(FAMILY, "compile_error", &normal, &ultra);
    assert!(ultra.iter().any(|l| l.contains("error[E0308]")), "the error stays visible");
}

#[test]
fn help_text_falls_back_to_the_generic_path() {
    let raw = raw_case(FAMILY, "unparsable_help");
    assert!(family().render(CMD, &raw, Level::Ultra).is_none());
    let normal = render_command(CMD, &raw, Level::Normal).unwrap();
    let ultra = render_command(CMD, &raw, Level::Ultra).unwrap();
    assert_golden(FAMILY, "unparsable_help", &normal, &ultra);
    assert_eq!(ultra, generic::render(&raw, Level::Ultra));
}

#[test]
fn the_family_matches_nextest_and_not_cargo_test() {
    assert!(for_command("cargo nextest run").is_some());
    assert!(for_command("cargo +stable nextest run --no-fail-fast").is_some());
    assert!(for_command("cargo test").is_some(), "cargo test keeps its family");
    assert!(!family().matches("cargo test"), "cargo test must not use the nextest family");
    assert!(for_command("cargo nextest list").is_none());
}
