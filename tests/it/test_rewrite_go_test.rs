//! `go test` rewriter (`docs/command-formats.md` section 2.1): golden renderings
//! and the oracles, text and `-json`.
//!
//! Go is not installed on the machine that wrote these fixtures, so every raw
//! capture under `tests/golden/rewrite/go_test/` is SYNTHETIC: written by hand to
//! the documented `go test` text and `go test -json` formats. Each case name
//! starts with `synthetic_`, and so does each test function that reads one.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "go_test";
const CMD: &str = "go test ./...";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("go test has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn synthetic_text_mixed_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_text_mixed");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_text_mixed", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL example.com/m/mathx.TestAdd  add_test.go:12",
            "expected 4, got 5",
            "FAIL example.com/m/mathx.TestTable/case_2  table_test.go:20",
            "want 3 got 4",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_text_mixed_ultra_drops_the_implied_parent_and_the_skip() {
    let raw = raw_case(FAMILY, "synthetic_text_mixed");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    // T-301 #11: one package is `1 package` (count nouns are singular for one).
    assert_eq!(ultra[0], "ok: 1 package | fail: 1 | no test files: 1");
    assert!(!ultra.iter().any(|l| l.contains("TestTable  ") || l.ends_with("mathx.TestTable")));
    assert!(!ultra.iter().any(|l| l.contains("case_3") || l.contains("not today")));
    assert!(!ultra.iter().any(|l| l.contains("strx")), "a passing package is not a failure");
}

#[test]
fn synthetic_text_mixed_normal_keeps_the_failing_package_verbatim() {
    // The module's own Normal layout: the size rule of `render` ships the raw text
    // for an output this small, so the layout is checked here, unshortened.
    let raw = raw_case(FAMILY, "synthetic_text_mixed");
    let model = squeez::rewrite::go_test::parse_text(&raw).unwrap();
    let normal = squeez::rewrite::go_test::normal_lines(&model);
    assert_eq!(normal[0], "ok: 1 package | fail: 1 | no test files: 1");
    assert!(normal.contains(&"--- FAIL: TestAdd (0.00s)".to_string()));
    assert!(normal.contains(&"    --- SKIP: TestTable/case_3 (0.00s)".to_string()));
    assert!(normal.contains(&"ok example.com/m/strx 0.004s".to_string()));
    assert!(normal.contains(&"? example.com/m/empty [no test files]".to_string()));
}

#[test]
fn synthetic_text_verbose_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_text_verbose");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_text_verbose", &normal, &ultra);

    // clockx passed with no output: one line and its name, compact.
    assert!(normal.contains(&"ok example.com/m/clockx 0.002s".to_string()));
    assert!(normal.contains(&"  TestNow 0.00s".to_string()));
    // strx passed but printed a log line: its output is kept verbatim.
    assert!(normal.contains(&"    strx_test.go:9: reversed 3 runes".to_string()));
    assert!(normal.contains(&"ok  \texample.com/m/strx\t0.004s".to_string()));

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL example.com/m/mathx.TestAdd  add_test.go:12",
            "FAIL example.com/m/mathx.TestTable/case_2  table_test.go:20",
            "want 3 got 4",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_text_verbose_ultra_drops_passing_and_skipped_names() {
    let raw = raw_case(FAMILY, "synthetic_text_verbose");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ok: 2 packages | fail: 1");
    for name in ["TestUpper", "TestSkip", "TestNow", "TestReverse", "reversed 3 runes"] {
        assert!(!ultra.iter().any(|l| l.contains(name)), "{name} is not in Ultra: {ultra:?}");
    }
}

#[test]
fn synthetic_text_panic_build_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_text_panic_build");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_text_panic_build", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL example.com/m/mathx.TestPanic  panic_test.go:9",
            "panic: runtime error: index out of range [3] with length 0 [recovered]",
            "panic: boom",
            "FAIL example.com/m/bad [build failed]",
            "./bad_test.go:3:2: undefined: foo",
        ],
    );
    assert!(!ultra.iter().any(|l| l.contains("goroutine")), "the trace is not in Ultra");
    assert!(!ultra.iter().any(|l| l.contains("testing.go")), "toolchain frames are not in Ultra");
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_text_pass_ultra_is_one_line() {
    let raw = raw_case(FAMILY, "synthetic_text_pass");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_text_pass", &normal, &ultra);
    assert_eq!(ultra, vec!["ok: 2 packages | fail: 0 | no test files: 1".to_string()]);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_json_mixed_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_json_mixed");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_json_mixed", &normal, &ultra);

    // The -json events rebuild the same packages as the text form.
    assert!(normal.contains(&"ok example.com/m/strx 0.004s".to_string()));
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL example.com/m/mathx.TestAdd  add_test.go:12",
            "FAIL example.com/m/mathx.TestTable/case_2  table_test.go:20",
            "want 3 got 4",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_json_pass_ultra_is_one_line() {
    let raw = raw_case(FAMILY, "synthetic_json_pass");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "synthetic_json_pass", &normal, &ultra);
    assert_eq!(ultra, vec!["ok: 1 package | fail: 0".to_string()]);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn synthetic_unparsable_output_falls_back_to_the_generic_path() {
    let raw = raw_case(FAMILY, "synthetic_unparsable");
    assert!(family().render(CMD, &raw, Level::Normal).is_none(), "must not be parsed");
    assert!(family().render(CMD, &raw, Level::Ultra).is_none(), "must not be parsed");
    let normal = render_command(CMD, &raw, Level::Normal).unwrap();
    let ultra = render_command(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(normal, generic::render(&raw, Level::Normal));
    assert_eq!(ultra, generic::render(&raw, Level::Ultra));
    assert_golden(FAMILY, "synthetic_unparsable", &normal, &ultra);
}

#[test]
fn synthetic_matches_go_test_only() {
    assert!(for_command("go test ./...").is_some());
    assert!(for_command("go test -v -run TestAdd ./pkg").is_some());
    assert!(for_command("go build ./...").is_none());
    // The registry may route other families for `grep`; this checks the go test matcher itself.
    assert!(!squeez::rewrite::Rewriter::matches(&squeez::rewrite::go_test::GoTest, "grep go test log.txt"));
}
