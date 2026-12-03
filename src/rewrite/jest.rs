//! Jest, text and `--json` (`docs/command-formats.md` section 2.1).
//!
//! The model, the two renderers, the Normal decoder and the fact set are shared
//! with `vitest.rs`; only the text parsers differ.
//!
//! Normal: the console output verbatim, the summary line, passing titles grouped
//! by file (only when the output lists them: `--json`, or vitest's verbose text),
//! skipped and todo groups, every failing test's block verbatim under a
//! `FAIL <file>` heading, and the footer verbatim.
//!
//! Ultra: the summary line, then per failing test `FAIL <id>  line N` (the
//! failing file is the id's own) and up to eight message lines. Absolute file
//! paths (`--json`) are shortened for the whole run: the longest common directory
//! prefix goes, and at least the last two components of each file stay.
//!
//! Jest's text reporter does not list passing tests in any mode a pipe can
//! produce, so its Normal has no passing groups. The tool does not print them.

use super::columns::{counted, is_seconds};
use super::generic::{ULTRA_MESSAGE_LINES};
use super::columns::is_digits;
use crate::json_util::{parse_value, JsonValue};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// Title of a failure that is a whole test file failing to load.
pub const SUITE_FAILED: &str = "Test suite failed to run";
/// Separator between the file, the describe path and the title in ids.
pub const ID_SEP: &str = " › ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Passed,
    Failed,
    Skipped,
    Todo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    pub file: String,
    /// Describe path and title, joined by [`ID_SEP`].
    pub title: String,
    pub status: Status,
    /// `2ms`, when the output gives one.
    pub duration: Option<String>,
    /// Failing tests: the block as printed, header first. Passing and skipped
    /// tests have no block.
    pub block: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Totals {
    pub ok: usize,
    pub fail: usize,
    pub skipped: usize,
    pub todo: usize,
    /// `0.388s`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Run {
    /// Lines before the first suite or test: console output, the vitest RUN line.
    pub pre: Vec<String>,
    pub tests: Vec<Test>,
    pub totals: Totals,
    /// Summary lines printed after the suites, verbatim.
    pub footer: Vec<String>,
}

pub struct Jest;

impl Rewriter for Jest {
    type Model = Run;

    fn name(&self) -> &'static str {
        "jest"
    }

    fn matches(&self, cmd: &str) -> bool {
        tool_is(cmd, "jest")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Run> {
        parse_any(lines, parse_jest_text)
    }

    fn normal(&self, m: &Run) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Run) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_jest_text)
    }
}

/// `npx jest`, `pnpm exec jest`, `node_modules/.bin/jest`: the first word that is
/// not a launcher must be the tool.
pub fn tool_is(cmd: &str, tool: &str) -> bool {
    cmd.split_whitespace()
        .find(|w| {
            !matches!(
                *w,
                "npx" | "bunx" | "pnpm" | "yarn" | "exec" | "run" | "dlx" | "-y" | "--yes" | "--no-install"
            )
        })
        .is_some_and(|w| w == tool || w.ends_with(&format!("/{tool}")))
}

// ── Shared helpers ───────────────────────────────────────────────────────────

pub fn summary_line(t: &Totals) -> String {
    let mut parts = vec![format!("ok: {}", t.ok), format!("fail: {}", t.fail)];
    if t.skipped > 0 {
        parts.push(format!("skipped: {}", t.skipped));
    }
    if t.todo > 0 {
        parts.push(format!("todo: {}", t.todo));
    }
    parts.push(t.time.clone());
    parts.join(" | ")
}

/// The id of a failing test: `file › describe › title`, or the file for a file
/// that failed to load.
pub fn id(test: &Test) -> String {
    if test.title == SUITE_FAILED {
        test.file.clone()
    } else {
        format!("{}{ID_SEP}{}", test.file, test.title)
    }
}

/// `file:line` of the first frame (or caret line) inside the failing file.
pub fn location(test: &Test) -> Option<String> {
    let prefix = format!("{}:", test.file);
    test.block.iter().skip(1).find_map(|l| {
        let at = l.find(&prefix)?;
        let digits: String = l[at + prefix.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
        (!digits.is_empty()).then(|| format!("{}:{digits}", test.file))
    })
}

/// The message of a failure: the block's lines up to the first stack frame or
/// code snippet, blank lines dropped.
pub fn message_lines(block: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for l in block.iter().skip(1) {
        let t = l.trim();
        if is_frame_or_snippet(t) {
            break;
        }
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    out
}

fn is_frame_or_snippet(t: &str) -> bool {
    if t.starts_with("at ") || t.starts_with('❯') || t.starts_with('|') {
        return true;
    }
    let s = t.trim_start_matches('>').trim_start();
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && s[digits..].trim_start().starts_with('|')
}

fn is_ms(d: &str) -> bool {
    d.strip_suffix("ms")
        .is_some_and(is_digits)
}

/// The footer of a run starts here (jest and vitest print it after the suites).
pub fn is_footer(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("Test Suites:")
        || t.starts_with("Test Files ")
        || t.starts_with("Tests:")
        || t.starts_with("Tests  ")
        || t.starts_with("Snapshots:")
        || t.starts_with("Time:")
        || t.starts_with("Start at ")
        || t.starts_with("Duration ")
        || t.starts_with("Ran all test suites")
}

fn finish(mut t: Test) -> Test {
    trim_blank_tail(&mut t.block);
    t
}

fn trim_blank_tail(block: &mut Vec<String>) {
    while block.last().is_some_and(|l| l.trim().is_empty()) {
        block.pop();
    }
}

fn num(v: &JsonValue) -> Option<f64> {
    match v {
        JsonValue::Num(n) => Some(*n),
        _ => None,
    }
}

// ── Renderers ────────────────────────────────────────────────────────────────

fn sorted(mut tests: Vec<&Test>) -> Vec<&Test> {
    tests.sort_by(|a, b| (a.file.as_str(), a.title.as_str()).cmp(&(b.file.as_str(), b.title.as_str())));
    tests
}

fn push_groups(out: &mut Vec<String>, tests: &[&Test]) {
    let mut last: Option<&str> = None;
    for t in tests {
        if last != Some(t.file.as_str()) {
            out.push(t.file.clone());
            last = Some(&t.file);
        }
        match &t.duration {
            Some(d) => out.push(format!("  {} {d}", t.title)),
            None => out.push(format!("  {}", t.title)),
        }
    }
}

pub fn normal_lines(run: &Run) -> Vec<String> {
    let mut out = run.pre.clone();
    out.push(summary_line(&run.totals));
    for (label, status) in [
        (None, Status::Passed),
        (Some("skipped"), Status::Skipped),
        (Some("todo"), Status::Todo),
    ] {
        let group = sorted(run.tests.iter().filter(|t| t.status == status).collect());
        if group.is_empty() {
            continue;
        }
        if let Some(label) = label {
            out.push(format!("{label}: {}", group.len()));
        }
        push_groups(&mut out, &group);
    }
    let mut file: Option<&str> = None;
    for t in run.tests.iter().filter(|t| t.status == Status::Failed) {
        if file != Some(t.file.as_str()) {
            out.push(format!("FAIL {}", t.file));
            file = Some(&t.file);
        }
        match &t.duration {
            Some(d) => out.push(format!("  ● {} {d}", t.title)),
            None => out.push(format!("  ● {}", t.title)),
        }
        out.extend(t.block.iter().skip(1).cloned());
    }
    out.extend(run.footer.iter().cloned());
    out
}

/// The number of leading directory components shared by every file of the run,
/// when all of them are absolute (`--json` reports print absolute paths). Relative
/// paths are left as they are. At least the last two components of each file
/// always stay, so a single file keeps `test/math.test.js`.
pub fn common_drop(files: &[&str]) -> usize {
    if files.is_empty() || files.iter().any(|f| !f.starts_with('/')) {
        return 0;
    }
    let parts: Vec<Vec<&str>> = files.iter().map(|f| f.split('/').skip(1).collect()).collect();
    let keep_two = parts.iter().map(|p| p.len().saturating_sub(2)).min().unwrap_or(0);
    let dirs = parts.iter().map(|p| p.len().saturating_sub(1)).min().unwrap_or(0);
    let mut n = 0;
    while n < keep_two.min(dirs) && parts.iter().all(|p| p[n] == parts[0][n]) {
        n += 1;
    }
    n
}

/// `file` without its first `drop` directory components (see [`common_drop`]).
pub fn shorten(file: &str, drop: usize) -> String {
    if drop == 0 || !file.starts_with('/') {
        return file.to_string();
    }
    file.split('/').skip(1 + drop).collect::<Vec<_>>().join("/")
}

pub fn ultra_lines(run: &Run) -> Vec<String> {
    let mut out = vec![summary_line(&run.totals)];
    let files: Vec<&str> = run.tests.iter().map(|t| t.file.as_str()).collect();
    let drop = common_drop(&files);
    for t in run.tests.iter().filter(|t| t.status == Status::Failed) {
        let file = shorten(&t.file, drop);
        let id = if t.title == SUITE_FAILED {
            file.clone()
        } else {
            format!("{file}{ID_SEP}{}", t.title)
        };
        // `location` is `<t.file>:<line>`: the same line under the shortened file.
        let loc = location(t).map(|l| format!("{file}{}", &l[t.file.len()..]));
        out.push(crate::rewrite::ultra_head(&id, &file, loc.as_deref()));
        let msg = message_lines(&t.block);
        out.extend(msg.iter().take(ULTRA_MESSAGE_LINES).map(|m| format!("  {m}")));
        if msg.len() > ULTRA_MESSAGE_LINES {
            out.push(format!("  +{}", counted(msg.len() - ULTRA_MESSAGE_LINES, "line", "lines")));
        }
    }
    out
}

// ── Facts and the Normal decoder ─────────────────────────────────────────────

pub fn facts_of(run: &Run) -> Facts {
    let mut f = Facts::new();
    for l in run.pre.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        f.insert(format!("pre:{l}"));
    }
    f.insert(format!("summary:{}", summary_line(&run.totals)));
    for t in &run.tests {
        f.insert(format!(
            "test:{}|{:?}|{}|{}",
            t.file,
            t.status,
            t.title,
            t.duration.as_deref().unwrap_or("")
        ));
        for l in t.block.iter().skip(1).map(|l| l.trim()).filter(|l| !l.is_empty()) {
            f.insert(format!("block:{}|{}|{l}", t.file, t.title));
        }
        if let Some(loc) = location(t) {
            f.insert(format!("loc:{}|{}|{loc}", t.file, t.title));
        }
    }
    for l in run.footer.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        f.insert(format!("footer:{l}"));
    }
    f
}

fn is_summary(l: &str) -> bool {
    l.starts_with("ok: ") && l.contains(" | fail: ")
}

pub fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| is_summary(l))
}

fn parse_summary(line: &str) -> Option<Totals> {
    let parts: Vec<&str> = line.split(" | ").collect();
    let (time, rest) = parts.split_last()?;
    if !is_seconds(time) {
        return None;
    }
    let mut t = Totals { time: time.to_string(), ..Totals::default() };
    for p in rest {
        let (word, n) = p.split_once(": ")?;
        let n: usize = n.parse().ok()?;
        match word {
            "ok" => t.ok = n,
            "fail" => t.fail = n,
            "skipped" => t.skipped = n,
            "todo" => t.todo = n,
            _ => return None,
        }
    }
    Some(t)
}

fn group_heading(l: &str) -> Option<Status> {
    let (word, n) = l.split_once(": ")?;
    n.parse::<usize>().ok()?;
    match word {
        "skipped" => Some(Status::Skipped),
        "todo" => Some(Status::Todo),
        _ => None,
    }
}

/// `add › adds 2ms`: the last word is the duration when it is one.
fn split_duration(text: &str) -> (String, Option<String>) {
    match text.rsplit_once(' ') {
        Some((t, d)) if is_ms(d) => (t.to_string(), Some(d.to_string())),
        _ => (text.to_string(), None),
    }
}

fn leaf_test(file: &str, leaf: &str, status: Status) -> Test {
    let (title, duration) = split_duration(leaf);
    Test { file: file.to_string(), title, status, duration, block: Vec::new() }
}

/// Rebuild the model from this family's Normal rendering.
pub fn decode_normal(lines: &[String]) -> Option<Run> {
    let mut run = Run::default();
    let mut i = 0;
    while i < lines.len() && !is_summary(&lines[i]) {
        run.pre.push(lines[i].clone());
        i += 1;
    }
    run.totals = parse_summary(lines.get(i)?)?;
    i += 1;
    let mut status = Status::Passed;
    let mut file: Option<String> = None;
    while i < lines.len() {
        let l = &lines[i];
        if l.starts_with("FAIL ") || is_footer(l) {
            break;
        }
        if let Some(s) = group_heading(l) {
            status = s;
            file = None;
        } else if let Some(leaf) = l.strip_prefix("  ") {
            run.tests.push(leaf_test(&file.clone()?, leaf, status));
        } else if lines.get(i + 1).is_some_and(|n| n.starts_with("  ")) {
            file = Some(l.clone());
        } else {
            break;
        }
        i += 1;
    }
    while i < lines.len() && !is_footer(&lines[i]) {
        let name = lines[i].strip_prefix("FAIL ")?.to_string();
        i += 1;
        let mut open: Option<Test> = None;
        while i < lines.len() && !lines[i].starts_with("FAIL ") && !is_footer(&lines[i]) {
            let l = &lines[i];
            if let Some(header) = l.strip_prefix("  ● ") {
                if let Some(t) = open.take() {
                    run.tests.push(finish(t));
                }
                let (title, duration) = split_duration(header.trim());
                open = Some(Test {
                    file: name.clone(),
                    title,
                    status: Status::Failed,
                    duration,
                    block: vec![l.clone()],
                });
            } else {
                open.as_mut()?.block.push(l.clone());
            }
            i += 1;
        }
        if let Some(t) = open.take() {
            run.tests.push(finish(t));
        }
    }
    run.footer = lines[i..].to_vec();
    Some(run)
}

/// The facts of a raw output (parsed by `text`, or by the JSON reporter) or of a
/// Normal rendering (decoded). `None` when neither shape is understood.
pub fn facts_with(lines: &[String], text: fn(&[String]) -> Option<Run>) -> Option<Facts> {
    let cleaned = normal::clean_lines(lines);
    let run = if is_normal_layout(&cleaned) {
        decode_normal(&cleaned)?
    } else {
        parse_any(&cleaned, text)?
    };
    Some(facts_of(&run))
}

/// JSON reporter output when present, otherwise the text parser.
pub fn parse_any(lines: &[String], text: fn(&[String]) -> Option<Run>) -> Option<Run> {
    parse_json(lines).or_else(|| text(lines))
}

// ── Parsers ──────────────────────────────────────────────────────────────────

fn section_file(l: &str) -> Option<String> {
    l.strip_prefix("FAIL ")
        .or_else(|| l.strip_prefix("PASS "))
        .map(|f| f.trim().to_string())
}

/// Jest's text output: console output, then `FAIL`/`PASS` sections with `●`
/// blocks, then the footer. Passing tests are not listed.
pub fn parse_jest_text(lines: &[String]) -> Option<Run> {
    let mut run = Run::default();
    let mut i = 0;
    while i < lines.len() && section_file(&lines[i]).is_none() && !is_footer(&lines[i]) {
        run.pre.push(lines[i].clone());
        i += 1;
    }
    let mut file: Option<String> = None;
    let mut open: Option<Test> = None;
    while i < lines.len() && !is_footer(&lines[i]) {
        let l = &lines[i];
        if let Some(f) = section_file(l) {
            if let Some(t) = open.take() {
                run.tests.push(finish(t));
            }
            file = Some(f);
        } else if let Some(title) = l.strip_prefix("  ● ") {
            if let Some(t) = open.take() {
                run.tests.push(finish(t));
            }
            open = Some(Test {
                file: file.clone()?,
                title: title.trim().to_string(),
                status: Status::Failed,
                duration: None,
                block: vec![l.clone()],
            });
        } else {
            match open.as_mut() {
                Some(t) => t.block.push(l.clone()),
                None if l.trim().is_empty() => {}
                None => return None,
            }
        }
        i += 1;
    }
    if let Some(t) = open.take() {
        run.tests.push(finish(t));
    }
    run.footer = lines[i..].to_vec();
    run.totals = jest_totals(&run.footer)?;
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

fn jest_totals(footer: &[String]) -> Option<Totals> {
    let mut t = Totals::default();
    let mut tests_line = false;
    for l in footer {
        let s = l.trim();
        if let Some(rest) = s.strip_prefix("Tests:") {
            tests_line = true;
            for part in rest.split(',') {
                let (n, word) = part.trim().split_once(' ')?;
                let n: usize = n.parse().ok()?;
                match word {
                    "passed" => t.ok = n,
                    "failed" => t.fail = n,
                    "skipped" => t.skipped = n,
                    "todo" => t.todo = n,
                    "total" => {}
                    _ => return None,
                }
            }
        } else if let Some(rest) = s.strip_prefix("Time:") {
            // `0.447 s, estimated 1 s`: the value and its unit, the rest dropped.
            let mut words = rest.split_whitespace();
            let value = words.next()?;
            let unit = words.next()?.trim_end_matches(',');
            t.time = format!("{value}{unit}");
        }
    }
    if !tests_line || !is_seconds(&t.time) {
        return None;
    }
    Some(t)
}

fn json_block(title: &str, msgs: Option<&JsonValue>) -> Vec<String> {
    let mut block = vec![format!("  ● {title}")];
    let items: &[JsonValue] = match msgs {
        Some(v) => v.as_arr(),
        None => &[],
    };
    for (k, m) in items.iter().enumerate() {
        if let Some(text) = m.as_str() {
            if k > 0 {
                block.push(String::new());
            }
            block.extend(text.split('\n').map(str::to_string));
        }
    }
    trim_blank_tail(&mut block);
    block
}

fn json_test(file: &str, a: &JsonValue) -> Option<Test> {
    let mut parts: Vec<String> = Vec::new();
    for t in a.get("ancestorTitles")?.as_arr() {
        parts.push(t.as_str()?.to_string());
    }
    parts.push(a.get("title")?.as_str()?.to_string());
    let title = parts.join(ID_SEP);
    let status = match a.get("status")?.as_str()? {
        "passed" => Status::Passed,
        "failed" => Status::Failed,
        "pending" | "skipped" | "disabled" => Status::Skipped,
        "todo" => Status::Todo,
        _ => return None,
    };
    let duration = a.get("duration").and_then(num).map(|d| format!("{}ms", d.round() as u64));
    let block = if status == Status::Failed {
        json_block(&title, a.get("failureMessages"))
    } else {
        Vec::new()
    };
    Some(Test { file: file.to_string(), title, status, duration, block })
}

fn suite_failure(file: &str, msg: &str) -> Test {
    let body: Vec<&str> = msg.split('\n').collect();
    // Jest's message repeats the `● Test suite failed to run` header; vitest's does not.
    let body: &[&str] = match body.first() {
        Some(first) if first.trim_start().starts_with('●') => &body[1..],
        _ => &body,
    };
    let mut block = vec![format!("  ● {SUITE_FAILED}")];
    block.extend(body.iter().map(|l| l.to_string()));
    trim_blank_tail(&mut block);
    Test {
        file: file.to_string(),
        title: SUITE_FAILED.to_string(),
        status: Status::Failed,
        duration: None,
        block,
    }
}

/// The `--json` reporter (jest and vitest share its shape). Console output
/// before the object is kept verbatim as `pre`.
pub fn parse_json(lines: &[String]) -> Option<Run> {
    let start = lines.iter().position(|l| l.starts_with('{'))?;
    let root = parse_value(&lines[start..].join("\n"))?;
    let t0 = num(root.get("startTime")?)?;
    let mut end = t0;
    let mut tests: Vec<Test> = Vec::new();
    for s in root.get("testResults")?.as_arr() {
        let file = s.get("name")?.as_str()?.to_string();
        if let Some(e) = s.get("endTime").and_then(num) {
            end = end.max(e);
        }
        let before = tests.len();
        for a in s.get("assertionResults")?.as_arr() {
            tests.push(json_test(&file, a)?);
        }
        let failed_here = tests[before..].iter().any(|t| t.status == Status::Failed);
        if !failed_here && s.get("status")?.as_str()? == "failed" {
            tests.push(suite_failure(&file, s.get("message")?.as_str()?));
        }
    }
    let count = |st: Status| {
        tests
            .iter()
            .filter(|t| t.status == st && t.title != SUITE_FAILED)
            .count()
    };
    let field = |k: &str| root.get(k).and_then(num).map(|n| n as usize);
    let totals = Totals {
        ok: field("numPassedTests")?,
        fail: field("numFailedTests")?,
        skipped: field("numPendingTests")?,
        todo: field("numTodoTests")?,
        time: format!("{:.3}s", (end - t0).max(0.0) / 1000.0),
    };
    if count(Status::Passed) != totals.ok
        || count(Status::Failed) != totals.fail
        || count(Status::Skipped) != totals.skipped
        || count(Status::Todo) != totals.todo
    {
        return None;
    }
    let pre = lines[..start].to_vec();
    Some(Run { pre, tests, totals, footer: Vec::new() })
}

// ── Tests of the parsers ─────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const TEXT: &str = "FAIL test/m.test.js
  ● add › adds wrong

    expect(received).toBe(expected) // Object.is equality

    Expected: 1
    Received: 0

    > 5 |   expect(add(0, 0)).toBe(1);
        |                     ^
      6 | });

      at toBe (test/m.test.js:5:23)

Test Suites: 1 failed, 1 total
Tests:       1 failed, 1 passed, 2 total
Time:        0.4 s
";

    #[test]
    fn parses_a_failing_block_and_its_footer() {
        let run = parse_jest_text(&text_lines(TEXT)).expect("parsed");
        assert_eq!(run.tests.len(), 1);
        assert_eq!(run.tests[0].title, "add › adds wrong");
        assert_eq!(run.totals.fail, 1);
        assert_eq!(run.totals.time, "0.4s");
    }

    #[test]
    fn ultra_gives_id_location_and_the_expect_lines() {
        let run = parse_jest_text(&text_lines(TEXT)).unwrap();
        assert_eq!(
            ultra_lines(&run),
            vec![
                "ok: 1 | fail: 1 | 0.4s".to_string(),
                "FAIL test/m.test.js › add › adds wrong  line 5".to_string(),
                "  expect(received).toBe(expected) // Object.is equality".to_string(),
                "  Expected: 1".to_string(),
                "  Received: 0".to_string(),
            ]
        );
    }

    fn failing(file: &str, title: &str, line: usize) -> Test {
        Test {
            file: file.to_string(),
            title: title.to_string(),
            status: Status::Failed,
            duration: None,
            block: vec![
                format!("  ● {title}"),
                "    expect(received).toBe(1)".to_string(),
                format!("      at Object.<anonymous> ({file}:{line}:3)"),
            ],
        }
    }

    fn run_of(tests: Vec<Test>) -> Run {
        Run {
            tests,
            totals: Totals { ok: 0, fail: 0, ..Totals::default() },
            ..Run::default()
        }
    }

    #[test]
    fn single_absolute_file_keeps_its_last_two_components() {
        assert_eq!(common_drop(&["/a/b/js/test/math.test.js"]), 3);
        assert_eq!(shorten("/a/b/js/test/math.test.js", 3), "test/math.test.js");
        let run = run_of(vec![failing("/a/b/js/test/math.test.js", "add", 5)]);
        let out = ultra_lines(&run);
        assert_eq!(out[1], "FAIL test/math.test.js › add  line 5");
    }

    #[test]
    fn several_absolute_files_share_their_common_prefix() {
        let files = ["/a/b/js/test/x.js", "/a/b/js/test/sub/y.js"];
        assert_eq!(common_drop(&files), 3);
        let run = run_of(vec![
            failing("/a/b/js/test/x.js", "one", 2),
            failing("/a/b/js/test/sub/y.js", "two", 9),
        ]);
        let out = ultra_lines(&run);
        assert_eq!(out[1], "FAIL test/x.js › one  line 2");
        assert_eq!(out[3], "FAIL test/sub/y.js › two  line 9");
    }

    #[test]
    fn absolute_files_with_no_common_prefix_are_kept_whole() {
        assert_eq!(common_drop(&["/a/x.js", "/b/y.js"]), 0);
        let run = run_of(vec![failing("/a/x.js", "one", 1), failing("/b/y.js", "two", 1)]);
        let out = ultra_lines(&run);
        assert_eq!(out[1], "FAIL /a/x.js › one  line 1");
        assert_eq!(out[3], "FAIL /b/y.js › two  line 1");
    }

    #[test]
    fn relative_paths_are_unchanged() {
        assert_eq!(common_drop(&["test/x.js", "test/sub/y.js"]), 0);
        assert_eq!(shorten("test/x.js", 0), "test/x.js");
        let run = run_of(vec![failing("test/x.js", "one", 4)]);
        assert_eq!(ultra_lines(&run)[1], "FAIL test/x.js › one  line 4");
    }

    #[test]
    fn short_paths_are_never_shortened_past_the_last_two_components() {
        // Two-component paths: nothing is dropped whatever the prefix.
        assert_eq!(common_drop(&["/a/x.js", "/a/y.js"]), 0);
        assert_eq!(common_drop(&["/x.js"]), 0);
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let run = parse_jest_text(&text_lines(TEXT)).unwrap();
        let back = decode_normal(&normal_lines(&run)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&run));
    }

    #[test]
    fn a_failed_count_that_disagrees_with_the_blocks_is_not_parsed() {
        assert!(parse_jest_text(&text_lines(&TEXT.replace("1 failed, 1 passed", "2 failed, 1 passed"))).is_none());
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_jest_text(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_json(&text_lines("{not json")).is_none());
    }

    #[test]
    fn launchers_are_skipped_when_matching() {
        assert!(tool_is("npx jest --json", "jest"));
        assert!(tool_is("node_modules/.bin/jest", "jest"));
        assert!(!tool_is("grep jest log", "jest"));
    }
}
