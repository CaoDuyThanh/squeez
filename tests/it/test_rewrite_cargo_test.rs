//! `cargo test` rewriter: golden renderings and the oracles (T-264, the
//! reference family of `docs/command-formats.md` section 2.1).
//!
//! The raw captures under `tests/golden/rewrite/cargo_test/` are real outputs:
//! `fail` and `ok` come from the reference crate used for the spec, and
//! `multi_suite` (a lib suite, an integration suite and the doc-tests),
//! `compile_error` and `unparsable` (`cargo test --help`) were captured on this
//! machine. None is synthetic.

use crate::common;

use common::rewrite::*;
use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::rewrite::cargo_test::{parse_model, Model, Status, Totals};
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "cargo_test";
const CMD: &str = "cargo test";
/// The lines the tests of the whole real run printed (a child process writes them to stdout).
const PRINTED_LINES: usize = 16;

fn family() -> &'static dyn Family {
    for_command(CMD).expect("cargo test has a family")
}

fn renders(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family();
    (
        f.render(CMD, raw, Level::Normal).expect("parsable"),
        f.render(CMD, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn failing_run_golden_and_oracles() {
    let raw = raw_case(FAMILY, "fail");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "fail", &normal, &ultra);

    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL tests::math::adds_wrong  src/lib.rs:9:35",
            "assertion `left == right` failed: two plus two",
            "left: 4 | right: 5",
            "FAIL tests::text::boom  src/lib.rs:14:64",
            "index out of bounds: the len is 0 but the index is 3",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn failing_run_ultra_is_the_spec_form_and_keeps_the_ignored_count() {
    let raw = raw_case(FAMILY, "fail");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ok: 3 | fail: 2 | ignored: 1 | 0.00s");
    assert!(!ultra.iter().any(|l| l.contains("RUST_BACKTRACE")), "backtrace note dropped");
    assert!(!ultra.iter().any(|l| l.contains("adds_negative")), "passing names dropped");
}

#[test]
fn passing_run_is_one_line_in_ultra() {
    let raw = raw_case(FAMILY, "ok");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "ok", &normal, &ultra);

    assert_eq!(ultra, vec!["ok: 5 | fail: 0 | ignored: 1 | 0.00s".to_string()]);
    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn several_suites_golden_and_totals() {
    let raw = raw_case(FAMILY, "multi_suite");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "multi_suite", &normal, &ultra);

    // lib: 5 ok, 1 ignored; integration: 1 ok, 1 failed; doc-tests: nothing.
    assert_eq!(ultra[0], "ok: 6 | fail: 1 | ignored: 1 | 0.00s");
    assert!(normal.iter().any(|l| l.starts_with("suite: tests/it.rs")));
    assert!(normal.iter().any(|l| l.starts_with("total: ok 6 | fail: 1")));
    assert_normal_lossless(family(), CMD, &raw);
    assert_ultra_keeps_failures(
        family(),
        CMD,
        &raw,
        &[
            "FAIL adds_wrong_in_integration  tests/it.rs:10:5",
            "assertion `left == right` failed: integration sum",
            "left: 5 | right: 6",
        ],
    );
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn multi_crate_build_golden_lists_every_compiled_crate() {
    // Real run: two crates compiled (libc and this crate, with its path). The
    // build line must list both, in order, and the oracle must see both.
    let raw = raw_case(FAMILY, "multi_crate");
    let (normal, ultra) = renders(&raw);
    assert_golden(FAMILY, "multi_crate", &normal, &ultra);

    assert!(normal.contains(
        &"build: libc v0.2.183, squeez v1.50.0 (/media/thanh/data/Projects/squeez) | test [unoptimized + debuginfo] | 10.03s"
            .to_string()
    ));
    assert!(normal.contains(&"downloaded: libc v0.2.183".to_string()));
    assert!(
        normal.iter().any(|l| l == "info: installing component 'rustc'"),
        "rustup lines are kept verbatim"
    );
    assert_eq!(ultra, vec!["ok: 14 | fail: 0 | 0.00s".to_string()]);

    let facts = family().facts(&raw).expect("understood");
    assert!(facts.contains("build:compiling:libc v0.2.183"));
    assert!(facts.contains("build:compiling:squeez v1.50.0 (/media/thanh/data/Projects/squeez)"));
    assert!(facts.contains("build:downloaded:libc v0.2.183"));

    assert_normal_lossless(family(), CMD, &raw);
    assert_deterministic(family(), CMD, &raw);
    assert_never_larger(family(), CMD, &raw);
}

#[test]
fn compile_error_before_the_tests_falls_back_to_the_generic_path() {
    let raw = raw_case(FAMILY, "compile_error");
    assert!(family().render(CMD, &raw, Level::Ultra).is_none(), "must not be parsed");
    let (normal, ultra) = (
        render_command(CMD, &raw, Level::Normal).unwrap(),
        render_command(CMD, &raw, Level::Ultra).unwrap(),
    );
    assert_eq!(normal, generic::render(&raw, Level::Normal));
    assert_eq!(ultra, generic::render(&raw, Level::Ultra));
    assert_golden(FAMILY, "compile_error", &normal, &ultra);
    assert!(ultra.iter().any(|l| l.contains("error[E0308]")), "the error stays visible");
}

#[test]
fn unparsable_output_falls_back_without_panicking() {
    let raw = raw_case(FAMILY, "unparsable");
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
    let normal = render_command(CMD, &raw, Level::Normal).unwrap();
    let ultra = render_command(CMD, &raw, Level::Ultra).unwrap();
    assert_golden(FAMILY, "unparsable", &normal, &ultra);
    assert_eq!(ultra, generic::render(&raw, Level::Ultra));
}

#[test]
fn filter_compress_uses_the_family_in_both_levels() {
    let raw = raw_case(FAMILY, "fail");
    let normal = filter::compress(CMD, raw.clone(), &Config { mode: Mode::Normal, ..Config::default() });
    let ultra = filter::compress(CMD, raw.clone(), &Config { mode: Mode::Ultra, ..Config::default() });
    assert_eq!(normal, renders(&raw).0);
    assert_eq!(ultra, renders(&raw).1);
}

#[test]
fn the_family_matches_only_cargo_test() {
    assert!(for_command("cargo +stable test --lib").is_some());
    // Superseded by T-266: `cargo build` now belongs to the cargo_build family.
    assert!(for_command("cargo build").is_some());
    assert!(for_command("cargo test-utils").is_none());
}

/// T-305: the whole real run of this repository (`cargo +stable test --no-fail-fast`: 159 test
/// binaries and the doc-tests, 2051 tests, lines a test printed through a child process) parses:
/// Normal keeps every suite and its printed lines, Ultra is one summary line.
#[test]
fn the_real_full_run_parses_every_suite_and_keeps_its_printed_lines() {
    let raw = raw_case(FAMILY, "real_full_run");
    let model = squeez::rewrite::cargo_test::parse_model(&raw).expect("every suite parses");
    assert_eq!(model.suites.len(), 160);
    assert_eq!(model.suites.iter().map(|s| s.output.len()).sum::<usize>(), PRINTED_LINES);
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "real_full_run", &normal, &ultra);
    assert_eq!(ultra.len(), 1, "{ultra:?}");
    assert!(ultra[0].starts_with("ok: 2051 | fail: 0 | "), "{ultra:?}");
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

/// T-304: the CSV rows of the minutes build and of the printed lines keep their facts, and Ultra is
/// never larger than Normal.
#[test]
fn the_minutes_and_printed_line_rows_keep_their_facts() {
    let mut checked = 0;
    for case in common::testcase::load().into_iter().filter(|c| c.name.starts_with("cargo_test_")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let f = family();
        assert_normal_lossless(f, &case.command, &raw);
        assert_never_larger(f, &case.command, &raw);
        checked += 1;
    }
    assert_eq!(checked, 2, "the two cargo test rows");
}

fn word(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Failed => "FAILED",
        Status::Ignored => "ignored",
    }
}

/// The parsed run printed back in libtest's layout: the undo of the Normal layout (the family's own
/// decoder reads the Normal text, this prints it again).
fn libtest_lines(m: &Model) -> Vec<String> {
    let mut out: Vec<String> = m.notes.clone();
    out.extend(m.build.downloaded.iter().map(|d| format!("    Downloaded {d}")));
    out.extend(m.build.compiling.iter().map(|c| format!("   Compiling {c}")));
    if let (Some(profile), Some(time)) = (&m.build.profile, &m.build.time) {
        let (name, bracket) = profile.split_once(' ').expect("`test [unoptimized + debuginfo]`");
        out.push(format!("    Finished `{name}` profile {bracket} target(s) in {time}"));
    }
    for s in &m.suites {
        match s.label.strip_prefix("Doc-tests ") {
            Some(name) => out.push(format!("   Doc-tests {name}")),
            None => out.push(format!("     Running {}", s.label)),
        }
        let n = s.tests.len();
        out.push(format!("running {n} test{}", if n == 1 { "" } else { "s" }));
        // An ignored test's reason is printed after `ignored, ` (T-309: Normal keeps it).
        out.extend(s.tests.iter().map(|t| match &t.reason {
            Some(reason) => format!("test {} ... ignored, {reason}", t.name),
            None => format!("test {} ... {}", t.name, word(t.status)),
        }));
        out.extend(s.output.iter().map(|o| o.line.clone()));
        if !s.failures.is_empty() {
            out.push("failures:".to_string());
            for f in &s.failures {
                out.push(format!("---- {} stdout ----", f.name));
                out.extend(f.lines.iter().cloned());
            }
            out.push("failures:".to_string());
            out.extend(s.failures.iter().map(|f| format!("    {}", f.name)));
        }
        let t = &s.totals;
        let verdict = if t.failed == 0 { "ok" } else { "FAILED" };
        out.push(format!(
            "test result: {verdict}. {} passed; {} failed; {} ignored; {} measured; {} filtered out; finished in {}",
            t.passed, t.failed, t.ignored, t.measured, t.filtered, t.finished
        ));
    }
    out.extend(m.footer.iter().cloned());
    out
}

/// A status line a printed line split (`test a ... probe: 42`, the status `ok` on the next line) read
/// as the status line and the printed line: the same position loss as a printed line between tests.
fn unsplit(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let split = lines[i].trim().strip_prefix("test ").and_then(|rest| rest.split_once(" ... ")).and_then(|(name, printed)| {
            let next = lines.get(i + 1)?.trim();
            let status = matches!(next, "ok" | "FAILED" | "ignored");
            (status && !matches!(printed, "ok" | "FAILED" | "ignored")).then(|| (name.to_string(), printed.to_string(), next.to_string()))
        });
        match split {
            Some((name, printed, status)) => {
                out.push(format!("test {name} ... {status}"));
                out.push(printed);
                i += 2;
            }
            None => {
                out.push(lines[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// The lines of a run that the test can compare: trimmed and without blank lines, sorted (the order
/// is compared separately, for the suite headers only).
fn canon(lines: &[String]) -> Vec<String> {
    let mut v: Vec<String> = lines.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    v.sort();
    v
}

fn suite_headers(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| l.starts_with("Running ") || l.starts_with("Doc-tests "))
        .map(str::to_string)
        .collect()
}

/// Every run this family parses: the golden captures and the CSV rows of cargo test.
fn parsed_runs() -> Vec<(String, Vec<String>)> {
    let mut runs: Vec<(String, Vec<String>)> = ["fail", "ok", "multi_suite", "real_full_run"]
        .iter()
        .map(|c| (c.to_string(), raw_case(FAMILY, c)))
        .collect();
    for case in common::testcase::load().into_iter().filter(|c| c.name.starts_with("cargo_test_") || c.name.starts_with("cargotest_")) {
        runs.push((case.name, case.original.lines().map(String::from).collect()));
    }
    runs.into_iter().filter(|(_, raw)| parse_model(raw).is_some()).collect()
}

fn bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

/// T-305: the undo of the Normal layout gives the run back. What it may not give back, and the test
/// allows: blank lines and the indentation of the template lines (`   Compiling`, `     Running`, ...);
/// the order of the lines within a suite: Normal groups and sorts the test names, and a line a test
/// printed moves to after the suite's test lines (the place among them is the one loss the entry
/// names; a status line that a printed line split is compared as the status and the printed line).
/// The suites themselves keep their order and their header lines.
#[test]
fn the_undo_of_normal_gives_the_run_back_up_to_the_stated_order() {
    let runs = parsed_runs();
    assert!(runs.len() >= 10, "the parsed runs are checked: {}", runs.len());
    for (name, raw) in &runs {
        let f = family();
        let normal = f.render(CMD, raw, Level::Normal).expect("parsable");
        let model = squeez::rewrite::cargo_test::decode_normal(&normal).expect("the Normal layout decodes");
        let back = libtest_lines(&model);
        assert_eq!(suite_headers(&back), suite_headers(raw), "{name}: the suites, in order");
        assert_eq!(canon(&back), canon(&unsplit(raw)), "{name}: the same lines, up to order");
        assert_normal_lossless(f, CMD, raw);
    }
}

/// T-305: Ultra keeps the counts, each failing test's name and location, and never grows.
#[test]
fn ultra_keeps_the_counts_the_failures_and_their_locations_on_every_parsed_run() {
    for (name, raw) in parsed_runs() {
        let model = parse_model(&raw).unwrap();
        let normal = family().render(CMD, &raw, Level::Normal).unwrap();
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra {} > Normal {}", bytes(&ultra), bytes(&normal));
        let sum = |f: fn(&Totals) -> usize| model.suites.iter().map(|s| f(&s.totals)).sum::<usize>();
        let (passed, failed, ignored) = (sum(|t| t.passed), sum(|t| t.failed), sum(|t| t.ignored));
        assert!(ultra[0].starts_with(&format!("ok: {passed} | fail: {failed}")), "{name}: {}", ultra[0]);
        if ignored > 0 {
            assert!(ultra[0].contains(&format!("ignored: {ignored}")), "{name}: {}", ultra[0]);
        }
        for s in &model.suites {
            for f in &s.failures {
                let at = ultra.iter().position(|l| l.starts_with(&format!("FAIL {}", f.name))).unwrap_or_else(|| panic!("{name}: {} is not in Ultra", f.name));
                if let Some(loc) = f.lines.iter().find_map(|l| l.split_once("panicked at ").map(|(_, r)| r.trim_end_matches(':').trim())) {
                    assert!(ultra[at].ends_with(loc), "{name}: the location {loc} is in {}", ultra[at]);
                }
            }
        }
    }
}

/// T-309: an ignored test's status line with its reason (`test x ... ignored, needs network`) comes back
/// byte for byte from the Normal line `  x  # needs network`.
#[test]
fn an_ignored_reason_line_comes_back_byte_for_byte() {
    let case = common::testcase::load().into_iter().find(|c| c.name == "cargotest_ignored_reason").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let line = raw.iter().find(|l| l.contains(" ... ignored, ")).expect("the ignored line with its reason").clone();
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let model = squeez::rewrite::cargo_test::decode_normal(&normal).expect("decodes");
    assert!(libtest_lines(&model).contains(&line), "{line:?} is not restored");
    assert!(normal.iter().any(|l| l.ends_with("  # needs network")), "{normal:?}");
}
