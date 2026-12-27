//! npm / pnpm / yarn / bun install rewriter (T-266, `docs/command-formats.md`
//! section 2.2): golden renderings and the oracles.
//!
//! `npm_install/npm_*`, `pnpm_*` and `ok_*`/`fail_*`/`removed`/`deprecated_*`
//! are real captures from npm 10.8.2 and pnpm 10.8.0 on a scratch project with
//! network access. `synthetic_yarn_*` and `synthetic_bun_*` are written to the
//! documented yarn v1 and bun output shapes: those tools are not installed here.
//! `bench_fixture_unparsed` is the existing bench fixture `bench/fixtures/npm_install.txt`
//! (not a capture here); it is not npm's shape and must fall back to generic.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::npm_install::{install_command, normal_lines, parse_lines, ultra_lines};
use squeez::rewrite::{for_command, generic, render_command, Family, Level};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "npm_install";

/// The structure of a case, without the never-larger rule: tiny failures render
/// no smaller than their raw text, so the shape checks use the module directly.
fn model_of(case: &str) -> squeez::rewrite::npm_install::Model {
    let raw = clean_lines(&raw_case(FAMILY, case));
    parse_lines(&raw).expect("parsable")
}

fn model_normal(case: &str) -> Vec<String> {
    normal_lines(&model_of(case))
}

fn model_ultra(case: &str) -> Vec<String> {
    ultra_lines(&model_of(case))
}

fn family() -> &'static dyn Family {
    for_command("npm install").expect("npm install has a family")
}

fn renders(cmd: &str, raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(cmd, raw, Level::Normal).expect("parsable"),
        f.render(cmd, raw, Level::Ultra).expect("parsable"),
    )
}

/// Golden, oracle, determinism and size checks for one parsable case.
fn check_case(case: &str, cmd: &str) -> Vec<String> {
    let raw = raw_case(FAMILY, case);
    let (normal, ultra) = renders(cmd, &raw);
    assert_golden(FAMILY, case, &normal, &ultra);
    assert_normal_lossless(family(), cmd, &raw);
    assert_deterministic(family(), cmd, &raw);
    assert_never_larger(family(), cmd, &raw);
    ultra
}

fn assert_success_is_one_line(ultra: &[String]) {
    assert_eq!(ultra.len(), 1, "a success is exactly one line: {ultra:?}");
    assert!(ultra[0].starts_with("ok: install | "), "{ultra:?}");
}

// ── npm ─────────────────────────────────────────────────────────────────────

#[test]
fn npm_added_packages_summary_and_one_line_success() {
    let ultra = check_case("ok_added", "npm install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | +1 | 781ms");
    assert_eq!(model_normal("ok_added")[0], "installed: 2 packages | 1 added | 781ms");
}

#[test]
fn npm_up_to_date_is_one_line_with_no_changes() {
    let ultra = check_case("ok_up_to_date", "npm install");
    assert_eq!(ultra, vec!["ok: install | no changes | 1s".to_string()]);
    assert_eq!(model_normal("ok_up_to_date")[0], "installed: 2 packages | no changes | 1s");
}

#[test]
fn npm_deprecations_and_vulnerabilities_are_warn_lines_in_normal() {
    let normal = model_normal("deprecated_vulnerable");
    assert_eq!(normal[0], "installed: 49 packages | 48 added | 2s");
    assert!(normal.contains(&"warn: deprecated request@2.88.2: request has been deprecated, see https://github.com/request/request/issues/3142".to_string()));
    assert!(normal.contains(&"warn: 5 vulnerabilities (3 moderate, 2 critical)".to_string()));
    let ultra = check_case("deprecated_vulnerable", "npm install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | +48 | audit: 2 critical, 3 moderate | 2s");
}

#[test]
fn npm_removed_packages_are_counted() {
    let ultra = check_case("removed", "npm install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | -47 | 597ms");
}

#[test]
fn npm_missing_package_failure_keeps_id_and_message() {
    let raw = raw_case(FAMILY, "fail_missing_package");
    let (normal, ultra) = renders("npm install", &raw);
    assert_golden(FAMILY, "fail_missing_package", &normal, &ultra);
    assert_normal_lossless(family(), "npm install", &raw);
    let shape = model_ultra("fail_missing_package");
    assert_eq!(shape[0], "fail: install");
    assert_eq!(shape[1], "ERROR squeez-no-such-package-xyzzy@^1.0.0 (E404)");
    assert!(shape.iter().any(|l| l.contains("is not in this registry.")), "{shape:?}");
    assert_deterministic(family(), "npm install", &raw);
    assert_never_larger(family(), "npm install", &raw);
}

#[test]
fn npm_bad_version_failure_keeps_id_and_message() {
    let raw = raw_case(FAMILY, "fail_bad_version");
    let (normal, ultra) = renders("npm install", &raw);
    assert_golden(FAMILY, "fail_bad_version", &normal, &ultra);
    assert_normal_lossless(family(), "npm install", &raw);
    let shape = model_ultra("fail_bad_version");
    assert!(shape.contains(&"ERROR lodash@99.0.0 (ETARGET)".to_string()), "{shape:?}");
    assert!(shape.iter().any(|l| l.contains("No matching version found for lodash@99.0.0.")), "{shape:?}");
    assert_deterministic(family(), "npm install", &raw);
    assert_never_larger(family(), "npm install", &raw);
}

// ── pnpm ────────────────────────────────────────────────────────────────────

#[test]
fn pnpm_added_with_deprecation_keeps_direct_deps_and_the_version_notice() {
    let normal = model_normal("pnpm_added_deprecated");
    assert_eq!(normal[0], "installed | 48 added | 4.4s");
    assert!(normal.contains(&"warn: 2 deprecated subdependencies found: har-validator@5.1.5, uuid@3.4.0".to_string()));
    assert!(normal.contains(&"added: lodash@4.18.1, request@2.88.2 deprecated".to_string()));
    assert!(normal.iter().any(|l| l == "using pnpm v10.8.0"));
    let ultra = check_case("pnpm_added_deprecated", "pnpm install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | +48 | 4.4s");
}

#[test]
fn pnpm_up_to_date_is_one_line() {
    let ultra = check_case("pnpm_up_to_date", "pnpm install");
    assert_eq!(ultra, vec!["ok: install | no changes | 1s".to_string()]);
}

#[test]
fn pnpm_removed_and_added_direct_dependencies() {
    let ultra = check_case("pnpm_removed", "pnpm install");
    assert_eq!(ultra, vec!["ok: install | -47 | 594ms".to_string()]);
    assert!(model_normal("pnpm_removed").contains(&"removed: request@2.88.2".to_string()));
    let ultra = check_case("pnpm_added_direct", "pnpm add chalk");
    assert_eq!(ultra, vec!["ok: install | +6 | 751ms".to_string()]);
}

#[test]
fn pnpm_missing_package_failure_keeps_the_error_code_and_message() {
    let raw = raw_case(FAMILY, "pnpm_fail_missing");
    let (normal, ultra) = renders("pnpm install", &raw);
    assert_golden(FAMILY, "pnpm_fail_missing", &normal, &ultra);
    assert_normal_lossless(family(), "pnpm install", &raw);
    let shape = model_ultra("pnpm_fail_missing");
    assert_eq!(shape[0], "fail: install");
    assert_eq!(shape[1], "ERROR ERR_PNPM_FETCH_404");
    assert!(shape.iter().any(|l| l.contains("is not in the npm registry")), "{shape:?}");
    assert_deterministic(family(), "pnpm install", &raw);
    assert_never_larger(family(), "pnpm install", &raw);
}

// ── yarn and bun (synthetic) ────────────────────────────────────────────────

#[test]
fn synthetic_yarn_success_has_time_and_no_counts() {
    let ultra = check_case("synthetic_yarn_ok", "yarn install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | 3.21s");
    let normal = model_normal("synthetic_yarn_ok");
    assert_eq!(normal[0], "installed | 3.21s");
    assert!(normal.contains(&"warn: \" > request@2.88.2\" has deprecated \"request has been deprecated, see https://github.com/request/request/issues/3142\"".to_string()));
}

#[test]
fn synthetic_yarn_failure_keeps_the_package_and_message() {
    let raw = raw_case(FAMILY, "synthetic_yarn_fail");
    let (normal, ultra) = renders("yarn install", &raw);
    assert_golden(FAMILY, "synthetic_yarn_fail", &normal, &ultra);
    assert_normal_lossless(family(), "yarn install", &raw);
    let shape = model_ultra("synthetic_yarn_fail");
    assert_eq!(shape[1], "ERROR squeez-no-such-package-xyzzy@^1.0.0");
    assert!(shape.iter().any(|l| l.contains("Couldn't find package")), "{shape:?}");
    assert_deterministic(family(), "yarn install", &raw);
    assert_never_larger(family(), "yarn install", &raw);
}

#[test]
fn synthetic_bun_success_is_one_line_with_the_direct_add() {
    let ultra = check_case("synthetic_bun_ok", "bun install");
    assert_success_is_one_line(&ultra);
    assert_eq!(ultra[0], "ok: install | +48 | 1.23s");
    assert!(model_normal("synthetic_bun_ok").contains(&"added: lodash@4.17.21".to_string()));
}

#[test]
fn synthetic_bun_no_changes_is_one_line() {
    let ultra = check_case("synthetic_bun_no_changes", "bun install");
    assert_eq!(ultra, vec!["ok: install | no changes | 5.00ms".to_string()]);
}

#[test]
fn synthetic_bun_failure_keeps_the_message() {
    let raw = raw_case(FAMILY, "synthetic_bun_fail");
    let (normal, ultra) = renders("bun install", &raw);
    assert_golden(FAMILY, "synthetic_bun_fail", &normal, &ultra);
    assert_normal_lossless(family(), "bun install", &raw);
    let shape = model_ultra("synthetic_bun_fail");
    assert_eq!(shape[1], "ERROR error");
    assert!(shape.iter().any(|l| l.contains("No version matching \"99.0.0\" found for specifier \"lodash\"")), "{shape:?}");
    assert_deterministic(family(), "bun install", &raw);
    assert_never_larger(family(), "bun install", &raw);
}

// ── Fallbacks and commands ──────────────────────────────────────────────────

#[test]
fn bench_fixture_is_not_npm_shape_so_it_falls_back_to_generic() {
    let raw = raw_case(FAMILY, "bench_fixture_unparsed");
    assert!(family().render("npm install", &raw, Level::Normal).is_none(), "not npm's shape");
    assert_eq!(render_command("npm install", &raw, Level::Normal).unwrap(), generic::render(&raw, Level::Normal));
    assert_eq!(render_command("npm install", &raw, Level::Ultra).unwrap(), generic::render(&raw, Level::Ultra));
}

#[test]
fn garbage_and_unknown_shapes_are_not_parsed() {
    let garbage: Vec<String> = ["hello", "world"].iter().map(|s| s.to_string()).collect();
    assert!(family().render("npm install", &garbage, Level::Ultra).is_none());
    let unknown: Vec<String> = ["added 1 package in 2s", "surprise shape"].iter().map(|s| s.to_string()).collect();
    assert!(family().render("npm install", &unknown, Level::Normal).is_none());
}

#[test]
fn the_family_matches_only_install_commands() {
    for cmd in ["npm install", "npm i", "npm ci", "pnpm install", "pnpm add x", "yarn install", "yarn add x", "bun install", "bun add x"] {
        assert!(for_command(cmd).is_some(), "{cmd}");
    }
    for cmd in ["npm run build", "npm test", "yarn build", "grep install log.txt"] {
        assert!(!install_command(cmd), "{cmd}");
    }
}
