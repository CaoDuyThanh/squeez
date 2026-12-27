//! xcodebuild rewriter (T-266, `docs/command-formats.md` section 2.2): golden
//! renderings and the oracles.
//!
//! Captures under `tests/golden/rewrite/xcodebuild/`:
//! - `bench_build`: the existing bench fixture `bench/fixtures/xcodebuild_build.txt`
//!   (a successful Xcode build log). NOT a capture made on this machine: xcodebuild
//!   is not installed here.
//! - `synthetic_compile_error`: SYNTHETIC, written to Xcode's documented failure
//!   format (a Swift compile error and the `** BUILD FAILED **` block).

use crate::common;

use common::rewrite::*;
use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "xcodebuild";
const CMD: &str = "xcodebuild build -scheme MyApp";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("xcodebuild has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn bench_build_golden_and_oracles() {
    let raw = raw_case(FAMILY, "bench_build");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "bench_build", &normal, &ultra);

    assert_eq!(ultra, vec!["ok: built".to_string()], "a success is one line");
    assert!(!normal.iter().any(|l| l == "Analyze workspace"), "a phase line without a file is dropped");
    assert!(!normal.iter().any(|l| l == "CreateBuildRequest"));
    assert!(normal.iter().any(|l| l.contains("ContentView.swift")), "a step that names a file is kept");
    assert!(normal.iter().any(|l| l == "** BUILD SUCCEEDED **"));
    assert_eq!(normal.last().unwrap(), "errors: 0 | warnings: 0");

    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_compile_error_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_compile_error");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_compile_error", &normal, &ultra);

    assert_eq!(
        ultra[0],
        "/Users/dev/projects/MyApp/MyApp/ContentView.swift:12:5 error: cannot find 'counter' in scope"
    );
    assert!(ultra.contains(&"** BUILD FAILED **".to_string()));

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &["ContentView.swift:12:5", "cannot find 'counter' in scope", "** BUILD FAILED **"],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn output_without_a_result_line_is_not_parsed() {
    let garbage = vec!["Command line invocation:".to_string(), "    xcodebuild -list".to_string()];
    assert!(squeez::rewrite::xcodebuild::parse_model(&garbage).is_none());
    assert_eq!(render_command(CMD, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));
}

#[test]
fn the_family_matches_xcodebuild_only() {
    use squeez::rewrite::xcodebuild::Xcodebuild;
    use squeez::rewrite::Rewriter;
    for cmd in ["xcodebuild test -scheme App", "cd app && xcodebuild build", "xcodebuild -scheme App build"] {
        assert!(Rewriter::matches(&Xcodebuild, cmd), "{cmd}");
    }
    for cmd in ["make", "grep xcodebuild log.txt"] {
        assert!(!Rewriter::matches(&Xcodebuild, cmd), "{cmd}");
    }
}

#[test]
fn filter_compress_uses_the_family_in_both_levels() {
    let raw = raw_case(FAMILY, "synthetic_compile_error");
    let normal = filter::compress(CMD, raw.clone(), &Config { mode: Mode::Normal, ..Config::default() });
    let ultra = filter::compress(CMD, raw.clone(), &Config { mode: Mode::Ultra, ..Config::default() });
    assert_eq!(normal, renders(&raw).0);
    assert_eq!(ultra, renders(&raw).1);
}
