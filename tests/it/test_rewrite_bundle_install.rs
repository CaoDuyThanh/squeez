//! bundle install rewriter (T-266, `docs/command-formats.md` section 2.2):
//! golden renderings and the oracles.
//!
//! `bench_fixture` is the existing bench fixture `bench/fixtures/bundle_install.txt`
//! (not a capture here: bundler is not installed on this machine). The
//! `synthetic_*` failure cases are written to bundler's documented error
//! wording; they are not captures.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::bundle_install::{install_command, normal_lines, parse_lines, ultra_lines};
use squeez::rewrite::{for_command, generic, render_command, Family, Level};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "bundle_install";
const CMD: &str = "bundle install";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("bundle install has a family")
}

fn model_of(case: &str) -> squeez::rewrite::bundle_install::Model {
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
fn bench_fixture_success_is_one_line_in_ultra() {
    let (normal, ultra) = check_case("bench_fixture");
    assert_eq!(ultra, vec!["ok: install | +1 | 84 gems".to_string()]);
    assert_eq!(model_of("bench_fixture").summary.unwrap().dependencies, 18);
    let model = model_of("bench_fixture");
    assert_eq!(normal_lines(&model)[0], "installed: 84 gems | 18 Gemfile dependencies");
    assert!(normal.iter().any(|l| l.starts_with("using: rake 1.2.3, concurrent-ruby 1.2.3")), "{normal:?}");
    assert!(normal.iter().any(|l| l == "added: nokogiri 1.16.0 (native extensions)"), "{normal:?}");
}

#[test]
fn synthetic_gem_not_found_keeps_the_gem_and_the_message() {
    let (_normal, _ultra) = check_case("synthetic_gem_not_found");
    let ultra = ultra_lines(&model_of("synthetic_gem_not_found"));
    assert_eq!(ultra[0], "fail: install");
    assert_eq!(ultra[1], "ERROR nosuchgem");
    assert!(ultra.iter().any(|l| l.contains("Could not find gem 'nosuchgem (= 9.9)'")), "{ultra:?}");
}

#[test]
fn synthetic_native_extension_failure_keeps_the_gem_and_its_message() {
    let (_normal, _ultra) = check_case("synthetic_native_extension_failure");
    let ultra = ultra_lines(&model_of("synthetic_native_extension_failure"));
    assert_eq!(ultra[1], "ERROR nokogiri");
    assert!(ultra.iter().any(|l| l.contains("An error occurred while installing nokogiri (1.16.0)")), "{ultra:?}");
}

#[test]
fn garbage_and_unknown_shapes_fall_back_to_generic() {
    let garbage: Vec<String> = ["hello", "world"].iter().map(|s| s.to_string()).collect();
    assert!(family().render(CMD, &garbage, Level::Ultra).is_none());
    assert_eq!(render_command(CMD, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));
    let unknown: Vec<String> = ["Using rake 1.2.3", "surprise"].iter().map(|s| s.to_string()).collect();
    assert!(parse_lines(&unknown).is_none());
}

#[test]
fn the_family_matches_only_bundle_install() {
    assert!(install_command(CMD));
    assert!(for_command(CMD).is_some());
    assert!(for_command("bundle exec rspec").is_none());
    assert!(for_command("bundle update").is_none());
}
