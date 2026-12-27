//! pytest rewriter (T-265, `docs/command-formats.md` section 2.1): golden
//! renderings and the oracles. Every raw capture under
//! `tests/golden/rewrite/pytest/` is a real `pytest -v` run on a small project
//! with a parametrized test, a skip, an xfail, an xpass, captured stdout and
//! stderr, a warning, and a collection error.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "pytest";
const CMD: &str = "pytest -v";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("pytest has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn mixed_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "fail_params_skips_xfails");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "fail_params_skips_xfails", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL tests/test_math.py::test_add[0-0-1]",
            "E       assert 0 == 1",
            "FAIL tests/test_math.py::test_prints_and_fails",
            "E       AssertionError: sum is wrong",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn mixed_run_ultra_is_the_summary_then_one_block_per_failure() {
    let raw = raw_case(FAMILY, "fail_params_skips_xfails");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(
        ultra[0],
        "ok: 3 | fail: 2 | skipped: 1 | xfailed: 1 | xpassed: 1 | warnings: 1 | 0.12s"
    );
    assert!(!ultra.iter().any(|l| l.contains("test_skipped")), "skipped names are not failures");
    assert!(!ultra.iter().any(|l| l.contains("Captured stdout")), "captured output is not in Ultra");
    assert!(!ultra.iter().any(|l| l.contains("PASSED")), "passing names are dropped");
}

#[test]
fn normal_groups_passing_ids_by_file_and_keeps_parameter_ids() {
    let raw = raw_case(FAMILY, "fail_params_skips_xfails");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    let file = normal
        .iter()
        .position(|l| l == "tests/test_math.py")
        .expect("ids are grouped under their file");
    assert_eq!(normal[file + 1], "  test_add[1-2-3]");
    assert!(normal.contains(&"  test_add[2-2-4]".to_string()));
    assert!(normal.contains(&"failed: 2".to_string()));
    assert!(normal.iter().any(|l| l == "  test_skipped (not yet)"));
    assert!(normal.iter().any(|l| l == "  test_expected_failure (known bug)"));
    assert!(normal.iter().any(|l| l == "  test_unexpected_pass (fixed already)"));
}

#[test]
fn stderr_capture_and_the_assertion_message_survive_in_ultra() {
    let raw = raw_case(FAMILY, "stderr_capture");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "stderr_capture", &normal, &ultra);
    assert_eq!(ultra[0], "ok: 0 | fail: 1 | 0.03s");
    assert!(ultra.contains(&"FAIL tests/test_stream.py::test_writes_to_stderr  line 7".to_string()));
    assert!(normal.iter().any(|l| l.contains("Captured stderr call")), "stderr section kept");
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn passing_run_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "pass_only");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "pass_only", &normal, &ultra);
    assert_eq!(ultra.len(), 1, "a success is exactly one line: {ultra:?}");
    assert!(ultra[0].starts_with("ok: 2 | fail: 0 | "));
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn collection_error_is_an_error_block_with_its_file() {
    let raw = raw_case(FAMILY, "collection_error");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "collection_error", &normal, &ultra);
    assert!(ultra.contains(&"FAIL tests/test_broken.py".to_string()));
    assert!(ultra.iter().any(|l| l == "  E   ModuleNotFoundError: No module named 'does_not_exist'"));
    assert!(normal.iter().any(|l| l == "!!!!!!!!!!!!!!!!!!!! Interrupted: 1 error during collection !!!!!!!!!!!!!!!!!!!!"));
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

/// T-306: `-q` prints its progress lines without file names and a final line without `====`;
/// the family reads them (before, it left the run to the generic renderer).
#[test]
fn quiet_output_is_read_from_its_progress_lines() {
    let raw = raw_case(FAMILY, "quiet_progress");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "quiet_progress", &normal, &ultra);
    assert_eq!(ultra[0], "2 failed, 3 passed, 1 skipped, 1 xfailed, 1 xpassed, 1 warning in 0.04s");
    assert!(ultra.contains(&"FAIL tests/test_math.py::test_add[0-0-1]  line 10".to_string()));
    assert!(ultra.contains(&"FAIL tests/test_math.py::test_prints_and_fails  line 30".to_string()));
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn the_family_matches_only_pytest_commands() {
    assert!(for_command("pytest -v").is_some());
    assert!(for_command("python3 -m pytest tests/ -v").is_some());
    assert!(for_command("uv run pytest").is_some());
    // The registry may route other families for `grep`; this checks the pytest matcher itself.
    assert!(!squeez::rewrite::Rewriter::matches(&squeez::rewrite::pytest::Pytest, "grep pytest log.txt"));
}
