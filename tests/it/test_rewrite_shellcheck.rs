//! shellcheck rewriter (T-266, `docs/command-formats.md` section 2.2).
//!
//! The golden raw is the existing bench fixture `bench/fixtures/shellcheck_findings.txt`
//! (eight SC2086 findings in `deploy.sh`), not a capture here: shellcheck is not
//! installed on this machine. Its caret form is `^-- SCnnnn: message` as the fixture
//! has it.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "shellcheck";
const CMD: &str = "shellcheck deploy.sh";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("shellcheck has a family")
}

#[test]
fn findings_golden_and_oracles() {
    let raw = raw_case(FAMILY, "bench_fixture_findings");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "bench_fixture_findings", &normal, &ultra);

    assert_normal_lossless(f, CMD, &raw);
    assert_ultra_keeps_failures(
        f,
        CMD,
        &raw,
        &[
            "SC2086 x8  deploy.sh:7, deploy.sh:14, deploy.sh:21, deploy.sh:28, deploy.sh:35, +3 more",
            "Double quote to prevent globbing and word splitting.",
        ],
    );
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn the_code_frame_stays_intact_in_normal() {
    // Eight findings in one file: the regrouped form (headings, a footer) is longer than
    // the raw output, so section 1 rule 3 ships the raw lines, frames intact.
    let raw = raw_case(FAMILY, "bench_fixture_findings");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert_eq!(normal, raw);
    assert!(normal.contains(&"       ^-- SC2086: Double quote to prevent globbing and word splitting.".to_string()));
    assert!(normal.contains(&"rm -rf \"$BUILD_DIR\"/artifacts".to_string()));
}

#[test]
fn unknown_shape_falls_back_to_the_generic_renderer() {
    let raw: Vec<String> = vec!["hello".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Normal).unwrap(),
        generic::render(&raw, Level::Normal)
    );
}

#[test]
fn matches_shellcheck_only() {
    assert!(for_command("shellcheck -x a.sh").is_some());
    assert!(for_command("echo shellcheck").is_none());
}
