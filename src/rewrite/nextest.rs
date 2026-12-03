//! `cargo nextest run`, text output (`docs/command-formats.md` section 2.1).
//!
//! The spec puts nextest on the cargo test layout. Real nextest output is not
//! libtest's: every finished test is one line (`PASS [   0.004s] (1/10) nt tests::x`),
//! the captured stdout and stderr of a failing test sit in `stdout ───` and
//! `stderr ───` sections under its line, the totals are on a
//! `Summary [   0.005s] N tests run: ...` line, and the failures are listed again
//! after it. This family reads that layout. Anything else makes `parse` return
//! `None`, and the generic renderer takes over.
//!
//! Normal: the cargo build lines verbatim, the run header, the summary line, the
//! passing names grouped by binary and module with their times, the failing names
//! the same way, the cancellation notes, the footer, then every captured-output
//! block verbatim. Ultra: the summary line, then per failure
//! `FAIL <binary> <test>  <file:line:col>` and its message (at most eight lines),
//! then the footer lines that give the cause. Passing names, build lines and
//! captured stdout are dropped.
//!
//! The progress index `(i/N)` is not a fact (it is the completion order), so it
//! is not in the oracle; the block header keeps it verbatim in Normal.

use super::columns::is_elapsed;
use super::columns::more_counted;
use super::generic::{ULTRA_MESSAGE_LINES};
use std::collections::BTreeMap;

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const RUN_ID_PREFIX: &str = "Nextest run ID ";
const CANCEL_PREFIX: &str = "Cancelling due to test failure";
/// The last line of every failed run; Ultra drops it (the failures say it).
const TEST_RUN_FAILED: &str = "error: test run failed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub status: Status,
    /// The binary id as printed: `nt` (the lib), `nt::it` (`tests/it.rs`).
    pub binary: String,
    /// The test path as printed, e.g. `tests::add_0_0_1`.
    pub name: String,
    /// As printed, e.g. `0.004s`.
    pub time: String,
    /// The status line as printed (trimmed), progress index included.
    pub line: String,
    /// The captured output sections of the test, verbatim, blank edges trimmed.
    pub output: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    /// Cancelled and ignored tests: nextest counts them, it does not list them.
    pub skipped: usize,
    /// As printed, e.g. `0.005s`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Cargo build output before the run header, verbatim (warnings included).
    pub notes: Vec<String>,
    /// `Nextest run ID ...` and `Starting ...`.
    pub header: Vec<String>,
    /// Finished tests, in completion order.
    pub entries: Vec<Entry>,
    /// `Cancelling due to test failure ...` lines, verbatim.
    pub cancels: Vec<String>,
    pub summary: Summary,
    /// Lines after the summary (the relisted failures are not kept): the cause
    /// of a failed run, for example `error: no tests to run`.
    pub footer: Vec<String>,
}

pub struct Nextest;

impl Rewriter for Nextest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "nextest"
    }

    /// `cargo nextest run` (or bare `cargo nextest`), with an optional
    /// `+toolchain`. The first word that is not a launcher must be `cargo`;
    /// `cargo test` is not this family.
    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        let Some(first) = words.next() else {
            return false;
        };
        if !(first == "cargo" || first.ends_with("/cargo")) {
            return false;
        }
        let mut rest = words.filter(|w| !w.starts_with('+'));
        if rest.next() != Some("nextest") {
            return false;
        }
        match rest.next() {
            None => true,
            Some(w) => w == "run",
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_model(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let model = if is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

// ── Lines ────────────────────────────────────────────────────────────────────

/// A line of box-drawing rules only: nextest's separators.
fn is_rule(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c == '─')
}

/// `stdout ───` / `stderr ───`: a captured-output section header.
fn is_section_header(t: &str) -> bool {
    (t.starts_with("stdout ") || t.starts_with("stderr ")) && t.ends_with('─')
}

/// `PASS [   0.004s] ( 1/10) nt tests::add_1_2_3`, with or without the index.
fn status_line(line: &str) -> Option<Entry> {
    let t = line.trim();
    let (status, rest) = if let Some(r) = t.strip_prefix("PASS ") {
        (Status::Pass, r)
    } else if let Some(r) = t.strip_prefix("FAIL ") {
        (Status::Fail, r)
    } else {
        return None;
    };
    let rest = rest.trim_start().strip_prefix('[')?;
    let (time_inner, rest) = rest.split_once(']')?;
    let time = time_inner.trim();
    if !is_elapsed(time) {
        return None;
    }
    let mut rest = rest.trim_start();
    if rest.starts_with('(') {
        let (_, after) = rest.split_once(')')?;
        rest = after.trim_start();
    }
    let (binary, name) = rest.split_once(' ')?;
    let name = name.trim();
    if binary.is_empty() || name.is_empty() || name.contains(' ') {
        return None;
    }
    Some(Entry {
        status,
        binary: binary.to_string(),
        name: name.to_string(),
        time: time.to_string(),
        line: t.to_string(),
        output: Vec::new(),
    })
}

/// `Summary [   0.005s] 6 tests run: 5 passed, 1 failed, 5 skipped`.
fn summary(t: &str) -> Option<Summary> {
    let rest = t.strip_prefix("Summary [")?;
    let (time_inner, rest) = rest.split_once(']')?;
    let time = time_inner.trim();
    if !is_elapsed(time) {
        return None;
    }
    let (count, words) = rest.trim_start().split_once(" run: ")?;
    let (n_run, noun) = count.split_once(' ')?;
    let n_run: usize = n_run.parse().ok()?;
    if noun != "tests" && noun != "test" {
        return None;
    }
    let mut s = Summary { time: time.to_string(), ..Summary::default() };
    for part in words.split(", ") {
        let (n, word) = part.split_once(' ')?;
        let n: usize = n.parse().ok()?;
        match word {
            "passed" => s.passed = n,
            "failed" => s.failed = n,
            "skipped" => s.skipped = n,
            _ => return None,
        }
    }
    // Skipped tests are not run; every other test is either passed or failed.
    if n_run != s.passed + s.failed {
        return None;
    }
    Some(s)
}

// ── Parsing (nextest's own output) ───────────────────────────────────────────

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    // Build output: everything before the run header.
    while i < lines.len() && !lines[i].trim_start().starts_with(RUN_ID_PREFIX) {
        let t = lines[i].trim();
        if !t.is_empty() && !is_rule(t) {
            m.notes.push(lines[i].clone());
        }
        i += 1;
    }
    if i == lines.len() {
        return None;
    }
    m.header.push(lines[i].trim().to_string());
    i += 1;
    let starting = lines.get(i)?.trim();
    if !starting.starts_with("Starting ") {
        return None;
    }
    m.header.push(starting.to_string());
    i += 1;

    // Body: status lines, their captured output, cancellation notes.
    let mut block: Option<usize> = None;
    let mut found: Option<Summary> = None;
    while i < lines.len() {
        let l = &lines[i];
        let t = l.trim();
        i += 1;
        if t.is_empty() {
            if let Some(b) = block {
                m.entries[b].output.push(String::new());
            }
            continue;
        }
        if is_rule(t) {
            block = None;
            continue;
        }
        if t.starts_with("Summary [") {
            found = Some(summary(t)?);
            break;
        }
        if let Some(e) = status_line(l) {
            m.entries.push(e);
            block = Some(m.entries.len() - 1);
            continue;
        }
        if t.starts_with(CANCEL_PREFIX) {
            m.cancels.push(t.to_string());
            block = None;
            continue;
        }
        match block {
            Some(b) => m.entries[b].output.push(l.clone()),
            None => return None,
        }
    }
    m.summary = found?;
    for e in &mut m.entries {
        trim_blank_edges(&mut e.output);
    }

    // After the summary: the relisted failures, then the footer.
    let mut relisted: Vec<(String, String)> = Vec::new();
    while i < lines.len() {
        let l = &lines[i];
        i += 1;
        let t = l.trim();
        if t.is_empty() || is_rule(t) {
            continue;
        }
        if let Some(e) = status_line(l) {
            relisted.push((e.binary, e.name));
            continue;
        }
        m.footer.push(t.to_string());
    }
    let mut failed: Vec<(String, String)> = m
        .entries
        .iter()
        .filter(|e| e.status == Status::Fail)
        .map(|e| (e.binary.clone(), e.name.clone()))
        .collect();
    failed.sort();
    relisted.sort();
    if relisted != failed {
        return None;
    }
    check_counts(&m)?;
    Some(m)
}

fn trim_blank_edges(lines: &mut Vec<String>) {
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
}

/// The summary's counts must match the status lines.
fn check_counts(m: &Model) -> Option<()> {
    let count = |s: Status| m.entries.iter().filter(|e| e.status == s).count();
    if m.summary.passed != count(Status::Pass) || m.summary.failed != count(Status::Fail) {
        return None;
    }
    Some(())
}

/// Cargo warnings in the build output: `warning: ...` diagnostics, not the
/// `warning: ... generated N warnings` summaries.
fn warning_count(notes: &[String]) -> usize {
    notes
        .iter()
        .map(|l| l.trim_start())
        .filter(|t| t.starts_with("warning: ") && !t.contains(" generated "))
        .count()
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn summary_line(m: &Model) -> String {
    let s = &m.summary;
    let mut parts = vec![format!("ok: {}", s.passed), format!("fail: {}", s.failed)];
    if s.skipped > 0 {
        parts.push(format!("skipped: {}", s.skipped));
    }
    let warnings = warning_count(&m.notes);
    if warnings > 0 {
        parts.push(format!("warnings: {warnings}"));
    }
    parts.push(s.time.clone());
    parts.join(" | ")
}

/// Passing or failing names, grouped by `binary module` (or the binary alone
/// for a name with no `::`), each leaf with its time.
fn push_group(out: &mut Vec<String>, word: &str, m: &Model, status: Status) {
    let mut entries: Vec<&Entry> = m.entries.iter().filter(|e| e.status == status).collect();
    if entries.is_empty() {
        return;
    }
    entries.sort_by(|a, b| (&a.binary, &a.name).cmp(&(&b.binary, &b.name)));
    out.push(format!("{word}: {}", entries.len()));
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in entries {
        let (heading, leaf) = match e.name.rsplit_once("::") {
            Some((module, leaf)) => (format!("{} {module}", e.binary), leaf),
            None => (e.binary.clone(), e.name.as_str()),
        };
        groups.entry(heading).or_default().push(format!("  {leaf} {}", e.time));
    }
    for (heading, leaves) in groups {
        out.push(heading);
        out.extend(leaves);
    }
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out: Vec<String> = m.notes.clone();
    out.extend(m.header.iter().cloned());
    out.push(summary_line(m));
    push_group(&mut out, "ok", m, Status::Pass);
    push_group(&mut out, "failed", m, Status::Fail);
    out.extend(m.cancels.iter().cloned());
    out.extend(m.footer.iter().cloned());
    for e in &m.entries {
        if !e.output.is_empty() {
            out.push(e.line.clone());
            out.extend(e.output.iter().cloned());
        }
    }
    out
}

/// The panic location and message of a failed test, from its captured output.
/// With no panic line, the message is the stderr section, and there is no
/// location.
fn failure_message(e: &Entry) -> (Option<String>, Vec<String>) {
    let (loc, body): (Option<String>, &[String]) = match e.output.iter().position(|l| l.contains("panicked at ")) {
        Some(i) => {
            let at = e.output[i].split_once("panicked at ").map(|(_, rest)| rest);
            let loc = at.map(|rest| rest.trim().trim_end_matches(':').to_string());
            (loc, &e.output[i + 1..])
        }
        None => match e.output.iter().position(|l| l.trim().starts_with("stderr ")) {
            Some(i) => (None, &e.output[i + 1..]),
            None => (None, &[]),
        },
    };
    let mut lines = body
        .iter()
        .map(|l| l.trim())
        .take_while(|t| !is_section_header(t))
        .filter(|t| !t.is_empty() && !t.starts_with("note: run with"));
    let mut msg: Vec<String> = Vec::new();
    while let Some(line) = lines.next() {
        if line.starts_with("left: ") {
            if let Some(next) = lines.clone().next().filter(|n| n.starts_with("right: ")) {
                msg.push(format!("{line} | {next}"));
                lines.next();
                continue;
            }
        }
        msg.push(line.to_string());
    }
    (loc, msg)
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let mut out = vec![summary_line(m)];
    let mut failed: Vec<&Entry> = m.entries.iter().filter(|e| e.status == Status::Fail).collect();
    failed.sort_by(|a, b| (&a.binary, &a.name).cmp(&(&b.binary, &b.name)));
    for e in failed {
        let (loc, msg) = failure_message(e);
        out.push(match loc {
            Some(loc) => format!("FAIL {} {}  {loc}", e.binary, e.name),
            None => format!("FAIL {} {}", e.binary, e.name),
        });
        for line in msg.iter().take(ULTRA_MESSAGE_LINES) {
            out.push(format!("  {line}"));
        }
        if msg.len() > ULTRA_MESSAGE_LINES {
            out.push(format!("  {}", more_counted(msg.len() - ULTRA_MESSAGE_LINES, "line", "lines")));
        }
    }
    out.extend(m.footer.iter().filter(|l| l.as_str() != TEST_RUN_FAILED).cloned());
    out
}

// ── Facts and the decoder ────────────────────────────────────────────────────

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    for l in &m.notes {
        f.insert(format!("note:{}", l.trim()));
    }
    for h in &m.header {
        f.insert(format!("header:{h}"));
    }
    for e in &m.entries {
        let status = match e.status {
            Status::Pass => "pass",
            Status::Fail => "fail",
        };
        f.insert(format!("entry:{status}|{}|{}|{}", e.binary, e.name, e.time));
        for l in &e.output {
            let t = l.trim();
            if !t.is_empty() {
                f.insert(format!("out:{} {}|{t}", e.binary, e.name));
            }
        }
    }
    let s = &m.summary;
    f.insert(format!(
        "summary:passed={}|failed={}|skipped={}|time={}",
        s.passed, s.failed, s.skipped, s.time
    ));
    for c in &m.cancels {
        f.insert(format!("cancel:{c}"));
    }
    for l in &m.footer {
        f.insert(format!("footer:{l}"));
    }
    f
}

/// A Normal rendering has a summary line (`ok: N | fail: M | ... | T`); raw
/// nextest output has none.
fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| l.starts_with("ok: ") && l.contains(" | fail: "))
}

/// `ok: 4 | fail: 2 | skipped: 1 | warnings: 1 | 0.005s`
fn parse_normal_summary(t: &str) -> Option<Summary> {
    let parts: Vec<&str> = t.split(" | ").collect();
    let (time, rest) = parts.split_last()?;
    if !is_elapsed(time) {
        return None;
    }
    let mut s = Summary { time: time.to_string(), ..Summary::default() };
    for part in rest {
        let (key, value) = part.split_once(": ")?;
        let n: usize = value.parse().ok()?;
        match key {
            "ok" => s.passed = n,
            "fail" => s.failed = n,
            "skipped" => s.skipped = n,
            "warnings" => {}
            _ => return None,
        }
    }
    Some(s)
}

/// `ok: 4` or `failed: 2` at the start of a line: a group heading.
fn group_heading(l: &str) -> Option<Status> {
    let (word, n) = l.split_once(": ")?;
    n.parse::<usize>().ok()?;
    match word {
        "ok" => Some(Status::Pass),
        "failed" => Some(Status::Fail),
        _ => None,
    }
}

/// Rebuild the model from this family's Normal rendering. Every line the
/// renderer writes is read back; anything else is `None`.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    while i < lines.len() && !lines[i].trim_start().starts_with(RUN_ID_PREFIX) {
        if !lines[i].trim().is_empty() {
            m.notes.push(lines[i].clone());
        }
        i += 1;
    }
    m.header.push(lines.get(i)?.trim().to_string());
    i += 1;
    let starting = lines.get(i)?.trim();
    if !starting.starts_with("Starting ") {
        return None;
    }
    m.header.push(starting.to_string());
    i += 1;
    m.summary = parse_normal_summary(lines.get(i)?.trim())?;
    i += 1;

    // Layout after the summary: group headings with their leaves, the cancel
    // notes, the footer, then the captured-output blocks (each opened by its
    // status line, which names an entry of the groups).
    let is_leaf = |s: &str| s.starts_with("  ") && !s.starts_with("   ");
    let mut group: Option<Status> = None;
    let mut heading: (String, Option<String>) = (String::new(), None);
    let mut block: Option<usize> = None;
    let mut block_seen = false;
    let mut footer_seen = false;
    let mut used: Vec<bool> = Vec::new();
    while i < lines.len() {
        let l = &lines[i];
        let t = l.trim();
        let next_is_leaf = lines.get(i + 1).is_some_and(|n| is_leaf(n));
        i += 1;
        if let Some(e) = status_line(l) {
            used.resize(m.entries.len(), false);
            let j = (0..m.entries.len()).find(|&j| {
                !used[j]
                    && m.entries[j].status == e.status
                    && m.entries[j].binary == e.binary
                    && m.entries[j].name == e.name
                    && m.entries[j].time == e.time
            })?;
            used[j] = true;
            block = Some(j);
            block_seen = true;
            continue;
        }
        if let Some(b) = block {
            m.entries[b].output.push(if t.is_empty() { String::new() } else { l.clone() });
            continue;
        }
        if t.is_empty() {
            continue;
        }
        if !l.starts_with(' ') {
            if let Some(st) = group_heading(l) {
                if footer_seen || block_seen {
                    return None;
                }
                group = Some(st);
                continue;
            }
            if group.is_some() && !footer_seen && next_is_leaf {
                heading = match t.split_once(' ') {
                    Some((binary, module)) => (binary.to_string(), Some(module.to_string())),
                    None => (t.to_string(), None),
                };
                continue;
            }
        }
        if is_leaf(l) && group.is_some() && !footer_seen {
            let (leaf, time) = t.rsplit_once(' ')?;
            let name = match &heading.1 {
                Some(module) => format!("{module}::{leaf}"),
                None => leaf.to_string(),
            };
            m.entries.push(Entry {
                status: group?,
                binary: heading.0.clone(),
                name,
                time: time.to_string(),
                line: String::new(),
                output: Vec::new(),
            });
            continue;
        }
        if t.starts_with(CANCEL_PREFIX) && !footer_seen {
            m.cancels.push(t.to_string());
            continue;
        }
        footer_seen = true;
        m.footer.push(t.to_string());
    }
    check_counts(&m)?;
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const RUN: &str = "\
────────────
 Nextest run ID 1234 with nextest profile: default
    Starting 3 tests across 2 binaries (1 test skipped)
        PASS [   0.004s] ( 1/3) nt tests::add_1_2_3
        FAIL [   0.006s] ( 2/3) nt tests::fails
  stdout ───

    running 1 test

  stderr ───

    thread 'tests::fails' (99) panicked at src/lib.rs:20:9:
    assertion `left == right` failed: two plus two
      left: 4
     right: 5
    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

        PASS [   0.005s] ( 3/3) nt::it integ_ok
────────────
     Summary [   0.006s] 3 tests run: 2 passed, 1 failed, 1 skipped
        FAIL [   0.006s] ( 2/3) nt tests::fails
error: test run failed
";

    #[test]
    fn parses_entries_blocks_and_summary() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        assert_eq!(m.entries.len(), 3);
        assert_eq!(m.entries[1].output.len(), 11);
        assert_eq!(m.summary.skipped, 1);
        assert_eq!(m.summary.time, "0.006s");
        assert_eq!(m.footer, vec!["error: test run failed".to_string()]);
    }

    #[test]
    fn ultra_is_summary_then_the_location_and_the_message() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "ok: 2 | fail: 1 | skipped: 1 | 0.006s".to_string(),
                "FAIL nt tests::fails  src/lib.rs:20:9".to_string(),
                "  assertion `left == right` failed: two plus two".to_string(),
                "  left: 4 | right: 5".to_string(),
            ]
        );
    }

    /// A time of a minute or more in the brackets, in cargo's form (`1m 02s`), is a time. Hand-built:
    /// nextest is not installed here, so the case is `*_synthetic`.
    #[test]
    fn a_minutes_time_in_the_brackets_is_read() {
        let m = parse_model(&text_lines(&RUN.replace("[   0.006s]", "[1m 02s]"))).expect("a minutes time is a time");
        assert_eq!(m.summary.time, "1m 02s");
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        let normal = normal_lines(&m);
        let back = decode_normal(&normal).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_count_that_disagrees_with_the_status_lines_is_not_parsed() {
        assert!(parse_model(&text_lines(&RUN.replace("2 passed, 1 failed", "3 passed, 1 failed"))).is_none());
    }

    #[test]
    fn unknown_text_in_the_body_is_not_parsed() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
        let odd = RUN.replace("        PASS [   0.004s] ( 1/3)", "bogus line\n        PASS [   0.004s] ( 1/3)");
        assert!(parse_model(&text_lines(&odd)).is_none());
    }

    #[test]
    fn matches_nextest_run_but_not_cargo_test() {
        assert!(Nextest.matches("cargo nextest run"));
        assert!(Nextest.matches("cargo +stable nextest run --no-fail-fast"));
        assert!(Nextest.matches("cargo nextest"));
        assert!(!Nextest.matches("cargo test"));
        assert!(!Nextest.matches("cargo nextest list"));
        assert!(!Nextest.matches("grep cargo nextest log"));
    }
}
