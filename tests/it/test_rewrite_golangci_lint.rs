//! golangci-lint rewriter (T-266, `docs/command-formats.md` section 2.2).
//!
//! SYNTHETIC: golangci-lint is not installed on this machine and was not captured.
//! `synthetic_issues_frames` is written to the documented default text format
//! (`path:line:col: message (linter)` with a tab-indented source line and caret).
//! Golden directories and test functions carry the `synthetic_` prefix.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "golangci_lint";
const CMD: &str = "golangci-lint run ./...";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("golangci-lint has a family")
}

#[test]
fn synthetic_issues_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_issues_frames");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "synthetic_issues_frames", &normal, &ultra);

    assert_normal_lossless(f, CMD, &raw);
    assert_ultra_keeps_failures(
        f,
        CMD,
        &raw,
        &[
            "ineffassign x1  main.go:6",
            "ineffectual assignment to x",
            "errcheck x2  main.go:10, main.go:14",
            "Error return value of `f.Close` is not checked",
            "revive x1  util/strs.go:4",
            "exported function Trim should have comment or be unexported",
            "typecheck x1  util/strs.go:9",
            "undefined: strings.Foo",
        ],
    );
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn synthetic_normal_is_the_raw_output_because_the_regrouped_form_is_longer() {
    // Each issue already is one line with its frame, and golangci-lint prints no footer,
    // so the regrouped form (headings and a footer added) is longer than the raw output:
    // section 1 rule 3 ships the raw lines, frames intact.
    let raw = raw_case(FAMILY, "synthetic_issues_frames");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert_eq!(normal, raw);
    assert!(normal.contains(&"\tx := 1".to_string()));
    assert!(normal.contains(&"\t^".to_string()));
}

#[test]
fn synthetic_unknown_line_falls_back_to_the_generic_renderer() {
    let raw: Vec<String> = vec!["level=warning msg=\"config\"".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Ultra).unwrap(),
        generic::render(&raw, Level::Ultra)
    );
}

#[test]
fn synthetic_matches_golangci_run_only() {
    assert!(for_command("golangci-lint run").is_some());
    assert!(for_command("golangci-lint version").is_none());
}
