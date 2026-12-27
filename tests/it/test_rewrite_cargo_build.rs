//! cargo build / check / clippy rewriter (T-266, `docs/command-formats.md`
//! section 2.2): golden renderings and the oracles.
//!
//! Captures under `tests/golden/rewrite/cargo_build/`:
//! - `ok_build`, `up_to_date`, `type_error`, `clippy_warnings`: REAL, produced on
//!   this machine by cargo 1.91.0 on small scratch crates.
//! - `bench_build`: the existing bench fixture `bench/fixtures/cargo_build.txt`
//!   (an older cargo run with downloads, a rustc warning burst and two errors).
//!   It is not a capture made here.

use crate::common;

use common::rewrite::*;
use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::rewrite::cargo_build::parse_model;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "cargo_build";
const BUILD: &str = "cargo build";

fn family() -> &'static dyn Family {
    for_command(BUILD).expect("cargo build has a family")
}

fn renders(cmd: &str, raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(cmd, raw, Level::Normal).expect("parsable"),
        f.render(cmd, raw, Level::Ultra).expect("parsable"),
    )
}

/// True when `block` appears as consecutive lines of `lines`.
fn contains_block(lines: &[String], block: &[String]) -> bool {
    lines.windows(block.len()).any(|w| w == block)
}

fn block_of(raw: &[String], header: &str) -> Vec<String> {
    let start = raw.iter().position(|l| l == header).expect("header in raw");
    let end = raw[start..].iter().position(|l| l.is_empty()).map_or(raw.len(), |p| start + p);
    raw[start..end].to_vec()
}

#[test]
fn type_error_golden_and_oracles() {
    let raw = raw_case(FAMILY, "type_error");
    let (normal, ultra) = renders(BUILD, &raw);
    assert_golden(FAMILY, "type_error", &normal, &ultra);

    assert_normal_lossless(family(), BUILD, &raw);
    assert_ultra_keeps_failures(
        family(),
        BUILD,
        &raw,
        &["E0308 src/main.rs:2:22 mismatched types: expected `u32`, found `&str`"],
    );
    assert_deterministic(family(), BUILD, &raw);
    assert_never_larger(family(), BUILD, &raw);
}

#[test]
fn type_error_ultra_is_the_summary_then_one_line_per_error() {
    let raw = raw_case(FAMILY, "type_error");
    let (_, ultra) = renders(BUILD, &raw);
    assert_eq!(ultra[0], "error: 1 | warn: 0");
    assert_eq!(ultra[1], "E0308 src/main.rs:2:22 mismatched types: expected `u32`, found `&str`");
    assert_eq!(ultra.len(), 2, "cargo's own summary lines are not in Ultra: {ultra:?}");
}

#[test]
fn type_error_keeps_the_code_frame_and_its_labels_intact_in_normal() {
    let raw = raw_case(FAMILY, "type_error");
    let (normal, _) = renders(BUILD, &raw);
    let block = block_of(&raw, "error[E0308]: mismatched types");
    assert_eq!(block.len(), 7, "the fixture block: header, location, frame, labels");
    assert!(contains_block(&normal, &block), "the code frame is kept verbatim:\n{normal:#?}");
}

#[test]
fn clippy_warnings_golden_grouped_by_file_in_compiler_order() {
    let raw = raw_case(FAMILY, "clippy_warnings");
    let (normal, ultra) = renders("cargo clippy", &raw);
    assert_golden(FAMILY, "clippy_warnings", &normal, &ultra);

    // Normal: the diagnostics sit under one heading for their file, and the
    // footer carries cargo's target and fixable hint. Shorter than raw, so it ships.
    assert!(bytes(&normal) < bytes(&raw), "Normal is shorter than the raw output");
    assert!(normal.contains(&"src/main.rs".to_string()), "the diagnostics are grouped under their file");
    assert_eq!(normal.last().unwrap(), "errors: 0 | warnings: 3 | bin: clippy_demo | fixable: 1");

    // Ultra: the success line, then every warning named by lint and location.
    assert_eq!(
        ultra,
        vec![
            "ok: built | warnings: 3 | 0.09s".to_string(),
            "warn unused_variables x1 (src/main.rs:2:9)".to_string(),
            "warn clippy::needless_return x1 (src/main.rs:3:5)".to_string(),
            "warn clippy::ptr_arg x1 (src/main.rs:1:13)".to_string(),
        ]
    );
    assert_normal_lossless(family(), "cargo clippy", &raw);
    assert_deterministic(family(), "cargo clippy", &raw);
    assert_never_larger(family(), "cargo clippy", &raw);
}

#[test]
fn every_warning_is_in_the_facts_by_lint_and_location() {
    let raw = raw_case(FAMILY, "clippy_warnings");
    let facts = family().facts(&raw).expect("understood");
    for (lint, loc) in [
        ("unused_variables", "src/main.rs:2:9"),
        ("clippy::needless_return", "src/main.rs:3:5"),
        ("clippy::ptr_arg", "src/main.rs:1:13"),
    ] {
        assert!(
            facts.iter().any(|f| f.starts_with("diag:Warning|") && f.contains(loc) && f.ends_with(&format!("|{lint}"))),
            "no fact for {lint} at {loc}"
        );
    }
    // Dropping one warning from the Normal rendering fails the oracle.
    let (normal, _) = renders("cargo clippy", &raw);
    let mut dropped = normal.clone();
    let start = dropped.iter().position(|l| l == "warning: unneeded `return` statement").unwrap();
    let end = dropped[start..].iter().position(|l| l.is_empty()).map(|p| start + p).unwrap();
    dropped.drain(start..=end);
    assert_ne!(family().facts(&dropped), family().facts(&raw), "a missing warning must fail the oracle");
}

#[test]
fn the_arrow_of_a_diagnostic_is_read_at_any_indentation() {
    // Line numbers of one digit print ` -->`, two digits `  -->`: the location is
    // the same either way.
    let raw = raw_case(FAMILY, "clippy_warnings");
    let base = parse_model(&raw).expect("parsable");
    for indent in ["  -->", "   -->"] {
        let widened: Vec<String> = raw
            .iter()
            .map(|l| match l.trim_start().strip_prefix("--> ") {
                Some(rest) => format!("{indent} {rest}"),
                None => l.clone(),
            })
            .collect();
        let model = parse_model(&widened).expect("parsable at this indentation");
        let locs: Vec<_> = model.diags.iter().map(|d| d.location.clone()).collect();
        let base_locs: Vec<_> = base.diags.iter().map(|d| d.location.clone()).collect();
        assert_eq!(locs, base_locs, "indent {indent:?}");
    }
}

#[test]
fn a_real_build_warning_names_its_lint_in_ultra() {
    let raw = raw_case(FAMILY, "build_warning");
    let (normal, ultra) = renders(BUILD, &raw);
    assert_golden(FAMILY, "build_warning", &normal, &ultra);
    assert_eq!(ultra[0], "ok: built | warnings: 1 | 0.59s");
    assert_eq!(ultra[1], "warn unused_variables x1 (src/main.rs:2:9)");
    assert_normal_lossless(family(), BUILD, &raw);
    assert_deterministic(family(), BUILD, &raw);
    assert_never_larger(family(), BUILD, &raw);
}

#[test]
fn a_real_clippy_run_with_deny_warnings_keeps_each_error_in_ultra() {
    let raw = raw_case(FAMILY, "clippy_deny_error");
    let (normal, ultra) = renders("cargo clippy -- -D warnings", &raw);
    assert_golden(FAMILY, "clippy_deny_error", &normal, &ultra);
    assert_eq!(ultra[0], "error: 2 | warn: 0");
    assert_ultra_keeps_failures(
        family(),
        "cargo clippy -- -D warnings",
        &raw,
        &["error src/main.rs:2:9", "error src/main.rs:3:5", "unneeded `return` statement"],
    );
    assert_normal_lossless(family(), "cargo clippy -- -D warnings", &raw);
    assert_deterministic(family(), "cargo clippy -- -D warnings", &raw);
    assert_never_larger(family(), "cargo clippy -- -D warnings", &raw);
}

#[test]
fn clippy_warnings_normal_keeps_each_help_and_note_block_verbatim() {
    let raw = raw_case(FAMILY, "clippy_warnings");
    let (normal, _) = renders("cargo clippy", &raw);
    let block = block_of(&raw, "warning: unneeded `return` statement");
    assert!(block.iter().any(|l| l.starts_with("help: remove `return`")), "the help block is in the block");
    assert!(contains_block(&normal, &block));
}

#[test]
fn successful_build_keeps_the_local_crates_and_its_progress() {
    let raw = raw_case(FAMILY, "ok_build");
    let (normal, ultra) = renders(BUILD, &raw);
    assert_golden(FAMILY, "ok_build", &normal, &ultra);

    // A success with nothing to fold is not shorter than its raw output: the
    // cleaned raw ships in Normal (rule 3).
    assert_eq!(normal, raw);
    assert_eq!(ultra, vec!["ok: built | warnings: 0 | 0.21s".to_string()]);
    assert_normal_lossless(family(), BUILD, &raw);
    assert_deterministic(family(), BUILD, &raw);
    assert_never_larger(family(), BUILD, &raw);
}

#[test]
fn up_to_date_build_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "up_to_date");
    let (normal, ultra) = renders(BUILD, &raw);
    assert_golden(FAMILY, "up_to_date", &normal, &ultra);
    assert_eq!(normal, raw, "rule 3: the one-line Finished output is shipped as it is");
    assert_eq!(ultra, vec!["ok: built | warnings: 0 | 0.01s".to_string()]);
    assert_normal_lossless(family(), BUILD, &raw);
}

#[test]
fn bench_fixture_golden_folds_registry_crates_and_groups_by_file() {
    let raw = raw_case(FAMILY, "bench_build");
    let (normal, ultra) = renders(BUILD, &raw);
    assert_golden(FAMILY, "bench_build", &normal, &ultra);

    assert!(!normal.iter().any(|l| l.contains("Compiling serde")), "registry crates are folded");
    // 33 `Compiling` lines, one of them the local squeez crate; 30 `Downloading`
    // lines, one of them the crates.io index (progress, not a crate).
    assert!(normal.contains(&"deps: 32 compiled | downloaded: 29".to_string()), "{normal:?}");
    assert!(normal.contains(&"   Downloading crates.io index".to_string()));
    assert!(normal.contains(&"src/commands/wrap.rs".to_string()));
    assert_eq!(normal.iter().filter(|l| *l == "src/commands/wrap.rs").count(), 1);
    assert_eq!(ultra[0], "error: 2 | warn: 5");
    assert!(ultra.contains(&"E0432 src/main.rs:3:5 unresolved import `crate::commands::nonexistent`: no `nonexistent` in `commands`".to_string()));
    assert!(ultra.contains(&"E0308 src/filter.rs:42:10 mismatched types: expected `usize`, found `String`".to_string()));
    assert!(ultra.contains(&"warn unused_variables x2 (src/commands/wrap.rs:45:9)".to_string()));

    assert_normal_lossless(family(), BUILD, &raw);
    assert_ultra_keeps_failures(
        family(),
        BUILD,
        &raw,
        &["src/main.rs:3:5", "src/filter.rs:42:10", "src/commands/generic.rs:88:4"],
    );
    assert_deterministic(family(), BUILD, &raw);
    assert_never_larger(family(), BUILD, &raw);
}

#[test]
fn warnings_without_a_lint_note_join_the_lint_of_the_same_message() {
    let raw = raw_case(FAMILY, "bench_build");
    let (_, ultra) = renders(BUILD, &raw);
    // The fixture prints the `unused_variables` note on one of two identical
    // warnings: both are counted under the lint.
    assert_eq!(
        ultra.iter().filter(|l| l.starts_with("warn ")).filter(|l| l.contains("unused variable `result`") || l.contains("unused_variables")).count(),
        1,
        "{ultra:?}"
    );
}

#[test]
fn unknown_shapes_fall_back_to_the_generic_renderer() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(parse_model(&garbage).is_none());
    assert_eq!(render_command(BUILD, &garbage, Level::Normal).unwrap(), generic::render(&garbage, Level::Normal));
    assert_eq!(render_command(BUILD, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));

    // `--message-format=json` prints one JSON object per line: not this shape.
    let json = vec![r#"{"reason":"compiler-artifact","target":{"name":"x"}}"#.to_string()];
    assert!(parse_model(&json).is_none());
    assert!(family().render(BUILD, &json, Level::Ultra).is_none());
}

#[test]
fn a_failure_with_a_finished_line_still_parses() {
    let raw = raw_case(FAMILY, "type_error");
    let mut odd = raw.clone();
    odd.push("    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.01s".to_string());
    assert!(parse_model(&odd).is_some());
}

#[test]
fn the_family_matches_build_check_and_clippy_only() {
    use squeez::rewrite::cargo_build::CargoBuild;
    use squeez::rewrite::Rewriter;
    for cmd in ["cargo build", "cargo +stable build --release", "cargo check --all-targets", "cargo clippy -- -D warnings"] {
        assert!(Rewriter::matches(&CargoBuild, cmd), "{cmd}");
    }
    // `cargo test` and `cargo nextest` belong to their own families.
    for cmd in ["cargo test", "cargo nextest run", "grep cargo build log.txt"] {
        assert!(!Rewriter::matches(&CargoBuild, cmd), "{cmd}");
    }
}

#[test]
fn filter_compress_uses_the_family_in_both_levels() {
    let raw = raw_case(FAMILY, "type_error");
    let normal = filter::compress(BUILD, raw.clone(), &Config { mode: Mode::Normal, ..Config::default() });
    let ultra = filter::compress(BUILD, raw.clone(), &Config { mode: Mode::Ultra, ..Config::default() });
    assert_eq!(normal, renders(BUILD, &raw).0);
    assert_eq!(ultra, renders(BUILD, &raw).1);
}
