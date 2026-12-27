//! pytest default and `-q` forms (T-306, rewrite.md entry 26, `docs/command-formats.md` section 2.1).
//! The rows are `pytest_dots_*` in `tests/testcase.csv`: real runs in a throw-away project
//! (the entry's builders, and one more project for the edge cases). `tests/golden/rewrite/pytest/
//! dots_mixed` is the largest of them.
//!
//! The undo (`restore`) is written here, apart from the family's code. pytest fills each
//! progress line to the terminal width: on a pipe 80 columns, so a line is 79 characters long
//! with its percentage at the end (`[ 66%]`, `pytest` formats it `[{:3}%]`). Normal keeps
//! `file chars [66%]` only, so the undo re-pads to 79. A line already wider than that (a long
//! file name) keeps one space, as pytest prints it. The width comes from the terminal, not from
//! the file names: the Normal text does not carry it, so a run in another width is re-padded
//! to 79 here, which is the only loss this layout can have. Nothing else changes.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

const CMD_DEFAULT: &str = "python3 -m pytest -p no:cacheprovider";
const CMD_QUIET: &str = "pytest -q -p no:cacheprovider";
/// The width of a progress line on a pipe (80 columns, less one: pytest's `fullwidth - w - 1`).
const PROGRESS_WIDTH: usize = 79;

/// The rows the Normal layout reads as progress lines (`pytest_dots_quiet_collection_error`
/// has none: its `-q` final line alone is what the layout reads).
const DOTS_ROWS: [&str; 17] = [
    "pytest_dots_pass",
    "pytest_dots_fail",
    "pytest_dots_quiet_fail",
    "pytest_dots_quiet_pass",
    "pytest_dots_long_name",
    "pytest_dots_one_file_100",
    "pytest_dots_exitfirst",
    "pytest_dots_diff",
    "pytest_dots_ids_spaces_brackets",
    "pytest_dots_all_kinds",
    "pytest_dots_quiet_collection_error",
    // T-310 edge rows, real runs: the short summary's matched and unmatched lines, a multi-line
    // assertion, a message cut short, `-rxs`, `--tb=no`, and test output that looks like the echo.
    "pytest_dots_same_name_two_files",
    "pytest_dots_multiline_assertion",
    "pytest_dots_truncated_message",
    "pytest_dots_rxs_xfail_skip",
    "pytest_dots_tb_no",
    "pytest_dots_captured_warnings_text",
];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("pytest has a family")
}

/// The CSV row of a case, by name.
fn row(name: &str) -> common::testcase::Case {
    load().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no row `{name}`"))
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

fn bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

/// Whether a line's last word is progress characters (`.FsxXE`), as the layout reads them.
fn is_progress_body(body: &str) -> bool {
    let chars = body.rsplit(' ').next().unwrap_or("");
    !chars.is_empty() && chars.bytes().all(|b| b".FsxXE".contains(&b))
}

/// The undo of one line: a progress line re-padded to 79 columns with its percentage at the
/// end (`[ 66%]`); any other line as it is.
fn restore_line(l: &str) -> String {
    let Some(i) = l.rfind('[') else { return l.to_string() };
    let Some(n) = l[i..].strip_prefix('[').and_then(|r| r.strip_suffix("%]")) else {
        return l.to_string();
    };
    let body = l[..i].trim_end();
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || !is_progress_body(body) {
        return l.to_string();
    }
    let padded = format!("[{n:>3}%]");
    let pad = PROGRESS_WIDTH.saturating_sub(body.chars().count() + padded.len()).max(1);
    format!("{body}{}{padded}", " ".repeat(pad))
}

/// The bare final line of a `-q` run or a Normal rendering: `N ... in 0.05s`, no padding.
fn is_bare_final(l: &str) -> bool {
    let Some((counts, time)) = l.rsplit_once(" in ") else { return false };
    !l.starts_with('=')
        && !counts.is_empty()
        && time.ends_with('s')
        && time[..time.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.')
        && !time[..time.len() - 1].is_empty()
}

/// The undo of the Normal layout, written here apart from the family's code: a `== X` title and a
/// `__ X` header are put back as pytest's separator lines, the bare final line is padded (a run
/// with a platform line), and progress lines are re-padded.
fn restore(normal: &[String]) -> Vec<String> {
    let platform = normal.iter().any(|l| l.starts_with("platform "));
    let bare_final = normal.iter().rposition(|l| is_bare_final(l));
    normal
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if let Some(t) = l.strip_prefix("== ") {
                squeez::rewrite::pytest::centred(t, '=')
            } else if let Some(t) = l.strip_prefix("__ ") {
                squeez::rewrite::pytest::centred(t, '_')
            } else if platform && bare_final == Some(i) {
                squeez::rewrite::pytest::centred(l, '=')
            } else {
                restore_line(l)
            }
        })
        .collect()
}

/// Whether a raw line is one the Normal layout drops on purpose: the banner (a fixed sentence), the
/// `warnings.warn(...)` echo, and the short summary's title and its `FAILED`/`ERROR` lines (copies of
/// what a block says). The blank lines are not compared at all.
fn dropped_on_purpose(l: &str) -> bool {
    let t = l.trim();
    (t.starts_with('=') && t.contains("test session starts"))
        || t.starts_with("warnings.warn(")
        || (t.starts_with('=') && t.contains("short test summary info"))
        || t.starts_with("FAILED ")
        || t.starts_with("ERROR ")
}

/// The undo must give back every raw line the Normal layout keeps, in order, and the only raw lines
/// it leaves out are the ones `dropped_on_purpose` names.
fn assert_undoes(name: &str, raw: &[String], normal: &[String]) {
    let kept: Vec<String> = restore(normal).iter().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect();
    let mut left = kept.clone();
    let mut want = Vec::new();
    for l in raw.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()) {
        match left.iter().position(|k| k == l) {
            Some(i) => {
                left.remove(i);
                want.push(l.to_string());
            }
            None => assert!(dropped_on_purpose(l), "{name}: the Normal layout dropped {l:?}, which is not a dropped kind"),
        }
    }
    assert_eq!(kept, want, "{name}: the undo gives the kept raw lines back");
}

/// The failures a final line counts: `failed` plus `error(s)`.
fn failures_in(summary: &str) -> usize {
    let counts = summary.split(" in ").next().unwrap_or("");
    counts
        .split(", ")
        .filter_map(|part| {
            let (n, word) = part.split_once(' ')?;
            (word.starts_with("failed") || word.starts_with("error")).then(|| n.parse::<usize>().ok()).flatten()
        })
        .sum()
}

#[test]
fn normal_undoes_to_the_original_on_every_dots_row() {
    for name in DOTS_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        let normal = f.render(&c.command, &raw, Level::Normal).expect("a dots run renders in Normal");
        assert_undoes(name, &raw, &normal);
        assert_normal_lossless(f, &c.command, &raw);
        assert_eq!(normal, lines_of(&c.normal), "{name}: the CSV cell is this Normal rendering");
    }
}

#[test]
fn the_entry_sample_is_the_entry_in_both_modes() {
    let pass = row("pytest_dots_pass");
    let f = family(&pass.command);
    let raw = lines_of(&pass.original);
    assert_eq!(bytes(&f.render(&pass.command, &raw, Level::Normal).unwrap()), 860, "the passing Normal (T-310: banner, titles, final line)");
    assert_eq!(bytes(&f.render(&pass.command, &raw, Level::Ultra).unwrap()), 30, "the entry's passing Ultra");
    let fail = row("pytest_dots_fail");
    let f = family(&fail.command);
    let raw = lines_of(&fail.original);
    assert_eq!(bytes(&f.render(&fail.command, &raw, Level::Normal).unwrap()), 1476, "the entry 29 proposed block, byte for byte");
    assert_eq!(bytes(&f.render(&fail.command, &raw, Level::Ultra).unwrap()), 265, "the entry's failing Ultra");
}

#[test]
fn ultra_keeps_the_summary_the_failures_their_locations_and_messages() {
    let cases: [(&str, &[&str]); 10] = [
        ("pytest_dots_pass", &["passed, 2 skipped in "]),
        (
            "pytest_dots_fail",
            &[
                "3 failed, 7 passed, 2 skipped in ",
                "FAIL tests/test_calc.py::test_add_negative  line 8",
                "  assert -5 == -6",
                "FAIL tests/test_calc.py::test_mean  line 23",
                "  assert 2.3333333333333335 == 2",
                "FAIL tests/test_ut.py::MeanTests::test_mean  line 17",
                "  AssertionError: 3.0 != 4",
            ],
        ),
        (
            "pytest_dots_quiet_fail",
            &[
                "FAIL tests/test_calc.py::test_add_negative  line 8",
                "FAIL tests/test_calc.py::test_parse[[x]-3]  line 12",
                "FAIL tests/test_calc.py::test_mean  line 27",
                "FAIL tests/test_ut.py::MeanTests::test_mean  line 14",
                "FAIL tests/test_diff.py::test_long_diff  line 2",
                "  At index 9 diff: 10 != 11",
            ],
        ),
        ("pytest_dots_quiet_pass", &["4 passed, 1 warning in "]),
        ("pytest_dots_long_name", &["1 passed in "]),
        ("pytest_dots_one_file_100", &["3 passed in "]),
        (
            "pytest_dots_exitfirst",
            &["1 failed, 1 passed in ", "FAIL tests/test_calc.py::test_add_negative  line 8", "  assert -5 == -6"],
        ),
        (
            "pytest_dots_diff",
            &["FAIL tests/test_diff.py::test_long_diff  line 2", "  At index 9 diff: 10 != 11", "  Use -v to get more diff"],
        ),
        (
            "pytest_dots_ids_spaces_brackets",
            &[
                "FAIL tests/test_ids.py::test_it[a b]  line 5",
                "  AssertionError: assert 'a b' == 'ok'",
                "FAIL tests/test_ids.py::test_it[x - y]  line 5",
            ],
        ),
        (
            "pytest_dots_all_kinds",
            &[
                "7 failed, 7 passed, 2 skipped, 1 xfailed, 1 xpassed, 1 warning, 1 error in ",
                "FAIL tests/test_err.py::test_uses_broken  line 5",
                "  RuntimeError: fixture failed",
                "FAIL tests/test_calc.py::test_parse[[x]-3]  line 12",
                "  ValueError: invalid literal for int() with base 10: '[x]'",
                "FAIL tests/test_diff.py::test_long_diff  line 2",
                "FAIL tests/test_ids.py::test_it[x - y]  line 5",
                "  + x - y",
            ],
        ),
    ];
    for (name, needles) in cases {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        let ultra = f.render(&c.command, &raw, Level::Ultra).expect("a dots run renders in Ultra");
        let normal = f.render(&c.command, &raw, Level::Normal).expect("a dots run renders in Normal");
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is larger than Normal");
        assert!(!ultra[0].starts_with('=') && ultra[0].contains(" in "), "{name}: the summary line: {}", ultra[0]);
        let text = ultra.join("\n");
        for needle in needles {
            assert!(text.contains(needle), "{name}: Ultra dropped {needle:?}:\n{text}");
        }
        let fails = ultra.iter().filter(|l| l.starts_with("FAIL ")).count();
        assert_eq!(fails, failures_in(&ultra[0]), "{name}: one FAIL line per failed or errored test");
        assert!(!text.contains("UserWarning") && !text.contains("PASSED"), "{name}: passing tests and warnings are dropped");
    }
}

#[test]
fn ultra_of_a_dots_run_is_never_larger_and_is_deterministic() {
    for name in DOTS_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        assert_deterministic(f, &c.command, &raw);
        assert_never_larger(f, &c.command, &raw);
    }
}

#[test]
fn the_mixed_run_golden_and_oracles() {
    let raw = raw_case("pytest", "dots_mixed");
    let f = family(CMD_DEFAULT);
    let normal = f.render(CMD_DEFAULT, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD_DEFAULT, &raw, Level::Ultra).expect("parsable");
    assert_golden("pytest", "dots_mixed", &normal, &ultra);
    assert_undoes("dots_mixed", &raw, &normal);
    assert_normal_lossless(f, CMD_DEFAULT, &raw);
    assert_deterministic(f, CMD_DEFAULT, &raw);
    assert_never_larger(f, CMD_DEFAULT, &raw);
}

#[test]
fn both_spellings_route_to_the_family() {
    assert!(for_command(CMD_DEFAULT).is_some(), "python3 -m pytest");
    assert!(for_command(CMD_QUIET).is_some(), "pytest -q");
    assert!(for_command("pytest -x tests/").is_some(), "pytest -x");
}
