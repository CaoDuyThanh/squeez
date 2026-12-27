//! ESLint rewriter (T-266, `docs/command-formats.md` section 2.2): golden
//! renderings and oracles. The raw captures under `tests/golden/rewrite/eslint/`
//! are real `eslint` 10.15.0 runs (stylish formatter, flat config, two files with
//! errors and warnings, one clean run).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "eslint";
const CMD: &str = "npx eslint src";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("eslint has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn stylish_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "stylish_errors_warnings");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "stylish_errors_warnings", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "no-unused-vars x1  ",
            "a.js:3",
            "'unused' is assigned a value but never used",
            "semi x2  ",
            "no-undef x1  ",
            "'missingHelper' is not defined",
            "no-console x2  ",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn normal_keeps_every_violation_as_line_col_rule_message() {
    let raw = raw_case(FAMILY, "stylish_errors_warnings");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.contains(
        &"  3:7 error no-unused-vars 'unused' is assigned a value but never used".to_string()
    ));
    assert!(normal.contains(&"  5:1 warning no-console Unexpected console statement".to_string()));
    assert_eq!(
        normal.last().unwrap(),
        "errors: 6 | warnings: 2 | files: 2 | fixable: 4"
    );
}

#[test]
fn ultra_is_the_counts_then_violations_grouped_by_rule() {
    let raw = raw_case(FAMILY, "stylish_errors_warnings");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "error: 6 | warn: 2 in 2 files | fixable: 4");
    assert!(ultra.iter().any(|l| l.starts_with("semi x2  ")), "rule groups: {ultra:?}");
}

#[test]
fn clean_run_renders_nothing() {
    let raw = raw_case(FAMILY, "clean");
    assert!(raw.is_empty(), "an eslint clean run prints nothing");
    let (normal, ultra) = renders(&raw);
    assert!(normal.is_empty());
    assert!(ultra.is_empty(), "never larger than the empty raw output");
    assert_deterministic(family(), CMD, &raw);
}

#[test]
fn unknown_shape_falls_back_to_the_generic_renderer() {
    let raw: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Ultra).unwrap(),
        generic::render(&raw, Level::Ultra)
    );
}

#[test]
fn matches_eslint_commands_only() {
    assert!(for_command("eslint src").is_some());
    assert!(for_command("npx eslint .").is_some());
    assert!(for_command("echo eslint").is_none());
}
