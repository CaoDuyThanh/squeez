//! tsc rewriter (T-266, `docs/command-formats.md` section 2.2): golden renderings
//! and oracles. `errors_with_explanations` is a real `tsc` 5.9.3 run (continuation
//! lines); `native_ts7_no_explanations` is a real run of the native tsc 7.0.2 (no
//! continuation lines); `bench_fixture_unknown_shape` is the existing bench fixture
//! `bench/fixtures/tsc_errors.txt` (not a capture here): its `info:` lines are not
//! tsc output, so the parser must refuse it and the generic renderer must take over.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "tsc";
const CMD: &str = "npx tsc --noEmit -p .";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("tsc has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn explanations_golden_and_oracles() {
    let raw = raw_case(FAMILY, "errors_with_explanations");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "errors_with_explanations", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "src/app.ts:10 TS2322 Type 'string' is not assignable to type 'number'.",
            "src/app.ts:11 TS2345 Argument of type '{ id: number; }' is not assignable to parameter of type 'User'.",
            "src/util.ts:14 TS2322 Type 'number' is not assignable to type 'string'.",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn continuation_lines_stay_verbatim_in_normal() {
    let raw = raw_case(FAMILY, "errors_with_explanations");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    let at = normal
        .iter()
        .position(|l| l.starts_with("src/app.ts(11,24): error TS2345"))
        .expect("the diagnostic line is kept");
    assert_eq!(
        normal[at + 1],
        "  Property 'name' is missing in type '{ id: number; }' but required in type 'User'."
    );
    // tsc 5.9 prints no footer, so the regrouped form with its header is longer than the raw
    // output: section 1 rule 3 ships the raw lines, which are already grouped by file.
    assert_eq!(normal, raw);
}

#[test]
fn ultra_is_one_line_per_error_and_the_summary_is_capped() {
    let raw = raw_case(FAMILY, "errors_with_explanations");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "error: 16 in 2 files");
    // Every error is listed (16 is under the cap of 30): one line each plus the header.
    assert_eq!(ultra.len(), 17, "{ultra:?}");
    assert!(ultra.iter().all(|l| !l.starts_with("  ")), "no continuation lines in Ultra");
}

#[test]
fn native_ts7_output_without_explanations_golden_and_oracles() {
    let raw = raw_case(FAMILY, "native_ts7_no_explanations");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "native_ts7_no_explanations", &normal, &ultra);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn bench_fixture_with_unknown_lines_is_not_parsed() {
    let raw = raw_case(FAMILY, "bench_fixture_unknown_shape");
    assert!(family().render(CMD, &raw, Level::Normal).is_none(), "info: lines are not tsc output");
    assert_eq!(
        render_command(CMD, &raw, Level::Normal).unwrap(),
        generic::render(&raw, Level::Normal)
    );
    assert_eq!(
        render_command(CMD, &raw, Level::Ultra).unwrap(),
        generic::render(&raw, Level::Ultra)
    );
}

#[test]
fn clean_run_renders_nothing() {
    let raw: Vec<String> = Vec::new();
    let (normal, ultra) = renders(&raw);
    assert!(normal.is_empty() && ultra.is_empty());
}

#[test]
fn matches_tsc_commands_only() {
    assert!(for_command("tsc --noEmit").is_some());
    assert!(for_command("pnpm tsc -b").is_some());
    assert!(for_command("node_modules/.bin/tsc").is_some());
    assert!(for_command("echo tsc").is_none());
}
