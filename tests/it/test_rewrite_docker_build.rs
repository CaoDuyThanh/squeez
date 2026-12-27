//! docker build rewriter (T-266, `docs/command-formats.md` section 2.2): golden
//! renderings and the oracles.
//!
//! Every case under `tests/golden/rewrite/docker_build/` is a real capture:
//! Docker 28.0.1 with BuildKit, plain progress, a local `rust:1-bookworm`
//! base image (no pull), run from a scratch directory.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::docker_build::{build_command, normal_lines, parse_lines, ultra_lines};
use squeez::rewrite::{for_command, generic, render_command, Family, Level};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "docker_build";
const CMD: &str = "docker build .";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("docker build has a family")
}

fn model_of(case: &str) -> squeez::rewrite::docker_build::Model {
    parse_lines(&clean_lines(&raw_case(FAMILY, case))).expect("parsable")
}

/// Golden, oracle, determinism and size checks for one parsable case.
fn check_case(case: &str) -> (Vec<String>, Vec<String>) {
    let raw = raw_case(FAMILY, case);
    let normal = family().render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = family().render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, case, &normal, &ultra);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
    (normal, ultra)
}

#[test]
fn success_is_one_line_in_ultra_and_keeps_the_run_output_in_normal() {
    let (normal, ultra) = check_case("success_rust_base");
    assert_eq!(ultra.len(), 1, "a success is one line: {ultra:?}");
    assert!(ultra[0].starts_with("ok: built | "), "{ultra:?}");
    assert_eq!(normal[0], "built: 7 steps | 5.90s");
    assert!(normal.iter().any(|l| l == "  1.259 hello from squeez"), "{normal:?}");
    assert!(normal.iter().any(|l| l == "#1 [internal] load build definition from Dockerfile  DONE 0.6s"), "{normal:?}");
}

#[test]
fn failed_run_step_keeps_the_error_and_the_location_in_ultra() {
    let raw = raw_case(FAMILY, "fail_exit_code_in_run");
    let (normal, _ultra) = check_case("fail_exit_code_in_run");
    assert_eq!(normal[0], "failed: 6 steps | 1.60s");
    let shape = model_ultra_lines("fail_exit_code_in_run");
    assert!(shape[0].starts_with("fail: built | "), "{shape:?}");
    assert!(
        shape.iter().any(|l| l.starts_with("ERROR [3/4] RUN sh -c \"echo compiling >&2;") && l.ends_with("  Dockerfile:3")),
        "{shape:?}"
    );
    assert!(shape.iter().any(|l| l.contains("did not complete successfully: exit code: 3")), "{shape:?}");
    assert!(shape.iter().any(|l| l.starts_with("ERROR: failed to solve:")), "the last lines are kept: {shape:?}");
    let _ = raw;
}

#[test]
fn failed_plain_run_names_the_dockerfile_line() {
    let (_normal, _ultra) = check_case("fail_plain_run");
    let shape = model_ultra_lines("fail_plain_run");
    assert!(shape.iter().any(|l| l.starts_with("ERROR [2/2] RUN sh -c \"echo broke; false\"") && l.ends_with("  Dockerfile:2")), "{shape:?}");
    assert!(shape.iter().any(|l| l.contains("did not complete successfully: exit code: 1")), "{shape:?}");
}

fn model_ultra_lines(case: &str) -> Vec<String> {
    squeez::rewrite::docker_build::ultra_lines(&model_of(case))
}

#[test]
fn garbage_and_unknown_shapes_fall_back_to_generic() {
    let garbage: Vec<String> = ["hello", "world"].iter().map(|s| s.to_string()).collect();
    assert!(family().render(CMD, &garbage, Level::Ultra).is_none());
    assert_eq!(render_command(CMD, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));
    let unknown: Vec<String> = ["#1 RUN x", "#1 DONE 0.1s", "ERROR: boom", "#2 late"].iter().map(|s| s.to_string()).collect();
    assert!(parse_lines(&unknown).is_none(), "a step line after the error region is not understood");
    let known: Vec<String> = ["#1 RUN x", "#1 DONE 0.1s", "ERROR: boom"].iter().map(|s| s.to_string()).collect();
    assert!(parse_lines(&known).is_some(), "the same shape without the late step is understood");
}

#[test]
fn normal_and_ultra_helpers_agree_with_the_render() {
    let m = model_of("success_rust_base");
    assert_eq!(normal_lines(&m), family().render(CMD, &raw_case(FAMILY, "success_rust_base"), Level::Normal).unwrap());
    assert_eq!(ultra_lines(&m).len(), 1);
}

#[test]
fn the_family_matches_only_docker_build() {
    assert!(build_command("docker build ."));
    assert!(build_command("docker buildx build -t x ."));
    assert!(for_command("docker buildx build -t x .").is_some());
    assert!(for_command("docker run x").is_none());
    assert!(for_command("docker buildx ls").is_none());
}
