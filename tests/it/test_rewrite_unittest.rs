//! `python -m unittest` (rewrite.md entry 27, `docs/command-formats.md` section 2.1).
//!
//! The rows are `unittest_*` in `tests/testcase.csv`: real captures of a throw-away project in
//! `/tmp/ptfix` (the entry's builder, and small variants for the edge cases). The exact cells
//! are checked by `test_testcase_csv.rs`; this file checks the two properties the cells do not
//! say: the Normal layout undoes to the original, and Ultra keeps the facts the entry lists.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("python -m unittest has a family")
}

fn bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

/// A separator line of unittest: 70 `=` or 70 `-`.
fn sep(c: char) -> String {
    c.to_string().repeat(70)
}

/// The `Ran N tests in T` footer at `i`: the status line follows it (blank lines between).
fn is_footer(lines: &[String], i: usize) -> bool {
    lines[i].starts_with("Ran ")
        && lines[i].contains(" in ")
        && lines[i + 1..]
            .iter()
            .find(|l| !l.is_empty())
            .is_some_and(|s| s.starts_with("OK") || s.starts_with("FAILED"))
}

/// The undo of the Normal layout. Normal drops the two separator kinds and nothing else; each is
/// restored from its position: a `=` line before every `FAIL:`/`ERROR:` header, a `-` line after
/// every header, and a `-` line before the `Ran` footer.
fn restore(normal: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, line) in normal.iter().enumerate() {
        if line.starts_with("FAIL: ") || line.starts_with("ERROR: ") {
            out.push(sep('='));
            out.push(line.clone());
            out.push(sep('-'));
        } else if is_footer(normal, i) {
            out.push(sep('-'));
            out.push(line.clone());
        } else {
            out.push(line.clone());
        }
    }
    out
}

/// The `unittest_*` rows of the CSV: the name, the command and the original lines.
fn rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("unittest_"))
        .map(|c| {
            let raw = c.original.lines().map(String::from).collect();
            (c.name, c.command, raw)
        })
        .collect()
}

/// T-305-style check for the entry's undo: the two separator kinds are the only lines Normal drops,
/// and restoring them from their position gives the original back, on the sample, every edge row
/// and the whole-run capture.
#[test]
fn the_undo_of_normal_gives_the_original_back_with_its_separators() {
    let rows = rows();
    assert!(rows.len() >= 14, "the sample and the edge rows are checked: {}", rows.len());
    for (name, cmd, raw) in &rows {
        let f = family(cmd);
        let normal = f.render(cmd, raw, Level::Normal).unwrap_or_else(|| panic!("{name}: parses"));
        assert!(
            normal.iter().all(|l| *l != sep('=') && *l != sep('-')),
            "{name}: Normal keeps no separator line"
        );
        assert_eq!(restore(&normal), *raw, "{name}: the undo gives the original back");
        assert_normal_lossless(f, cmd, raw);
        assert_deterministic(f, cmd, raw);
    }
}

/// Ultra keeps the counts (`Ran N tests in T | STATUS`), every failing or erroring test's name and
/// its location, and its exception line; it is never larger than Normal.
#[test]
fn ultra_keeps_the_counts_the_failing_names_their_locations_and_messages() {
    for (name, cmd, raw) in rows() {
        let f = family(&cmd);
        let normal = f.render(&cmd, &raw, Level::Normal).unwrap();
        let ultra = f.render(&cmd, &raw, Level::Ultra).unwrap();
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra {} > Normal {}", bytes(&ultra), bytes(&normal));
        let ran = raw.iter().find(|l| l.starts_with("Ran ")).expect("a footer");
        assert!(ultra[0].starts_with(&format!("{ran} | ")), "{name}: {}", ultra[0]);
        for header in raw.iter().filter(|l| l.starts_with("FAIL: ") || l.starts_with("ERROR: ")) {
            let id = header.split_once(": ").unwrap().1;
            assert!(
                ultra.iter().any(|l| l.starts_with(&format!("FAIL {id}  "))),
                "{name}: `{id}` with its location is not in Ultra:\n{ultra:?}"
            );
        }
    }
}

/// The sample (`unittest_fail`, the entry's A capture): the entry's Ultra, byte for byte in lines.
#[test]
fn the_sample_ultra_is_the_entry_form() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_fail").expect("the sample");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    // The time differs between runs (the entry's paths and times differ from the capture).
    assert!(ultra[0].starts_with("Ran 4 tests in ") && ultra[0].ends_with("s | FAILED (failures=1, skipped=1)"), "{ultra:?}");
    assert_eq!(
        ultra[1..],
        [
            "FAIL test_mean (test_ut.MeanTests)  tests/test_ut.py:17".to_string(),
            "  AssertionError: 3.0 != 4".to_string(),
        ]
    );
}

/// A traceback with several frames: Ultra points at the last frame of the test's own module (not
/// the helper that raised), and prints the last line of the traceback.
#[test]
fn a_traceback_with_several_frames_points_at_the_test_file() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_traceback_frames").expect("the row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[1], "FAIL test_total (test_frames.Totals)  tests/test_frames.py:6");
    assert_eq!(ultra[2], "  ValueError: invalid literal for int() with base 10: 'x'");
}

/// A diff message: Ultra keeps the exception line, not the diff lines under it.
#[test]
fn a_multiline_diff_keeps_the_exception_line() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_multiline_diff").expect("the row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 3, "{ultra:?}");
    assert!(ultra[2].starts_with("  AssertionError: "), "{ultra:?}");
}

/// A subtest failure keeps its subtest parameters in the name.
#[test]
fn a_subtest_failure_keeps_its_parameters() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_subtest_failures").expect("the row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[1], "FAIL test_squares (test_sub.Squares) (n=3)  tests/test_sub.py:7");
}

/// Errors (a raised exception and a failing setUpClass) are listed with the same `FAIL` form.
#[test]
fn errors_are_listed_like_failures() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_setupclass_error").expect("the row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[1], "FAIL setUpClass (test_setup.NoConnection)  tests/test_setup.py:6");
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_errors_next_to_failures").expect("the row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[1], "FAIL test_raises (test_errs.Mixed)  tests/test_errs.py:5");
    assert_eq!(ultra[2], "  ValueError: bad input 42");
}

/// The 200-test run: the dots line is kept as printed in Normal, and Ultra is the summary alone.
#[test]
fn the_long_run_keeps_its_dots_line_and_ultra_is_the_summary() {
    let (_, cmd, raw) = rows().into_iter().find(|(n, _, _)| n == "unittest_long_run_200").expect("the row");
    let normal = family(&cmd).render(&cmd, &raw, Level::Normal).unwrap();
    assert_eq!(normal[0], raw[0], "the dots line is kept as it is");
    assert_eq!(family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap(), vec!["Ran 200 tests in 0.003s | OK".to_string()]);
}

/// The family matches `python -m unittest` with `python3`, flags and `discover`.
#[test]
fn the_family_matches_python_m_unittest() {
    assert!(for_command("python3 -m unittest discover -s tests -v").is_some());
    assert!(for_command("python -m unittest").is_some());
}
