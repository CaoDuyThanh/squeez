//! mypy rewriter (T-266, `docs/command-formats.md` section 2.2): golden renderings
//! and oracles. `column_errors` and `no_column_errors` and `clean` are real `mypy`
//! 2.4.1 runs (`--show-column-numbers` on and off, and a clean run). `bench_notes`
//! is the existing bench fixture `bench/fixtures/mypy_errors.txt` (not a capture
//! here): it carries `note:` lines, which the real runs above do not.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "mypy";
const CMD: &str = "mypy --show-column-numbers services";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("mypy has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn column_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "column_errors");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "column_errors", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "return-value x2  handler.py:5, handler.py:23",
            "Incompatible return value type (got \"str\", expected \"int\")",
            "arg-type x1  handler.py:15",
            "Argument 1 to \"len\" has incompatible type \"str | None\"; expected \"Sized\"",
            "assignment x1  handler.py:19",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn run_without_columns_keeps_lines_only() {
    let raw = raw_case(FAMILY, "no_column_errors");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "no_column_errors", &normal, &ultra);
    assert!(normal.contains(&"  5 error return-value Incompatible return value type (got \"str\", expected \"int\")".to_string()));
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(family(), CMD, &raw, &["handler.py:5"]);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn notes_are_kept_in_normal_and_dropped_in_ultra() {
    let raw = raw_case(FAMILY, "bench_fixture_notes");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "bench_fixture_notes", &normal, &ultra);
    assert!(normal.iter().any(|l| l.contains("note - See https://mypy.rtfd.io")));
    assert!(!ultra.iter().any(|l| l.contains("mypy.rtfd.io")), "notes are not failures");
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(family(), CMD, &raw, &["return-value x12"]);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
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
    let raw: Vec<String> = vec!["mypy: can't read file 'x.py': No such file".into()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    assert_eq!(
        render_command(CMD, &raw, Level::Ultra).unwrap(),
        generic::render(&raw, Level::Ultra)
    );
}

#[test]
fn matches_mypy_commands_only() {
    assert!(for_command("mypy src").is_some());
    assert!(for_command("python3 -m mypy .").is_some());
    assert!(for_command("echo mypy").is_none());
}
