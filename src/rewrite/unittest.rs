//! `python -m unittest` (`python3 -m unittest`, `discover`, with or without `-v`), rewrite.md
//! entry 27 and `docs/command-formats.md` section 2.1.
//!
//! The shape: a body (the progress line of dots, or the `-v` test lines, and whatever the tests
//! printed), then one block per failure or error (a 70 `=` line, `FAIL: name (class)` or
//! `ERROR: name (class)`, a 70 `-` line, the traceback), then a 70 `-` line, `Ran N tests in T`, a
//! blank line and the status (`OK`, `OK (skipped=1)`, `FAILED (failures=1, errors=1)`). Lines after
//! the status are what a test printed after the run ended (stdout is flushed at exit). Anything
//! else, and a separator in a place the shape does not allow, makes `parse` return `None`.
//!
//! Normal: the output with the two separator kinds dropped, every other line verbatim. The undo
//! restores them from their position: a `=` line before each block, a `-` line after each block
//! header and before `Ran`.
//!
//! Ultra: `Ran N tests in T | STATUS`, then per failure or error `FAIL <name> (<class>)  <file>:<line>`
//! (the last frame of the test's own module file, shown relative to the discover start directory)
//! and the exception line of its traceback. The body, the passing names and the frames before the
//! last are dropped.

use super::paths::base_name;
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// A separator line: 70 `=` or 70 `-`, as unittest prints them.
const SEPARATOR: usize = 70;

fn is_eq(line: &str) -> bool {
    line.len() == SEPARATOR && line.bytes().all(|b| b == b'=')
}

fn is_dash(line: &str) -> bool {
    line.len() == SEPARATOR && line.bytes().all(|b| b == b'-')
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The lines before the first block: the progress line, the `-v` lines, what the tests printed.
    pub body: Vec<String>,
    pub blocks: Vec<Block>,
    /// `Ran 4 tests in 0.001s`, as printed.
    pub ran: String,
    /// The line between `Ran` and the status: blank.
    pub between: Vec<String>,
    /// `OK (skipped=1)` or `FAILED (failures=1, skipped=1)`, as printed.
    pub status: String,
    /// Lines after the status line.
    pub rest: Vec<String>,
    /// The discover start directory (`tests` in `discover -s tests`), `.` when none is given.
    pub start: String,
}

/// One failure or error: its `FAIL: ` or `ERROR: ` header (as printed) and the lines after the
/// `-` line, up to the next `=` line or the `-` line before `Ran` (the traceback and the blank line
/// that follows it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub header: String,
    pub lines: Vec<String>,
}

pub struct Unittest;

impl Rewriter for Unittest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "unittest"
    }

    /// `python`, `python3` (or a path to one) followed by `-m unittest`.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        words
            .windows(3)
            .any(|w| base_name(w[0]).starts_with("python") && w[1] == "-m" && w[2] == "unittest")
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Model> {
        parse_model(cmd, lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        // Raw output and the Normal rendering both keep the `Ran N tests` footer; the facts are the
        // lines without the separators (the only lines Normal drops).
        if !cleaned.iter().any(|l| parse_ran(l).is_some()) {
            return None;
        }
        Some(cleaned.iter().filter(|l| !is_eq(l) && !is_dash(l)).map(|l| format!("line:{l}")).collect())
    }
}

/// The footer: the last `Ran N tests in T` line that the status line follows (blank lines between).
/// Returns the index of the `Ran` line and of the status line.
fn find_footer(lines: &[String]) -> Option<(usize, usize)> {
    for ran in (0..lines.len()).rev() {
        if parse_ran(&lines[ran]).is_none() {
            continue;
        }
        let Some(status) = (ran + 1..lines.len()).find(|&k| !lines[k].is_empty()) else {
            continue;
        };
        if lines[status].starts_with("OK") || lines[status].starts_with("FAILED") {
            return Some((ran, status));
        }
    }
    None
}

/// `Ran 4 tests in 0.001s` → 4 (also `Ran 1 test in ...`).
fn parse_ran(line: &str) -> Option<usize> {
    let rest = line.strip_prefix("Ran ")?;
    let (n, tail) = rest.split_once(' ')?;
    if !(tail.starts_with("test in ") || tail.starts_with("tests in ")) {
        return None;
    }
    n.parse().ok()
}

/// `OK`, `OK (skipped=1)` or `FAILED (failures=1, errors=1)`: whether it passed, and the counts in
/// its parentheses.
fn parse_status(line: &str) -> Option<(bool, Vec<(String, usize)>)> {
    let (word, counts) = match line.split_once(" (") {
        Some((word, rest)) => (word, rest.strip_suffix(')')?),
        None => (line, ""),
    };
    let ok = match word {
        "OK" => true,
        "FAILED" => false,
        _ => return None,
    };
    let mut parsed = Vec::new();
    if !counts.is_empty() {
        for part in counts.split(", ") {
            let (name, n) = part.rsplit_once('=')?;
            parsed.push((name.to_string(), n.parse().ok()?));
        }
    }
    // A failed run names what failed.
    if !ok && parsed.is_empty() {
        return None;
    }
    Some((ok, parsed))
}

fn count_of(counts: &[(String, usize)], name: &str) -> usize {
    counts.iter().find(|(n, _)| n == name).map_or(0, |(_, v)| *v)
}

/// The discover start directory: the word after `-s` (or `--start-directory`) following `unittest`.
fn discover_start(cmd: &str) -> String {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let Some(at) = words.iter().position(|w| *w == "unittest") else {
        return ".".to_string();
    };
    words[at + 1..]
        .windows(2)
        .find(|w| w[0] == "-s" || w[0] == "--start-directory")
        .map_or_else(|| ".".to_string(), |w| w[1].trim_end_matches('/').to_string())
}

pub fn parse_model(cmd: &str, lines: &[String]) -> Option<Model> {
    let (ran_at, status_at) = find_footer(lines)?;
    // The separator before `Ran` is the last line of the body.
    if ran_at == 0 || !is_dash(&lines[ran_at - 1]) {
        return None;
    }
    if lines[ran_at + 1..status_at].iter().any(|l| !l.is_empty()) {
        return None;
    }
    let body_end = ran_at - 1;
    let mut m = Model {
        ran: lines[ran_at].clone(),
        between: lines[ran_at + 1..status_at].to_vec(),
        status: lines[status_at].clone(),
        rest: lines[status_at + 1..].to_vec(),
        start: discover_start(cmd),
        ..Model::default()
    };

    let mut i = 0;
    while i < body_end {
        let line = &lines[i];
        if is_eq(line) {
            // A block: `=`, the header, `-`, then the lines up to the next `=` or the end.
            if i + 2 >= body_end || !is_dash(&lines[i + 2]) {
                return None;
            }
            let header = lines[i + 1].clone();
            if !(header.starts_with("FAIL: ") || header.starts_with("ERROR: ")) {
                return None;
            }
            let mut j = i + 3;
            while j < body_end && !is_eq(&lines[j]) {
                if is_dash(&lines[j]) {
                    return None;
                }
                j += 1;
            }
            m.blocks.push(Block { header, lines: lines[i + 3..j].to_vec() });
            i = j;
        } else {
            // Progress: a separator outside a block is not this shape.
            if is_dash(line) {
                return None;
            }
            m.body.push(line.clone());
            i += 1;
        }
    }

    let (ok, counts) = parse_status(&m.status)?;
    let failures = m.blocks.iter().filter(|b| b.header.starts_with("FAIL: ")).count();
    let errors = m.blocks.iter().filter(|b| b.header.starts_with("ERROR: ")).count();
    if failures != count_of(&counts, "failures") || errors != count_of(&counts, "errors") {
        return None;
    }
    let unexpected = count_of(&counts, "unexpected successes");
    if ok && (failures + errors + unexpected) > 0 {
        return None;
    }
    if !ok && failures + errors + unexpected == 0 {
        return None;
    }
    Some(m)
}

/// The Normal rendering: the output as printed, without the two separator kinds.
pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out: Vec<String> = m.body.clone();
    for b in &m.blocks {
        out.push(b.header.clone());
        out.extend(b.lines.iter().cloned());
    }
    out.push(m.ran.clone());
    out.extend(m.between.iter().cloned());
    out.push(m.status.clone());
    out.extend(m.rest.iter().cloned());
    out
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let mut out = vec![format!("{} | {}", m.ran, m.status)];
    for b in &m.blocks {
        let id = b.header.split_once(": ").map_or(b.header.as_str(), |(_, id)| id);
        let class = id.find(" (").and_then(|at| id[at + 2..].split_once(')').map(|(c, _)| c));
        let loc = test_frame(&b.lines, class, &m.start);
        out.push(match loc {
            Some(loc) => format!("FAIL {id}  {loc}"),
            None => format!("FAIL {id}"),
        });
        if let Some(msg) = exception_line(&b.lines) {
            out.push(format!("  {msg}"));
        }
    }
    out
}

/// `  File "<path>", line N, in <name>`: the path and the line.
fn frame(line: &str) -> Option<(&str, usize)> {
    let rest = line.trim_start().strip_prefix("File \"")?;
    let (path, tail) = rest.split_once('"')?;
    let n = tail.strip_prefix(", line ")?.split(',').next()?.parse().ok()?;
    Some((path, n))
}

/// The last frame of the test's own module file (`test_ut.MeanTests` is `test_ut.py`), else the
/// last frame; shown as `<file>:<line>` with the file relative to the discover start directory.
fn test_frame(lines: &[String], class: Option<&str>, start: &str) -> Option<String> {
    let frames: Vec<(&str, usize)> = lines.iter().filter_map(|l| frame(l)).collect();
    let module_file = class
        .and_then(|c| c.rsplit_once('.'))
        .map(|(module, _)| format!("{}.py", module.replace('.', "/")));
    let own = module_file.as_ref().and_then(|file| {
        frames
            .iter()
            .rev()
            .find(|(p, _)| *p == file || p.ends_with(&format!("/{file}")))
    });
    let (path, line) = *own.or(frames.last())?;
    Some(format!("{}:{line}", display_path(path, start)))
}

/// The path from the discover start directory on: `/tmp/p/tests/a.py` under `tests` is `tests/a.py`.
/// Without a start directory (`.`), the path as printed.
fn display_path(path: &str, start: &str) -> String {
    if start == "." {
        return path.to_string();
    }
    match path.rfind(&format!("/{start}/")) {
        Some(at) => path[at + 1..].to_string(),
        None => path.to_string(),
    }
}

/// The exception line of a traceback: its last line that starts at the left margin with a name
/// (`AssertionError: 3.0 != 4`). Indented frame and source lines, and the diff lines (`- x`), are
/// not it.
fn exception_line(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .rev()
        .find(|l| l.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && !l.starts_with("Traceback"))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    const FAIL: &str = "\
.s.F
======================================================================
FAIL: test_mean (test_ut.MeanTests)
----------------------------------------------------------------------
Traceback (most recent call last):
  File \"/tmp/ptfix/tests/test_ut.py\", line 17, in test_mean
    self.assertEqual(mean([2, 4]), 4)
AssertionError: 3.0 != 4

----------------------------------------------------------------------
Ran 4 tests in 0.001s

FAILED (failures=1, skipped=1)
";

    const PASS: &str = ".s..\n----------------------------------------------------------------------\nRan 4 tests in 0.000s\n\nOK (skipped=1)\n";

    #[test]
    fn matches_python_m_unittest_with_or_without_flags() {
        assert!(Unittest.matches("python3 -m unittest discover -s tests"));
        assert!(Unittest.matches("python -m unittest -v"));
        assert!(Unittest.matches("/usr/bin/python3.8 -m unittest"));
        assert!(!Unittest.matches("python3 -m pytest"));
        assert!(!Unittest.matches("python3 -m unittest_helpers"));
    }

    #[test]
    fn a_failing_run_parses_into_its_block() {
        let m = parse_model("python3 -m unittest discover -s tests", &text_lines(FAIL)).expect("parses");
        assert_eq!(m.blocks.len(), 1);
        assert_eq!(m.blocks[0].header, "FAIL: test_mean (test_ut.MeanTests)");
        assert_eq!(m.body, vec![".s.F".to_string()]);
        assert_eq!(m.status, "FAILED (failures=1, skipped=1)");
        assert_eq!(m.start, "tests");
    }

    #[test]
    fn normal_drops_the_separators_and_nothing_else() {
        let raw = text_lines(FAIL);
        let m = parse_model("python3 -m unittest discover -s tests", &raw).unwrap();
        let normal = normal_lines(&m);
        let expected: Vec<String> = raw.iter().filter(|l| !is_eq(l) && !is_dash(l)).cloned().collect();
        assert_eq!(normal, expected);
    }

    #[test]
    fn ultra_is_the_summary_then_the_failure_location_and_message() {
        let m = parse_model("python3 -m unittest discover -s tests", &text_lines(FAIL)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "Ran 4 tests in 0.001s | FAILED (failures=1, skipped=1)".to_string(),
                "FAIL test_mean (test_ut.MeanTests)  tests/test_ut.py:17".to_string(),
                "  AssertionError: 3.0 != 4".to_string(),
            ]
        );
    }

    #[test]
    fn a_passing_run_is_one_summary_line_in_ultra() {
        let m = parse_model("python3 -m unittest", &text_lines(PASS)).unwrap();
        assert_eq!(ultra_lines(&m), vec!["Ran 4 tests in 0.000s | OK (skipped=1)".to_string()]);
    }

    #[test]
    fn a_count_that_disagrees_with_the_blocks_is_not_parsed() {
        let bad = FAIL.replace("FAILED (failures=1, skipped=1)", "FAILED (failures=2, skipped=1)");
        assert!(parse_model("python3 -m unittest", &text_lines(&bad)).is_none());
    }

    #[test]
    fn a_separator_outside_its_place_is_not_parsed() {
        // A stray 70-dash line in the body: the undo could not place it, so the run is not this shape.
        let bad = PASS.replace(".s..\n", ".s..\n----------------------------------------------------------------------\n");
        assert!(parse_model("python3 -m unittest", &text_lines(&bad)).is_none());
    }

    #[test]
    fn the_last_frame_of_the_test_module_is_the_location() {
        let text = "\
E
======================================================================
ERROR: test_total (test_frames.Totals)
----------------------------------------------------------------------
Traceback (most recent call last):
  File \"/p/tests/test_frames.py\", line 6, in test_total
    check_total([\"1\"], 3)
  File \"/p/tests/helpers.py\", line 2, in check_total
    total = sum_items(items)
ValueError: invalid literal for int() with base 10: 'x'

----------------------------------------------------------------------
Ran 1 test in 0.000s

FAILED (errors=1)
";
        let m = parse_model("python3 -m unittest discover -s tests", &text_lines(text)).unwrap();
        let ultra = ultra_lines(&m);
        assert_eq!(ultra[1], "FAIL test_total (test_frames.Totals)  tests/test_frames.py:6");
        assert_eq!(ultra[2], "  ValueError: invalid literal for int() with base 10: 'x'");
    }

    #[test]
    fn a_diff_message_keeps_the_exception_line_not_the_diff() {
        let lines = vec![
            "Traceback (most recent call last):".to_string(),
            "AssertionError: 'a\\nb' != 'a\\nc'".to_string(),
            "  a".to_string(),
            "- b".to_string(),
            "+ c".to_string(),
        ];
        assert_eq!(exception_line(&lines).as_deref(), Some("AssertionError: 'a\\nb' != 'a\\nc'"));
    }
}
