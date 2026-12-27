//! Table-driven Normal and Ultra cases. Every row of `tests/testcase.csv` runs
//! through the same steps as `squeez filter "<command>" < original`
//! (`src/commands/filter_stdin.rs`), once in Normal and once in Ultra, and both
//! outputs must equal the `normal` and `ultra` cells byte for byte.
//!
//! The CSV rules are in `tests/common/testcase.rs`. `flag` is applied over the
//! defaults; the mode of each run comes from its column, not from `flag`.
//!
//! `SQUEEZ_CASE_FILTER=<substring>` runs only the rows whose command contains it.
//! There is no auto-update: expected cells are changed by editing the csv by hand.

use crate::common;

use common::testcase::{check_flag, load, parse_cases, Case, HEADER, REQUIRED};
use squeez::config::{Config, Mode};
use squeez::context::intensity;
use squeez::filter;

/// The config of a run: defaults, then the `flag` pairs, then the column's mode.
fn config_for(flag: &str, mode: Mode) -> Config {
    let mut config = Config::from_ini(&flag.replace(';', "\n"));
    config.mode = mode;
    config
}

/// The stdout `squeez filter` writes for these output lines: nothing when there
/// are none, otherwise the lines joined with LF and a final LF.
fn stdout_of(lines: Vec<String>) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

/// The steps of `filter_stdin::run`, with the config from the row's flag.
fn run(case: &Case, mode: Mode) -> String {
    let loaded = config_for(&case.flag, mode);
    let level = intensity::for_mode(&loaded);
    let config = intensity::scale(&loaded, level);
    let lines: Vec<String> = case.original.lines().map(String::from).collect();
    stdout_of(filter::compress(&case.command, lines, &config))
}

/// The rows to run. `filter` keeps the rows whose command contains it. A filter
/// that matches nothing is an error, not a silent pass.
fn select<'a>(cases: &'a [Case], filter: Option<&str>) -> Result<Vec<&'a Case>, String> {
    let Some(filter) = filter else {
        return Ok(cases.iter().collect());
    };
    let picked: Vec<&Case> = cases.iter().filter(|c| c.command.contains(filter)).collect();
    if picked.is_empty() {
        Err(format!("SQUEEZ_CASE_FILTER={filter:?} matches no row's command"))
    } else {
        Ok(picked)
    }
}

struct Failure {
    row: usize,
    name: String,
    command: String,
    column: &'static str,
    mode: &'static str,
    expected: String,
    actual: String,
}

/// Runs each case in both modes and collects every mismatch. Nothing stops at the first.
fn check(cases: &[&Case]) -> Vec<Failure> {
    let mut failures = Vec::new();
    for case in cases {
        let columns = [
            ("normal", "Normal", Mode::Normal, case.normal.as_str()),
            ("ultra", "Ultra", Mode::Ultra, case.ultra.as_str()),
        ];
        for (column, mode_name, mode, expected) in columns {
            let actual = run(case, mode);
            if actual != expected {
                failures.push(Failure {
                    row: case.row,
                    name: case.name.clone(),
                    command: case.command.clone(),
                    column,
                    mode: mode_name,
                    expected: expected.to_string(),
                    actual,
                });
            }
        }
    }
    failures
}

fn report(failures: &[Failure], checked: usize) -> String {
    let mut out = format!(
        "{} cell(s) differ from tests/testcase.csv ({checked} row(s) checked):\n",
        failures.len()
    );
    for f in failures {
        out.push_str(&format!(
            "\nrow {} `{}`, command `{}`, column {} ({} mode)\n  expected: {:?}\n  actual:   {:?}\n",
            f.row, f.name, f.command, f.column, f.mode, f.expected, f.actual
        ));
    }
    out
}

#[test]
fn every_row_matches_its_normal_and_ultra_cells() {
    let cases = load();
    let filter = std::env::var("SQUEEZ_CASE_FILTER").ok();
    let picked = select(&cases, filter.as_deref()).unwrap_or_else(|e| panic!("{e}"));
    let failures = check(&picked);
    if !failures.is_empty() {
        panic!("{}", report(&failures, picked.len()));
    }
}

#[test]
fn the_seed_rows_are_in_the_file() {
    let names: Vec<String> = load().into_iter().map(|c| c.name).collect();
    assert!(names.contains(&"terraform_version".to_string()), "{names:?}");
    assert!(names.contains(&"jq_small_array".to_string()), "{names:?}");
}

fn csv(body: &str) -> String {
    format!("{}\n{body}", HEADER.join(","))
}

#[test]
fn a_quoted_comma_stays_in_one_field() {
    let cases = parse_cases(&csv("a,\"ls -l a,b\",,x,y,z\n")).unwrap();
    assert_eq!(cases[0].command, "ls -l a,b");
    assert_eq!(cases[0].original, "x");
}

#[test]
fn a_doubled_quote_is_one_quote() {
    let cases = parse_cases(&csv("a,c,,\"say \"\"hi\"\"\",y,z\n")).unwrap();
    assert_eq!(cases[0].original, "say \"hi\"");
}

#[test]
fn a_newline_inside_a_field_is_kept_exactly() {
    let cases = parse_cases(&csv("a,c,,\"one\ntwo\n\",\"\n\",z\n")).unwrap();
    assert_eq!(cases[0].original, "one\ntwo\n");
    assert_eq!(cases[0].normal, "\n");
}

#[test]
fn an_empty_flag_cell_is_allowed_and_means_defaults() {
    let cases = parse_cases(&csv("a,c,,x,y,z\n")).unwrap();
    assert_eq!(cases[0].flag, "");
    assert_eq!(config_for("", Mode::Normal).max_lines, Config::default().max_lines);
}

#[test]
fn a_crlf_outside_quotes_is_rejected() {
    let err = parse_cases(&csv("a,c,,x,y,z\r\n")).unwrap_err();
    assert!(err.contains("row 2") && err.contains("CR outside quotes"), "{err}");
}

#[test]
fn a_crlf_inside_quotes_is_kept_as_data() {
    let cases = parse_cases(&csv("a,c,,\"x\r\ny\",y,z\n")).unwrap();
    assert_eq!(cases[0].original, "x\r\ny");
}

#[test]
fn a_row_with_the_wrong_column_count_names_its_row() {
    let err = parse_cases(&csv("a,c,,x,y,z\nb,c,,x,y\n")).unwrap_err();
    assert!(err.contains("row 3") && err.contains("5 columns"), "{err}");
}

#[test]
fn a_duplicate_name_fails_with_both_rows() {
    let err = parse_cases(&csv("a,c1,,x,y,z\na,c2,,x,y,z\n")).unwrap_err();
    assert!(err.contains("duplicate name `a`") && err.contains("row 3") && err.contains("row 2"), "{err}");
}

#[test]
fn a_duplicate_command_flag_and_original_fails() {
    let err = parse_cases(&csv("a,c,,x,y,z\nb,c,,x,q,w\n")).unwrap_err();
    assert!(err.contains("duplicate case `b`") && err.contains("row 2"), "{err}");
    // Same command and original with another flag is a different case.
    assert!(parse_cases(&csv("a,c,,x,y,z\nb,c,max_lines=3,x,q,w\n")).is_ok());
}

#[test]
fn an_empty_required_cell_fails_for_each_required_column() {
    for column in REQUIRED {
        let idx = HEADER.iter().position(|h| *h == column).unwrap();
        let mut cells = ["a", "c", "", "x", "y", "z"];
        cells[idx] = "";
        let body = format!("{}\n", cells.join(","));
        let err = parse_cases(&csv(&body)).unwrap_err();
        assert!(err.contains(&format!("empty `{column}` cell")), "{column}: {err}");
    }
}

#[test]
fn an_unclosed_quote_and_a_missing_final_lf_fail() {
    assert!(parse_cases(&csv("a,c,,\"x,y,z\n")).unwrap_err().contains("never closes"));
    assert!(parse_cases(&csv("a,c,,x,y,z")).unwrap_err().contains("end with LF"));
}

#[test]
fn a_flag_is_key_value_pairs_over_the_defaults_and_the_column_sets_the_mode() {
    let config = config_for("max_lines=7;find_max_results=3", Mode::Ultra);
    assert_eq!(config.max_lines, 7);
    assert_eq!(config.find_max_results, 3);
    assert_eq!(config.dedup_min, Config::default().dedup_min);
    assert_eq!(config.mode, Mode::Ultra);
}

#[test]
fn a_flag_item_without_equals_fails() {
    let err = parse_cases(&csv("a,c,max_lines,x,y,z\n")).unwrap_err();
    assert!(err.contains("row 2") && err.contains("not key=value"), "{err}");
    assert!(check_flag("max_lines").is_err());
}

#[test]
fn the_filter_keeps_rows_whose_command_contains_it() {
    let cases = parse_cases(&csv("a,ps aux,,x,y,z\nb,docker ps,,x,q,w\n")).unwrap();
    let picked = select(&cases, Some("ps")).unwrap();
    assert_eq!(picked.len(), 2);
    let picked = select(&cases, Some("docker")).unwrap();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].name, "b");
    assert_eq!(select(&cases, None).unwrap().len(), 2);
}

#[test]
fn a_filter_matching_no_row_is_an_error() {
    let cases = parse_cases(&csv("a,ps aux,,x,y,z\n")).unwrap();
    let err = select(&cases, Some("nothing-here")).unwrap_err();
    assert!(err.contains("matches no row"), "{err}");
}

#[test]
fn a_mismatch_is_reported_with_its_row_column_and_both_outputs() {
    let case = Case {
        row: 4,
        name: "demo".into(),
        command: "some-unknown-tool --version".into(),
        flag: String::new(),
        original: "Terraform v1.11.3\non linux_amd64\n".into(),
        normal: "Terraform v1.11.3\non linux_amd64 \n".into(),
        ultra: "Terraform v1.11.3\non linux_amd64\n".into(),
    };
    let failures = check(&[&case]);
    assert_eq!(failures.len(), 1, "only the normal cell differs");
    let text = report(&failures, 1);
    assert!(text.contains("row 4 `demo`"), "{text}");
    assert!(text.contains("column normal (Normal mode)"), "{text}");
    assert!(text.contains("expected: \"Terraform v1.11.3\\non linux_amd64 \\n\""), "{text}");
    assert!(text.contains("actual:   \"Terraform v1.11.3\\non linux_amd64\\n\""), "{text}");
}

/// The rows whose original may end without a newline: the real tool prints none.
const NO_FINAL_NEWLINE: &[&str] = &["top_interactive"];

/// `tests/testcase_synthetic.txt`: one `row_name: reason` per line, the rows named `*_synthetic`.
fn synthetic_list() -> Vec<(String, String)> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testcase_synthetic.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (name, reason) = l.split_once(": ").unwrap_or_else(|| panic!("no `: reason` in {l:?}"));
            (name.trim().to_string(), reason.trim().to_string())
        })
        .collect()
}

#[test]
fn every_synthetic_row_is_listed_with_its_reason_and_every_listed_name_is_a_row() {
    let cases = load();
    let listed = synthetic_list();
    for c in cases.iter().filter(|c| c.name.ends_with("_synthetic")) {
        assert!(listed.iter().any(|(n, _)| *n == c.name), "row `{}` is _synthetic but not in tests/testcase_synthetic.txt", c.name);
    }
    for (name, reason) in &listed {
        assert!(cases.iter().any(|c| c.name == *name), "tests/testcase_synthetic.txt lists `{name}`, which is not a row");
        assert!(!reason.is_empty(), "tests/testcase_synthetic.txt: `{name}` has no reason");
    }
}

#[test]
fn every_original_is_a_real_capture_with_provenance() {
    for c in load() {
        assert!(!c.original.is_empty(), "row `{}`: empty original", c.name);
        if !NO_FINAL_NEWLINE.contains(&c.name.as_str()) {
            assert!(c.original.ends_with('\n'), "row `{}`: the original does not end with a newline", c.name);
        }
        for session in ["/tmp/claude-1000", "scratchpad/"] {
            assert!(!c.original.contains(session), "row `{}`: the original holds another session's path `{session}`", c.name);
        }
    }
}
