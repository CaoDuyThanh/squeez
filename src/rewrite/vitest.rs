//! Vitest, verbose text and `--reporter=json` (`docs/command-formats.md` section
//! 2.1). The model, renderers, Normal decoder and fact set are the jest family's
//! (`jest.rs`); this file parses vitest's text output.
//!
//! Vitest's verbose text lists passing titles (`✓`) and skipped ones (`↓`). It
//! prints todo tests the same way as skipped ones, so the Normal group holds
//! both; the summary keeps the footer's split. A file that fails to load has no
//! frame in the JSON reporter, so its Ultra line has the id and the message only.

use crate::rewrite::{Facts, Rewriter};
use super::columns::is_digits;

use super::jest::{
    facts_with, normal_lines, parse_any, ultra_lines, Run, Status, Test, Totals, ID_SEP, SUITE_FAILED,
};

pub struct Vitest;

impl Rewriter for Vitest {
    type Model = Run;

    fn name(&self) -> &'static str {
        "vitest"
    }

    fn matches(&self, cmd: &str) -> bool {
        super::jest::tool_is(cmd, "vitest")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Run> {
        parse_any(lines, parse_vitest_text)
    }

    fn normal(&self, m: &Run) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Run) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_vitest_text)
    }
}

fn is_console(l: &str) -> bool {
    l.starts_with("stdout | ") || l.starts_with("stderr | ")
}

fn is_status(l: &str) -> bool {
    l.starts_with(" ✓ ") || l.starts_with(" × ") || l.starts_with(" ↓ ")
}

fn is_ms(d: &str) -> bool {
    d.strip_suffix("ms")
        .is_some_and(is_digits)
}

/// `vt/math.test.js > add > adds` → file and `add › adds`.
fn split_name(name: &str) -> Option<(String, String)> {
    let mut parts = name.split(" > ");
    let file = parts.next()?.trim().to_string();
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        return None;
    }
    Some((file, rest.join(ID_SEP)))
}

/// A failure header: `vt/math.test.js > add > adds`, or for a file that failed
/// to load `vt/broken.test.js [ vt/broken.test.js ]`.
fn block_name(rest: &str) -> Option<(String, String)> {
    match rest.split_once(" [ ") {
        Some((file, _)) => Some((file.trim().to_string(), SUITE_FAILED.to_string())),
        None => split_name(rest),
    }
}

/// A status line: `✓ vt/math.test.js > add > adds 2ms`.
fn status_test(rest: &str, status: Status) -> Option<Test> {
    let (name, duration) = match rest.rsplit_once(' ') {
        Some((n, d)) if is_ms(d) => (n, Some(d.to_string())),
        _ => (rest, None),
    };
    let (file, title) = split_name(name)?;
    Some(Test { file, title, status, duration, block: Vec::new() })
}

fn close(open: &mut Option<Test>, out: &mut Vec<Test>) {
    if let Some(mut t) = open.take() {
        while t.block.last().is_some_and(|l| l.trim().is_empty()) {
            t.block.pop();
        }
        out.push(t);
    }
}

/// `Tests  3 failed | 4 passed | 1 skipped | 1 todo (9)` and
/// `Duration  283ms (transform …)`.
fn vitest_totals(footer: &[String]) -> Option<Totals> {
    let mut t = Totals::default();
    let mut tests_line = false;
    for l in footer {
        let s = l.trim();
        if let Some(rest) = s.strip_prefix("Tests") {
            if !rest.starts_with(' ') {
                continue;
            }
            tests_line = true;
            let body = rest.trim().split(" (").next()?;
            for part in body.split(" | ") {
                let (n, word) = part.trim().split_once(' ')?;
                let n: usize = n.parse().ok()?;
                match word {
                    "passed" => t.ok = n,
                    "failed" => t.fail = n,
                    "skipped" => t.skipped = n,
                    "todo" => t.todo = n,
                    _ => return None,
                }
            }
        } else if let Some(rest) = s.strip_prefix("Duration") {
            let token = rest.split_whitespace().next()?;
            let ms: f64 = token.strip_suffix("ms")?.parse().ok()?;
            t.time = format!("{:.3}s", ms / 1000.0);
        }
    }
    if !tests_line || t.time.is_empty() {
        return None;
    }
    Some(t)
}

/// Vitest's verbose text output. Anything not understood returns `None`.
pub fn parse_vitest_text(lines: &[String]) -> Option<Run> {
    let mut run = Run::default();
    let mut tests: Vec<Test> = Vec::new();
    let mut open: Option<Test> = None;
    let mut i = 0;
    while i < lines.len() && !super::jest::is_footer(&lines[i]) {
        let l = lines[i].as_str();
        // A separator does not end a block: vitest prints a failure's `Caused by`
        // lines after one.
        if l.starts_with(" FAIL  ") || is_status(l) || is_console(l) {
            close(&mut open, &mut tests);
        }
        if let Some(rest) = l.strip_prefix(" FAIL  ") {
            let (file, title) = block_name(rest)?;
            open = Some(Test {
                file,
                title,
                status: Status::Failed,
                duration: None,
                block: vec![l.to_string()],
            });
        } else if l.starts_with('⎯') || l.starts_with(" × ") || l.trim_start().starts_with('→') {
            // Section headings and separators are implied by the counts; a
            // failing test's `×` line and its `→` detail are repeated by its
            // block below.
        } else if let Some(rest) = l.strip_prefix(" ✓ ") {
            tests.push(status_test(rest, Status::Passed)?);
        } else if let Some(rest) = l.strip_prefix(" ↓ ") {
            tests.push(status_test(rest, Status::Skipped)?);
        } else if is_console(l) {
            run.pre.push(l.to_string());
            while i + 1 < lines.len() {
                let next = lines[i + 1].as_str();
                if next.trim().is_empty()
                    || is_status(next)
                    || is_console(next)
                    || next.starts_with(" FAIL  ")
                    || next.starts_with('⎯')
                    || super::jest::is_footer(next)
                {
                    break;
                }
                i += 1;
                run.pre.push(lines[i].clone());
            }
        } else if l.starts_with(" RUN ") {
            run.pre.push(l.to_string());
        } else if let Some(t) = open.as_mut() {
            t.block.push(l.to_string());
        } else if !l.trim().is_empty() {
            return None;
        }
        i += 1;
    }
    close(&mut open, &mut tests);
    run.tests = tests;
    run.footer = lines[i..].to_vec();
    run.totals = vitest_totals(&run.footer)?;
    let failed = run
        .tests
        .iter()
        .filter(|t| t.status == Status::Failed && t.title != SUITE_FAILED)
        .count();
    if failed != run.totals.fail {
        return None;
    }
    Some(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const TEXT: &str = " RUN  v3.2.7 /w

 ✓ vt/pass.test.js > basics > adds small numbers 1ms
stdout | vt/m.test.js > add > prints
debug line

 ✓ vt/m.test.js > add > add(1, 2) is 3 2ms
 ↓ vt/m.test.js > add > skipped for now

⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯ Failed Tests 1 ⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯
 FAIL  vt/m.test.js > add > add(0, 0) is 1
AssertionError: expected +0 to be 1 // Object.is equality

- Expected
+ Received

- 1
+ 0

 ❯ vt/m.test.js:6:23
      4| describe('add', () => {
      5|   test.each([[1, 2, 3]])('x', () => {
      6|     expect(add(a, b)).toBe(want);
       |                       ^

⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯[1/1]⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯

 Test Files  1 failed | 1 passed (2)
      Tests  1 failed | 2 passed | 1 skipped (4)
   Start at  14:49:16
   Duration  279ms (transform 40ms)
";

    #[test]
    fn parses_passing_skipped_and_failing_tests_with_their_console_output() {
        let run = parse_vitest_text(&text_lines(TEXT)).expect("parsed");
        assert_eq!(run.pre.len(), 3, "RUN line and the stdout block");
        assert_eq!(run.tests.len(), 4);
        assert_eq!(run.tests[0].title, "basics › adds small numbers");
        assert_eq!(run.tests[0].duration.as_deref(), Some("1ms"));
        assert_eq!(run.totals.time, "0.279s");
    }

    #[test]
    fn ultra_gives_id_location_and_the_message() {
        let run = parse_vitest_text(&text_lines(TEXT)).unwrap();
        let ultra = ultra_lines(&run);
        assert_eq!(ultra[0], "ok: 2 | fail: 1 | skipped: 1 | 0.279s");
        assert_eq!(ultra[1], "FAIL vt/m.test.js › add › add(0, 0) is 1  line 6");
        assert_eq!(ultra[2], "  AssertionError: expected +0 to be 1 // Object.is equality");
        // Five non-blank message lines: all fit under the eight-line cap.
        assert_eq!(ultra.len(), 2 + 5);
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let run = parse_vitest_text(&text_lines(TEXT)).unwrap();
        let back = super::super::jest::decode_normal(&normal_lines(&run)).unwrap();
        assert_eq!(super::super::jest::facts_of(&back), super::super::jest::facts_of(&run));
    }

    #[test]
    fn a_suite_that_failed_to_load_is_a_failure_with_its_file() {
        let text = " FAIL  vt/broken.test.js [ vt/broken.test.js ]
Error: Cannot find module './x.js'
 ❯ vt/broken.test.js:1:1

⎯⎯⎯⎯⎯⎯⎯⎯⎯⎯ Failed Suites 1 ⎯⎯⎯⎯⎯⎯⎯⎯⎯

 Test Files  1 failed (1)
      Tests  no tests
   Duration  12ms";
        // "no tests" is not a count the parser reads: not understood, fallback.
        assert!(parse_vitest_text(&text_lines(text)).is_none());
        let with_counts = text.replace("Tests  no tests", "Tests  0 passed (0)");
        let run = parse_vitest_text(&text_lines(&with_counts)).expect("parsed");
        assert_eq!(run.tests[0].title, SUITE_FAILED);
        let ultra = ultra_lines(&run);
        assert!(ultra.contains(&"FAIL vt/broken.test.js".to_string()));
    }

    #[test]
    fn matches_vitest_commands() {
        assert!(Vitest.matches("npx vitest run"));
        assert!(Vitest.matches("vitest --reporter=json"));
        assert!(!Vitest.matches("npx jest"));
    }
}
