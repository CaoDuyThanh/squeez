//! `go test`, text and `-json` output (`docs/command-formats.md` section 2.1).
//!
//! The parser reads packages. A package's output runs up to its result line
//! (`ok  \tpkg\t0.004s`, `FAIL\tpkg\t0.012s`, `?   \tpkg\t[no test files]`,
//! `FAIL\tpkg [build failed]`). Inside a package, `=== RUN` lines and
//! `--- PASS|FAIL|SKIP: Name (T)` lines name the tests. An indented line belongs
//! to the nearest test marker one level up (four spaces per level); an
//! unindented line (a panic, a trace, a build error) belongs to the most recent
//! marker, and to the package when there is none. `-json` output is turned back
//! into the text its `output` events carry, and read the same way.
//!
//! Normal: `ok: N packages | fail: M` (`1 package` for one), then the packages in output order. A
//! package that passed with no output is one line `ok <pkg> <time>` with its test
//! names under it, and `? <pkg> [no test files]` is one line. Every other package
//! is verbatim: its whole block, result line last.
//!
//! Ultra: the summary line, then per failing test `FAIL <pkg>.<Test>  file_test.go:N`
//! and its message (the assertion text, or the panic text), at most eight lines.
//! A failed package without a failing test (a build failure, a panic outside a
//! test) is `FAIL <pkg>` with its first note lines.
//!
//! Test names are indented under their package in Normal; the `=== RUN`,
//! `=== PAUSE` and `=== CONT` lines are not facts (they are the order of the
//! run) and are not kept in the compact form.

use super::columns::{counted, is_seconds};
use super::columns::more_counted;
use super::generic::{ULTRA_MESSAGE_LINES};
use super::columns::is_digits;
use super::paths::{base_name};
use std::collections::BTreeMap;

use crate::json_util::{self, JsonValue};
use crate::rewrite::{Facts, Rewriter};


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Fail,
    NoTests,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TStatus {
    Pass,
    Fail,
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// As printed: `TestAdd`, `TestTable/case_2`.
    pub name: String,
    pub status: TStatus,
    /// As printed, e.g. `0.00s`.
    pub time: String,
    /// Indentation of the marker line, in levels of four spaces.
    pub depth: usize,
    /// The output lines owned by this test, verbatim.
    pub output: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The import path.
    pub name: String,
    pub verdict: Verdict,
    /// The result line's text after the name: `0.004s`, `[no test files]`,
    /// `[build failed]`.
    pub tail: String,
    /// Every line of the package block, the result line last, verbatim.
    pub lines: Vec<String>,
    pub tests: Vec<Test>,
    /// Lines that belong to no test: build output, `testing: warning` lines,
    /// panics outside a test.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    pub packages: Vec<Package>,
}

pub struct GoTest;

impl Rewriter for GoTest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "go_test"
    }

    /// `go test ...`: the first word that is not a launcher is `go`, the next
    /// `test`. `grep go test` is not this family.
    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        matches!(
            (words.next(), words.next()),
            (Some(go), Some("test")) if go == "go" || go.ends_with("/go")
        )
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        model_of_raw(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let model = if is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            model_of_raw(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

// ── Lines ────────────────────────────────────────────────────────────────────

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// `ok  \tpkg\t0.004s`, `FAIL\tpkg\t0.012s`, `?   \tpkg\t[no test files]`, and
/// the build failure form `FAIL\tpkg [build failed]`.
fn result_line(l: &str) -> Option<(Verdict, String, String)> {
    let (verdict, rest) = if let Some(r) = l.strip_prefix("ok  \t") {
        (Verdict::Ok, r)
    } else if let Some(r) = l.strip_prefix("FAIL\t") {
        (Verdict::Fail, r)
    } else if let Some(r) = l.strip_prefix("?   \t") {
        (Verdict::NoTests, r)
    } else {
        return None;
    };
    let (name, tail) = match rest.split_once('\t') {
        Some(parts) => parts,
        None => rest.split_once(' ')?,
    };
    if name.is_empty() || tail.is_empty() {
        return None;
    }
    Some((verdict, name.to_string(), tail.to_string()))
}

/// `--- FAIL: TestAdd (0.00s)`
fn test_header(t: &str) -> Option<(TStatus, String, String)> {
    let rest = t.strip_prefix("--- ")?;
    let (word, rest) = rest.split_once(": ")?;
    let status = match word {
        "PASS" => TStatus::Pass,
        "FAIL" => TStatus::Fail,
        "SKIP" => TStatus::Skip,
        _ => return None,
    };
    let (name, time_part) = rest.split_once(' ')?;
    let time = time_part.strip_prefix('(')?.strip_suffix(')')?;
    if !is_seconds(time) {
        return None;
    }
    Some((status, name.to_string(), time.to_string()))
}

/// `=== RUN   TestAdd`
fn run_marker(t: &str) -> Option<String> {
    let name = t.strip_prefix("=== RUN")?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// `file_test.go:12: message` (test output, indented).
fn assertion_location(line: &str) -> Option<(String, String)> {
    let t = line.trim_start();
    let (file, rest) = t.split_once(':')?;
    if !file.ends_with(".go") || file.contains(' ') {
        return None;
    }
    let (num, msg) = rest.split_once(':')?;
    if !is_digits(num) {
        return None;
    }
    Some((format!("{file}:{num}"), msg.trim().to_string()))
}

/// `\t/home/u/m/mathx/panic_test.go:9 +0x34`: the first frame outside the Go
/// toolchain, as `panic_test.go:9`.
fn project_frame(t: &str) -> Option<String> {
    let path = t.split(' ').next()?;
    if path.starts_with("/usr/local/go") || path.contains("/go/src/") || path.contains("/go/pkg/") {
        return None;
    }
    let (file, line) = path.rsplit_once(':')?;
    if !file.ends_with(".go") || !is_digits(line) {
        return None;
    }
    let base = base_name(file);
    Some(format!("{base}:{line}"))
}

// ── Parsing (text) ───────────────────────────────────────────────────────────

/// A test under construction: a `=== RUN` line waits for its header.
struct Node {
    test: Test,
    resolved: bool,
}

/// The nearest marker for an output line: an indented line goes to the marker
/// one level up when there is one, anything else to the most recent marker.
fn owner_of(nodes: &[Node], line: &str) -> Option<usize> {
    let ind = indent(line);
    if ind >= 4 {
        let want = ind / 4 - 1;
        if let Some(n) = nodes.iter().rposition(|n| n.test.depth == want) {
            return Some(n);
        }
    }
    nodes.len().checked_sub(1)
}

fn package_of(name: String, verdict: Verdict, tail: String, block: &[String]) -> Option<Package> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for l in &block[..block.len() - 1] {
        let t = l.trim();
        if t.is_empty() || t == "PASS" || t == "FAIL" {
            // A bare verdict line before the result line says nothing the
            // result line does not.
            continue;
        }
        if t.starts_with("=== PAUSE") || t.starts_with("=== CONT") {
            continue;
        }
        let depth = indent(l) / 4;
        if let Some(name) = run_marker(t) {
            nodes.push(Node {
                test: Test { name, status: TStatus::Pass, time: String::new(), depth, output: Vec::new() },
                resolved: false,
            });
            continue;
        }
        if let Some((status, name, time)) = test_header(t) {
            match nodes.iter_mut().rev().find(|n| !n.resolved && n.test.name == name) {
                Some(n) => {
                    n.resolved = true;
                    n.test.status = status;
                    n.test.time = time;
                }
                None => nodes.push(Node {
                    test: Test { name, status, time, depth, output: Vec::new() },
                    resolved: true,
                }),
            }
            continue;
        }
        match owner_of(&nodes, l) {
            Some(n) => nodes[n].test.output.push(l.clone()),
            None => notes.push(l.clone()),
        }
    }
    if nodes.iter().any(|n| !n.resolved) {
        return None;
    }
    Some(Package {
        name,
        verdict,
        tail,
        lines: block.to_vec(),
        tests: nodes.into_iter().map(|n| n.test).collect(),
        notes,
    })
}

/// Text output: every package block ends with its result line. Anything after
/// the last result line that is not blank is not understood.
pub fn parse_text(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut block: Vec<String> = Vec::new();
    for l in lines {
        block.push(l.clone());
        if let Some((verdict, name, tail)) = result_line(l) {
            m.packages.push(package_of(name, verdict, tail, &block)?);
            block.clear();
        }
    }
    if block.iter().any(|l| !l.trim().is_empty()) || m.packages.is_empty() {
        return None;
    }
    Some(m)
}

/// `-json` output: the `output` events of each package, in order, are the text
/// of that package. Returns `None` on an event this family does not know.
fn json_to_text(lines: &[String]) -> Option<Vec<String>> {
    let mut order: Vec<String> = Vec::new();
    let mut text: BTreeMap<String, String> = BTreeMap::new();
    for l in lines {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        let v: JsonValue = json_util::parse_value(t)?;
        let action = v.get("Action")?.as_str()?;
        let package = v.get("Package").and_then(JsonValue::as_str);
        match action {
            "output" => {
                let package = package?;
                let out = v.get("Output")?.as_str()?;
                if !text.contains_key(package) {
                    order.push(package.to_string());
                }
                text.entry(package.to_string()).or_default().push_str(out);
            }
            "run" | "pause" | "cont" | "pass" | "fail" | "skip" | "start" | "bench" => {}
            _ => return None,
        }
    }
    let mut out = Vec::new();
    for package in order {
        let mut body = text.remove(&package).unwrap_or_default();
        if body.ends_with('\n') {
            body.pop();
        }
        out.extend(body.split('\n').map(str::to_string));
    }
    Some(out)
}

fn model_of_raw(lines: &[String]) -> Option<Model> {
    let first = lines.iter().find(|l| !l.trim().is_empty())?;
    if first.trim_start().starts_with('{') {
        let text = json_to_text(lines)?;
        parse_text(&text)
    } else {
        parse_text(lines)
    }
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn verdict_count(m: &Model, v: Verdict) -> usize {
    m.packages.iter().filter(|p| p.verdict == v).count()
}

fn summary_line(m: &Model) -> String {
    let mut s = format!(
        "ok: {} | fail: {}",
        counted(verdict_count(m, Verdict::Ok), "package", "packages"),
        verdict_count(m, Verdict::Fail)
    );
    let no_tests = verdict_count(m, Verdict::NoTests);
    if no_tests > 0 {
        s.push_str(&format!(" | no test files: {no_tests}"));
    }
    s
}

/// A passing package with no output and no notes is one line and its names.
fn is_compact(p: &Package) -> bool {
    p.verdict != Verdict::Fail && p.notes.is_empty() && p.tests.iter().all(|t| t.output.is_empty())
}

fn verdict_word(v: Verdict) -> &'static str {
    match v {
        Verdict::Ok => "ok",
        Verdict::Fail => "FAIL",
        Verdict::NoTests => "?",
    }
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = vec![summary_line(m)];
    for p in &m.packages {
        if !is_compact(p) {
            out.extend(p.lines.iter().cloned());
            continue;
        }
        match p.verdict {
            Verdict::Ok => out.push(format!("ok {} {}", p.name, p.tail)),
            _ => out.push(format!("? {} {}", p.name, p.tail)),
        }
        let mut tests: Vec<&Test> = p.tests.iter().collect();
        tests.sort_by(|a, b| a.name.cmp(&b.name));
        for t in tests {
            match t.status {
                TStatus::Skip => out.push(format!("  {} {} SKIP", t.name, t.time)),
                _ => out.push(format!("  {} {}", t.name, t.time)),
            }
        }
    }
    out
}

/// The assertion location and message of a failed test. The location is the
/// first assertion line, else the first project frame of its trace. The
/// message is the text of its non-trace lines, up to the `goroutine` line.
fn test_message(t: &Test) -> (Option<String>, Vec<String>) {
    let mut assert_loc: Option<String> = None;
    let mut frame_loc: Option<String> = None;
    let mut msg: Vec<String> = Vec::new();
    let mut in_trace = false;
    for line in &t.output {
        let trimmed = line.trim();
        if line.starts_with("goroutine ") {
            in_trace = true;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            if trimmed.starts_with("panic:") {
                if !in_trace {
                    msg.push(trimmed.to_string());
                }
            } else if frame_loc.is_none() {
                frame_loc = project_frame(trimmed);
            }
            continue;
        }
        if in_trace {
            continue;
        }
        if indent(line) >= 4 {
            if let Some((loc, rest)) = assertion_location(line) {
                if assert_loc.is_none() {
                    assert_loc = Some(loc);
                }
                if !rest.is_empty() {
                    msg.push(rest);
                }
                continue;
            }
        }
        msg.push(trimmed.to_string());
    }
    (assert_loc.or(frame_loc), msg)
}

/// A failed test is reported by its own output, not by its failed subtests:
/// a parent with no output of its own is implied by them.
fn is_reported(p: &Package, t: &Test) -> bool {
    if t.status != TStatus::Fail {
        return false;
    }
    let prefix = format!("{}/", t.name);
    let parent_only = t.output.iter().all(|l| l.trim().is_empty())
        && p.tests.iter().any(|u| u.status == TStatus::Fail && u.name.starts_with(&prefix));
    !parent_only
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let mut out = vec![summary_line(m)];
    for p in m.packages.iter().filter(|p| p.verdict == Verdict::Fail) {
        let mut reported = false;
        for t in p.tests.iter().filter(|t| is_reported(p, t)) {
            reported = true;
            let (loc, msg) = test_message(t);
            out.push(match loc {
                Some(loc) => format!("FAIL {}.{}  {loc}", p.name, t.name),
                None => format!("FAIL {}.{}", p.name, t.name),
            });
            for line in msg.iter().take(ULTRA_MESSAGE_LINES) {
                out.push(format!("  {line}"));
            }
            if msg.len() > ULTRA_MESSAGE_LINES {
                out.push(format!("  {}", more_counted(msg.len() - ULTRA_MESSAGE_LINES, "line", "lines")));
            }
        }
        if !reported {
            out.push(if p.tail.starts_with('[') {
                format!("FAIL {} {}", p.name, p.tail)
            } else {
                format!("FAIL {}", p.name)
            });
            let notes: Vec<&str> = p
                .notes
                .iter()
                .map(|l| l.trim())
                .filter(|t| !t.is_empty() && !t.starts_with("# "))
                .collect();
            for line in notes.iter().take(ULTRA_MESSAGE_LINES) {
                out.push(format!("  {line}"));
            }
            if notes.len() > ULTRA_MESSAGE_LINES {
                out.push(format!("  {}", more_counted(notes.len() - ULTRA_MESSAGE_LINES, "line", "lines")));
            }
        }
    }
    out
}

// ── Facts and the decoder ────────────────────────────────────────────────────

fn status_word(s: TStatus) -> &'static str {
    match s {
        TStatus::Pass => "pass",
        TStatus::Fail => "fail",
        TStatus::Skip => "skip",
    }
}

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    for p in &m.packages {
        f.insert(format!("pkg:{}|{}|{}", p.name, verdict_word(p.verdict), p.tail));
        for n in &p.notes {
            let t = n.trim();
            if !t.is_empty() {
                f.insert(format!("note:{}|{t}", p.name));
            }
        }
        for t in &p.tests {
            f.insert(format!("test:{}|{}|{}|{}", p.name, status_word(t.status), t.name, t.time));
            for o in &t.output {
                let o = o.trim();
                if !o.is_empty() {
                    f.insert(format!("out:{}|{}|{o}", p.name, t.name));
                }
            }
        }
    }
    f
}

/// A Normal rendering starts with `ok: N packages | fail: M` (`N package` for one, T-301 #11);
/// raw `go test` output has no such line.
fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| l.starts_with("ok: ") && l.contains(" | fail: "))
}

/// `ok <pkg> <time>` or `? <pkg> [no test files]`: the compact package lines.
/// The raw forms have a tab after the verb, so they never match here.
fn compact_package(l: &str) -> Option<Package> {
    let (verdict, rest) = if let Some(r) = l.strip_prefix("ok ") {
        (Verdict::Ok, r)
    } else if let Some(r) = l.strip_prefix("? ") {
        (Verdict::NoTests, r)
    } else {
        return None;
    };
    if rest.starts_with(' ') || rest.starts_with('\t') {
        return None;
    }
    let (name, tail) = rest.split_once(' ')?;
    Some(Package {
        name: name.to_string(),
        verdict,
        tail: tail.to_string(),
        lines: Vec::new(),
        tests: Vec::new(),
        notes: Vec::new(),
    })
}

/// `  TestAdd 0.00s` or `  TestAdd 0.00s SKIP`: one test under a compact package.
fn compact_test(l: &str) -> Option<Test> {
    let mut parts = l.split_whitespace();
    let name = parts.next()?.to_string();
    let time = parts.next()?.to_string();
    let status = match parts.next() {
        None => TStatus::Pass,
        Some("SKIP") => TStatus::Skip,
        Some(_) => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(Test { name, status, time, depth: 0, output: Vec::new() })
}

/// Rebuild the model from this family's Normal rendering: compact packages
/// and raw package blocks, in order.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    if !lines.first()?.starts_with("ok: ") {
        return None;
    }
    let mut compact_open = false;
    let mut pending: Vec<String> = Vec::new();
    for l in &lines[1..] {
        if pending.is_empty() {
            if l.trim().is_empty() {
                continue;
            }
            if compact_open && l.starts_with("  ") && !l.starts_with("   ") {
                m.packages.last_mut()?.tests.push(compact_test(l)?);
                continue;
            }
            if let Some(p) = compact_package(l) {
                m.packages.push(p);
                compact_open = true;
                continue;
            }
            compact_open = false;
        }
        pending.push(l.clone());
        if let Some((verdict, name, tail)) = result_line(l) {
            m.packages.push(package_of(name, verdict, tail, &pending)?);
            pending.clear();
        }
    }
    if pending.iter().any(|l| !l.trim().is_empty()) {
        return None;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const MIXED: &str = "--- FAIL: TestAdd (0.00s)
    add_test.go:12: expected 4, got 5
--- FAIL: TestTable (0.00s)
    --- FAIL: TestTable/case_2 (0.00s)
        table_test.go:20: want 3 got 4
FAIL
FAIL\texample.com/m/mathx\t0.015s
ok  \texample.com/m/strx\t0.004s
?   \texample.com/m/empty\t[no test files]
";

    /// `go test` prints a package's time in seconds however long it ran (`%.3fs`), so a package over
    /// a minute is still a time. Hand-built: go is not installed here, so the row is `*_synthetic`.
    #[test]
    fn a_package_over_a_minute_is_a_time_in_seconds() {
        let m = parse_text(&text_lines("ok  \texample.com/m/slow\t61.234s\n")).expect("a package over a minute parses");
        assert_eq!(m.packages.len(), 1);
    }

    #[test]
    fn parses_packages_tests_and_owned_output() {
        let m = parse_text(&text_lines(MIXED)).unwrap();
        assert_eq!(m.packages.len(), 3);
        let mathx = &m.packages[0];
        assert_eq!(mathx.verdict, Verdict::Fail);
        assert_eq!(mathx.tests.len(), 3);
        assert_eq!(mathx.tests[0].output, vec!["    add_test.go:12: expected 4, got 5".to_string()]);
        assert_eq!(mathx.tests[2].name, "TestTable/case_2");
        assert_eq!(mathx.tests[2].output, vec!["        table_test.go:20: want 3 got 4".to_string()]);
        assert!(mathx.notes.is_empty(), "the bare FAIL line is implied by the result line");
    }

    #[test]
    fn ultra_names_the_failing_test_and_skips_the_implied_parent() {
        let m = parse_text(&text_lines(MIXED)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "ok: 1 package | fail: 1 | no test files: 1".to_string(),
                "FAIL example.com/m/mathx.TestAdd  add_test.go:12".to_string(),
                "  expected 4, got 5".to_string(),
                "FAIL example.com/m/mathx.TestTable/case_2  table_test.go:20".to_string(),
                "  want 3 got 4".to_string(),
            ]
        );
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_text(&text_lines(MIXED)).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_trailing_line_after_the_last_result_is_not_parsed() {
        assert!(parse_text(&text_lines(&format!("{MIXED}exit status 3\n"))).is_none());
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_text(&text_lines("hello\nworld\n")).is_none());
        assert!(model_of_raw(&text_lines("{\"Action\":\"banana\",\"Package\":\"p\"}")).is_none());
    }

    #[test]
    fn project_frames_skip_the_toolchain() {
        assert_eq!(project_frame("/usr/local/go/src/testing/testing.go:1631 +0x24a"), None);
        assert_eq!(
            project_frame("/home/u/m/mathx/panic_test.go:9 +0x34"),
            Some("panic_test.go:9".to_string())
        );
    }

    #[test]
    fn matches_go_test_but_not_grep() {
        assert!(GoTest.matches("go test ./..."));
        assert!(GoTest.matches("go test -v -run TestAdd ./pkg"));
        assert!(GoTest.matches("env CGO_ENABLED=0 go test ./..."));
        assert!(!GoTest.matches("grep go test log.txt"));
        assert!(!GoTest.matches("go build ./..."));
        assert!(!GoTest.matches("cargo test"));
    }
}
