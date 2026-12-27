//! pip / uv install rewriter (T-266, `docs/command-formats.md` section 2.2):
//! golden renderings and the oracles.
//!
//! Every case under `tests/golden/rewrite/pip_install/` except `bench_fixture`
//! is a real capture: pip 25.x and uv 0.9.7 into scratch venvs with network
//! access. The index line that carried a credential is redacted. `bench_fixture`
//! is the existing bench fixture `bench/fixtures/pip_install.txt` (not a
//! capture here).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::pip_install::{install_command, normal_lines, parse_lines, ultra_lines};
use squeez::rewrite::{for_command, generic, render_command, Family, Level};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "pip_install";
const PIP: &str = "pip install requests";
const UV: &str = "uv pip install requests";

fn family_for(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("pip/uv install has a family")
}

/// Golden, oracle, determinism and size checks for one parsable case.
fn check_case(case: &str, cmd: &str) -> (Vec<String>, Vec<String>) {
    let raw = raw_case(FAMILY, case);
    let f = family_for(cmd);
    let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, case, &normal, &ultra);
    assert_normal_lossless(f, cmd, &raw);
    assert_deterministic(f, cmd, &raw);
    assert_never_larger(f, cmd, &raw);
    (normal, ultra)
}

fn model_of(case: &str) -> squeez::rewrite::pip_install::Model {
    parse_lines(&clean_lines(&raw_case(FAMILY, case))).expect("parsable")
}

/// The structure of a case without the never-larger rule: small failures and
/// some Normal renderings are no smaller than their raw text, so the shape
/// checks use the module directly.
fn model_normal(case: &str) -> Vec<String> {
    normal_lines(&model_of(case))
}

fn model_ultra(case: &str) -> Vec<String> {
    ultra_lines(&model_of(case))
}

// ── pip ─────────────────────────────────────────────────────────────────────

#[test]
fn pip_new_install_lists_downloads_and_the_added_packages() {
    let (_normal, ultra) = check_case("pip_new", PIP);
    assert_eq!(ultra.len(), 1, "a success is one line: {ultra:?}");
    assert_eq!(ultra[0], "ok: install | +5");
    let normal = model_normal("pip_new");
    assert_eq!(normal[0], "installed | 5 added");
    assert!(normal.iter().any(|l| l.starts_with("cached: requests-2.34.2-py3-none-any.whl (73 kB), ")), "{normal:?}");
    assert!(normal.iter().any(|l| l.starts_with("added: ") && l.contains("requests-2.34.2")), "{normal:?}");
    assert!(normal.iter().any(|l| l.starts_with("[notice] A new release of pip")), "notices kept verbatim");
}

#[test]
fn pip_already_satisfied_groups_by_location_and_is_one_line() {
    let (normal, ultra) = check_case("pip_already_satisfied", PIP);
    assert_eq!(ultra, vec!["ok: install | no changes".to_string()]);
    assert!(normal.iter().any(|l| l.starts_with("satisfied in ./pyvenv/lib/python3.13/site-packages: requests 2.34.2; ")), "{normal:?}");
    assert!(normal.iter().any(|l| l.contains("charset_normalizer<4,>=2 (from requests) 3.5.3")), "{normal:?}");
}

#[test]
fn pip_no_match_failure_keeps_requirement_and_message() {
    check_case("pip_no_match", PIP);
    let ultra = model_ultra("pip_no_match");
    assert_eq!(ultra[0], "fail: install");
    assert!(ultra.contains(&"ERROR squeez-no-such-package-xyzzy".to_string()), "{ultra:?}");
    assert!(ultra.iter().any(|l| l.contains("No matching distribution found for squeez-no-such-package-xyzzy")), "{ultra:?}");
    // The error units skip `[notice]` lines; the tail may still show the last raw lines.
    let unit_end = ultra.iter().position(|l| l.starts_with("  ") && l.contains("[notice]")).unwrap_or(ultra.len());
    assert!(unit_end >= 2, "{ultra:?}");
    assert_eq!(model_of("pip_no_match").summary, None);
}

#[test]
fn pip_bench_fixture_is_parsed_and_kept_lossless() {
    let raw = raw_case(FAMILY, "bench_fixture");
    let f = family_for(PIP);
    assert!(f.render(PIP, &raw, Level::Normal).is_some(), "the bench fixture is pip's shape");
    assert_normal_lossless(f, PIP, &raw);
    assert_deterministic(f, PIP, &raw);
    assert_never_larger(f, PIP, &raw);
}

// ── uv ──────────────────────────────────────────────────────────────────────

#[test]
fn uv_pip_install_phases_are_summed_and_the_plus_lines_are_added() {
    let (_normal, ultra) = check_case("uv_pip_new", UV);
    assert_eq!(ultra.len(), 1);
    assert_eq!(ultra[0], "ok: install | +5 | 1.45s");
    let normal = model_normal("uv_pip_new");
    assert!(normal.iter().any(|l| l == "Resolved 5 packages in 1.25s"), "phase timings kept: {normal:?}");
    assert!(normal.iter().any(|l| l == "added: certifi==2026.11.20, charset-normalizer==3.5.3, idna==3.20, requests==2.34.2, urllib3==2.8.0"), "{normal:?}");
}

#[test]
fn uv_already_installed_is_one_line() {
    let (_normal, ultra) = check_case("uv_pip_already", UV);
    assert_eq!(ultra, vec!["ok: install | no changes | 4ms".to_string()]);
}

#[test]
fn uv_no_solution_failure_names_the_package() {
    let (_normal, _ultra) = check_case("uv_pip_no_solution", UV);
    let ultra = model_ultra("uv_pip_no_solution");
    assert_eq!(ultra[0], "fail: install");
    assert!(ultra.contains(&"ERROR squeez-no-such-package-xyzzy".to_string()), "{ultra:?}");
    assert!(ultra.iter().any(|l| l.contains("No solution found when resolving dependencies")), "{ultra:?}");
}

#[test]
fn uv_add_success_and_failure() {
    let (_normal, ultra) = check_case("uv_add_new", "uv add requests");
    assert_eq!(ultra[0], "ok: install | +5 | 540ms");
    let (_normal, _ultra) = check_case("uv_add_no_solution", "uv add squeez-no-such-package-xyzzy");
    let ultra = model_ultra("uv_add_no_solution");
    assert!(ultra.contains(&"ERROR squeez-no-such-package-xyzzy".to_string()), "{ultra:?}");
}

// ── Fallbacks and commands ──────────────────────────────────────────────────

#[test]
fn garbage_and_unknown_shapes_fall_back_to_generic() {
    let garbage: Vec<String> = ["hello", "world"].iter().map(|s| s.to_string()).collect();
    assert!(family_for(PIP).render(PIP, &garbage, Level::Ultra).is_none());
    assert_eq!(render_command(PIP, &garbage, Level::Normal).unwrap(), generic::render(&garbage, Level::Normal));
    assert!(parse_lines(&clean_lines(&garbage)).is_none());
    let unknown: Vec<String> = ["Collecting x", "surprise shape"].iter().map(|s| s.to_string()).collect();
    assert!(parse_lines(&unknown).is_none());
}

#[test]
fn normal_and_ultra_helpers_agree_with_the_render() {
    let m = model_of("pip_new");
    assert_eq!(normal_lines(&m), family_for(PIP).render(PIP, &raw_case(FAMILY, "pip_new"), Level::Normal).unwrap());
    assert_eq!(ultra_lines(&m)[0], "ok: install | +5");
}

#[test]
fn the_family_matches_only_install_commands() {
    for cmd in ["pip install requests", "pip3 install x", "python3 -m pip install x", "uv pip install x", "uv add x"] {
        assert!(install_command(cmd), "{cmd}");
        assert!(for_command(cmd).is_some(), "{cmd}");
    }
    for cmd in ["pip list", "uv sync", "uv run pytest", "npm install"] {
        assert!(!install_command(cmd), "{cmd}");
    }
}
