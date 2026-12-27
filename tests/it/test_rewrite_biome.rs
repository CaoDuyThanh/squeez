//! Biome rewriter (T-266, `docs/command-formats.md` section 2.2): golden renderings
//! and oracles. Both raw captures are real `biome` 2.6.9 `lint` runs (pretty
//! reporter, the default): one with errors and warnings, one clean.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "biome";
const CMD: &str = "biome lint src";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("biome has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn lint_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "lint_errors_warnings");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "lint_errors_warnings", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "lint/correctness/noUnusedVariables x1  a.js:1",
            "This variable unused is unused.",
            "lint/suspicious/noDoubleEquals x1  b.js:6",
            "Using == may be unsafe if you are relying on type coercion.",
            "lint/style/useConst x2  a.js:2, a.js:5",
            "lint/suspicious/noConsole x2  a.js:3, b.js:2",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn normal_lists_each_violation_with_its_location_rule_and_message() {
    let raw = raw_case(FAMILY, "lint_errors_warnings");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.contains(
        &"  6:12 error lint/suspicious/noDoubleEquals* Using == may be unsafe if you are relying on type coercion."
            .to_string()
    ));
    assert_eq!(normal[normal.len() - 2], "errors: 1 | warnings: 5 | files: 2 | fixable: 6");
    assert!(normal.last().unwrap().starts_with("Checked 3 files"));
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
    let raw: Vec<String> = vec!["biome: command not found".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Ultra).unwrap(),
        generic::render(&raw, Level::Ultra)
    );
}

#[test]
fn matches_biome_check_and_lint_only() {
    assert!(for_command("biome check src").is_some());
    assert!(for_command("npx @biomejs/biome lint .").is_some());
    assert!(for_command("biome format .").is_none());
}
