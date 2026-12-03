//! pytest, `docs/command-formats.md` section 2.1: the verbose form (`pytest -v`), and the
//! default and `-q` forms (progress lines, T-306). The default form and `-q` are read when
//! they print progress lines; a run with none (collection error, no tests) is read as verbose.
//!
//! Verbose: the parser reads the session header, one status line per test (`PASSED`,
//! `FAILED`, `SKIPPED`, `XFAIL`, `XPASS`, `ERROR`), the `FAILURES` and `ERRORS`
//! blocks, and the final `=== N passed … in Xs ===` line. Anything else inside
//! the test list is not understood, and `parse` returns `None`.
//!
//! Normal: the session header verbatim, the summary line, the passed ids grouped
//! by file, then the failed, skipped, xfailed, xpassed and error ids grouped by
//! file, then the `FAILURES` and `ERRORS` blocks, then the rest (the warnings summary,
//! the short summary and the final line). The separator lines are shortened (T-310,
//! rewrite.md entry 29): `=== X ===` is `== X`, `____ X ____` is `__ X`, the final
//! line has no padding; the `test session starts` banner, the short summary lines a
//! block above already says, and the `warnings.warn(...)` echo are dropped. Each shortening
//! is made only when `undo_normal` gives the separator line back exactly.
//!
//! Ultra: the summary line, then per failure `FAIL <node>  line N` (the location in the node's own file; a different file keeps `file:line`) and the
//! assertion (`E`) lines, at most eight.
//!
//! Default and `-q` forms: Normal is the original with the progress lines' padding collapsed
//! to one space (`file chars [66%]`); nothing else changes. Ultra is the final line as printed
//! (`3 failed, 7 passed, 2 skipped in 0.05s`), then per failure (errors first, as pytest prints
//! them) `FAIL <node>  line N` and the assertion: the `E` text without pytest's `+  where`
//! explanations, at most eight lines. The node id comes from the short test summary.

use std::collections::BTreeMap;
use super::columns::is_digits;

use super::columns::is_elapsed;
use crate::rewrite::{Facts, Rewriter};

/// `E` lines kept per failure in Ultra.
const ULTRA_E_LINES: usize = 8;
/// The result characters of a progress line: passed `.`, failed `F`, skipped `s`, xfailed `x`,
/// xpassed `X`, error `E`.
const RESULT_CHARS: &str = ".FsxXE";
/// The width pytest fills a separator line to (`TerminalWriter.sep`): 80 columns on a pipe, the
/// fallback of `get_terminal_width`. Every title line of the real captures is 80 wide.
const SEP_WIDTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Passed,
    Failed,
    Skipped,
    XFail,
    XPass,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `tests/test_math.py::test_add[1-2-3]`
    pub node: String,
    pub status: Status,
    /// `(not yet)` for a skip or xfail reason; empty otherwise.
    pub reason: String,
}

/// One block of the `FAILURES` or `ERRORS` section, verbatim. `lines[0]` is the
/// `____ name ____` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub name: String,
    pub lines: Vec<String>,
}

/// One progress line of the default or `-q` form: `tests/a.py .F.s  [ 66%]`. `file` is absent
/// in `-q` (its lines carry no file name), `pct` in `-x` (no total is known).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub file: Option<String>,
    pub chars: String,
    pub pct: Option<String>,
}

impl Progress {
    /// The line with its padding collapsed to one space: `file chars [66%]`.
    fn collapsed(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if let Some(f) = &self.file {
            parts.push(f);
        }
        parts.push(&self.chars);
        if let Some(p) = &self.pct {
            parts.push(p);
        }
        parts.join(" ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Result {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub xfailed: usize,
    pub xpassed: usize,
    pub errors: usize,
    pub warnings: usize,
    /// As printed, e.g. `0.12s`.
    pub time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Session header and the collection line, verbatim.
    pub header: Vec<String>,
    /// Test status lines, in run order.
    pub entries: Vec<Entry>,
    /// The `=== FAILURES ===` line, when present.
    pub failures_header: Option<String>,
    pub failures: Vec<Block>,
    /// The `=== ERRORS ===` line, when present.
    pub errors_header: Option<String>,
    pub errors: Vec<Block>,
    /// Everything after the blocks: the warnings summary, the short summary, the
    /// final `=== … in Xs ===` line and any lines after it, verbatim.
    pub rest: Vec<String>,
    pub result: Result,
    /// The default or `-q` form (progress lines, or a final line without its `=` padding).
    pub dots: bool,
    /// The progress lines of the default and `-q` forms, in order; empty for verbose.
    pub progress: Vec<Progress>,
    /// The index in `body` of each progress line.
    pub progress_at: Vec<usize>,
    /// Every input line, verbatim (the default and `-q` forms only).
    pub body: Vec<String>,
    /// The final line without its `=` padding: `3 failed, 7 passed in 0.05s`.
    pub final_text: String,
    /// The node ids of the short test summary's `FAILED` and `ERROR` lines.
    pub short: Vec<String>,
}

pub struct Pytest;

impl Rewriter for Pytest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "pytest"
    }

    /// The first word that is not a launcher (`uv run`, `python3 -m`) must be
    /// `pytest`, so `grep pytest log` is not this family.
    fn matches(&self, cmd: &str) -> bool {
        cmd.split_whitespace()
            .find(|w| !matches!(*w, "uv" | "poetry" | "run" | "python" | "python3" | "-m"))
            .is_some_and(|w| w == "pytest" || w.ends_with("/pytest"))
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
        // Both sides go through the undo first: a raw capture has no compact separator
        // lines to undo, a Normal rendering gets its separator lines back.
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let undone = undo_normal(&cleaned);
        let model = if is_normal_layout(&undone) {
            decode_normal(&undone)?
        } else {
            parse_model(&undone)?
        };
        Some(facts_of(&model))
    }
}

// ── Lines ────────────────────────────────────────────────────────────────────

/// `=== text ===`: a section line (the padding `=` count varies).
fn section_title(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.len() < 4 || !t.starts_with("===") || !t.ends_with("===") {
        return None;
    }
    let inner = t.trim_matches('=').trim();
    (!inner.is_empty()).then_some(inner)
}

fn is_failures_section(line: &str) -> bool {
    section_title(line) == Some("FAILURES")
}

fn is_errors_section(line: &str) -> bool {
    section_title(line) == Some("ERRORS")
}

/// `____ test_add[0-0-1] ____`, or `____ ERROR collecting tests/x.py ____`.
fn block_name(line: &str) -> Option<String> {
    let t = line.trim();
    if t.len() < 4 || !t.starts_with("__") || !t.ends_with("__") {
        return None;
    }
    let inner = t.trim_matches('_').trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

const STATUS_WORDS: &[(&str, Status)] = &[
    ("PASSED", Status::Passed),
    ("FAILED", Status::Failed),
    ("SKIPPED", Status::Skipped),
    ("XFAIL", Status::XFail),
    ("XPASS", Status::XPass),
    ("ERROR", Status::Error),
];

/// One test status line: `tests/a.py::test_x[1] PASSED   [ 12%]`.
fn status_line(line: &str) -> Option<Entry> {
    let mut t = line.trim_end();
    // The progress percentage at the end.
    if let Some(i) = t.rfind('[') {
        let tail = &t[i..];
        if tail.ends_with("%]") && tail[1..tail.len() - 2].trim().chars().all(|c| c.is_ascii_digit()) {
            t = t[..i].trim_end();
        }
    }
    if t.starts_with(' ') || !t.contains("::") {
        return None;
    }
    // The first ` WORD` after the node id, followed by the end or a reason.
    for (word, status) in STATUS_WORDS {
        let needle = format!(" {word}");
        let mut from = 0;
        while let Some(pos) = t[from..].find(&needle) {
            let at = from + pos;
            let after = &t[at + needle.len()..];
            if after.is_empty() || after.starts_with(' ') || after.starts_with('(') {
                let node = &t[..at];
                if node.contains("::") {
                    return Some(Entry {
                        node: node.to_string(),
                        status: *status,
                        reason: after.trim().to_string(),
                    });
                }
            }
            from = at + needle.len();
        }
    }
    None
}

/// `2 failed, 3 passed, 1 skipped in 0.12s`, between `=` padding; `bare` (the default and `-q`
/// forms) also accepts it without the padding, as `-q` prints it.
fn final_line(line: &str, bare: bool) -> Option<Result> {
    let t = line.trim();
    let padded = t.starts_with('=') && t.ends_with('=');
    if !padded && !bare {
        return None;
    }
    let body = if padded { t.trim_matches('=').trim() } else { t };
    let (counts, time) = body.rsplit_once(" in ")?;
    let time = time.trim();
    if !is_elapsed(time) {
        return None;
    }
    let mut r = Result { time: time.to_string(), ..Result::default() };
    if counts == "no tests ran" {
        return Some(r);
    }
    for part in counts.split(", ") {
        let (n, word) = part.split_once(' ')?;
        let n: usize = n.parse().ok()?;
        match word {
            "passed" => r.passed = n,
            "failed" => r.failed = n,
            "skipped" => r.skipped = n,
            "xfailed" => r.xfailed = n,
            "xpassed" => r.xpassed = n,
            "error" | "errors" => r.errors = n,
            "warning" | "warnings" => r.warnings = n,
            "deselected" => {}
            _ => return None,
        }
    }
    Some(r)
}

/// A line that ends a test block: a section title or the final line.
fn ends_block(line: &str) -> bool {
    section_title(line).is_some()
}

// ── Default and `-q` forms ───────────────────────────────────────────────────

/// The percentage of a progress line as it is kept: `[ 66%]` and `[66%]` both give `[66%]`.
fn percent_of(s: &str) -> Option<String> {
    let n = s.strip_prefix('[')?.strip_suffix("%]")?.trim();
    is_digits(n).then(|| format!("[{n}%]"))
}

/// One progress line: an optional file, the result characters, an optional percentage.
/// `tests/a.py ..F  [ 66%]` (default), `..F  [100%]` (`-q`, no file), `tests/a.py .F` (`-x`).
fn progress_line(line: &str) -> Option<Progress> {
    let t = line.trim_end();
    let (body, pct) = match t.rfind('[').and_then(|i| percent_of(&t[i..]).map(|p| (i, p))) {
        Some((i, p)) => (t[..i].trim_end(), Some(p)),
        None => (t, None),
    };
    let (file, chars) = match body.rsplit_once(' ') {
        Some((f, c)) => (Some(f.to_string()), c),
        None => (None, body),
    };
    let known = !chars.is_empty() && chars.chars().all(|c| RESULT_CHARS.contains(c));
    let file_ok = file.as_deref().is_none_or(|f| f.ends_with(".py") && !f.contains(' '));
    (known && file_ok).then(|| Progress { file, chars: chars.to_string(), pct })
}

/// The result character of a status.
fn status_char(s: Status) -> char {
    match s {
        Status::Passed => '.',
        Status::Failed => 'F',
        Status::Skipped => 's',
        Status::XFail => 'x',
        Status::XPass => 'X',
        Status::Error => 'E',
    }
}

/// `FAILED tests/a.py::test_x[1] - msg` or `ERROR tests/a.py::test_x - msg`: the node id, the
/// text before ` - ` outside brackets (a parametrized id may hold ` - `).
fn short_node(line: &str) -> Option<String> {
    short_parts(line).map(|(node, _)| node)
}

/// The node id and the message of a `FAILED` or `ERROR` short summary line; the message is None
/// when the line has none.
fn short_parts(line: &str) -> Option<(String, Option<&str>)> {
    let body = line.strip_prefix("FAILED ").or_else(|| line.strip_prefix("ERROR "))?;
    let mut depth = 0i32;
    for (i, c) in body.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ' ' if depth == 0 && body[i..].starts_with(" - ") => {
                return Some((body[..i].to_string(), Some(body[i + 3..].trim())));
            }
            _ => {}
        }
    }
    Some((body.trim().to_string(), None))
}

/// A final line that `-q` prints without its `=` padding: `2 errors in 0.10s`.
fn is_bare_final(line: &str) -> bool {
    !line.trim().starts_with('=') && final_line(line, true).is_some()
}

/// The final line's text without its `=` padding.
fn final_body(line: &str) -> String {
    let t = line.trim();
    (if t.starts_with('=') { t.trim_matches('=').trim() } else { t }).to_string()
}

/// The text after the `E` column of an assertion line: `E       assert 0 == 1` gives
/// `assert 0 == 1`. Another line gives None.
fn e_text(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('E')?;
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then(|| rest.trim())
}

/// Whether a short-summary node is the test a block names. A block names a class's method as
/// `Class.test_x` where the node is `file::Class::test_x`.
fn short_names(node: &str, name: &str) -> bool {
    node_ends_with(node, name) || node.replace("::", ".").ends_with(&format!(".{name}"))
}

/// The test an error block is about: `ERROR at setup of test_x` names `test_x`.
fn error_test_name(name: &str) -> &str {
    ["ERROR at setup of ", "ERROR at teardown of "].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name)
}

// ── Parsing ──────────────────────────────────────────────────────────────────

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    // Header: until the first status line, the first progress line, or the first section
    // that is not the session banner.
    while i < lines.len() {
        let l = &lines[i];
        if status_line(l).is_some() || progress_line(l).is_some() {
            break;
        }
        if let Some(title) = section_title(l) {
            let banner = title.starts_with("test session starts");
            if !banner {
                break;
            }
        }
        m.header.push(l.clone());
        i += 1;
    }
    // The default and `-q` forms: a progress line, or (`-q` with no test run, a collection
    // error) a final line without its `=` padding.
    let bare_final = lines.iter().any(|l| is_bare_final(l));
    let dots = (i < lines.len() && progress_line(&lines[i]).is_some()) || bare_final;
    m.dots = dots;
    if dots {
        // Progress lines of the default or `-q` form, then the blank line before the sections.
        m.body = lines.to_vec();
        while i < lines.len() {
            let Some(p) = progress_line(&lines[i]) else { break };
            m.progress.push(p);
            m.progress_at.push(i);
            i += 1;
        }
        while i < lines.len() && lines[i].trim().is_empty() {
            i += 1;
        }
    } else {
        // Status lines.
        while i < lines.len() {
            let l = &lines[i];
            if l.trim().is_empty() {
                i += 1;
                continue;
            }
            if let Some(entry) = status_line(l) {
                m.entries.push(entry);
                i += 1;
                continue;
            }
            break;
        }
    }
    // Sections: FAILURES, ERRORS, then the rest. The default form prints ERRORS first.
    while i < lines.len() {
        let l = &lines[i];
        if is_failures_section(l) && m.failures_header.is_none() && (dots || m.errors_header.is_none()) {
            m.failures_header = Some(l.clone());
            i += 1;
            m.failures = read_blocks(lines, &mut i)?;
            continue;
        }
        if is_errors_section(l) && m.errors_header.is_none() {
            m.errors_header = Some(l.clone());
            i += 1;
            m.errors = read_blocks(lines, &mut i)?;
            continue;
        }
        break;
    }
    m.rest = lines[i..].to_vec();
    // The final line closes the run; the result is taken from it.
    let final_idx = m.rest.iter().rposition(|l| final_line(l, dots).is_some())?;
    m.result = final_line(&m.rest[final_idx], dots)?;
    m.final_text = final_body(&m.rest[final_idx]);
    if dots {
        m.short = m.rest.iter().filter_map(|l| short_node(l)).collect();
    }
    check_counts(&m)?;
    Some(m)
}

/// Blocks of a FAILURES or ERRORS section, up to the next section title.
fn read_blocks(lines: &[String], i: &mut usize) -> Option<Vec<Block>> {
    let mut blocks: Vec<Block> = Vec::new();
    while *i < lines.len() {
        let l = &lines[*i];
        if ends_block(l) && !l.trim().starts_with("__") {
            break;
        }
        if let Some(name) = block_name(l) {
            blocks.push(Block { name, lines: vec![l.clone()] });
        } else if let Some(b) = blocks.last_mut() {
            b.lines.push(l.clone());
        } else if !l.trim().is_empty() {
            // Text before the first block belongs to no test: not understood.
            return None;
        }
        *i += 1;
    }
    for b in &mut blocks {
        while b.lines.last().is_some_and(|l| l.trim().is_empty()) {
            b.lines.pop();
        }
    }
    Some(blocks)
}

/// The counts in the final line must match the statuses and the blocks.
fn check_counts(m: &Model) -> Option<()> {
    let dots = m.dots;
    // The default and `-q` forms count their result characters; verbose counts its status lines.
    // A `-q` run with no progress line (a collection error, no tests) counts its blocks.
    let count = |s: Status| -> usize {
        if !dots {
            m.entries.iter().filter(|e| e.status == s).count()
        } else if !m.progress.is_empty() {
            m.progress.iter().map(|p| p.chars.chars().filter(|&c| c == status_char(s)).count()).sum()
        } else {
            match s {
                Status::Error => m.errors.len(),
                Status::Failed => m.failures.len(),
                _ => 0,
            }
        }
    };
    let r = &m.result;
    if r.passed != count(Status::Passed)
        || r.failed != count(Status::Failed)
        || r.skipped != count(Status::Skipped)
        || r.xfailed != count(Status::XFail)
        || r.xpassed != count(Status::XPass)
    {
        return None;
    }
    // A verbose error block is an error with no status line of its own; the default form's error
    // is its `E` character (the setup error's block is that character's).
    let block_errors = if dots { 0 } else { m.errors.len() };
    if r.errors != count(Status::Error) + block_errors {
        return None;
    }
    if dots {
        return Some(());
    }
    for b in &m.failures {
        let known = m
            .entries
            .iter()
            .any(|e| e.status == Status::Failed && short_names(&e.node, &b.name));
        if !known {
            return None;
        }
    }
    Some(())
}

/// `tests/a.py::test_x[1]` ends with the block name `test_x[1]`.
fn node_ends_with(node: &str, name: &str) -> bool {
    node == name || node.ends_with(&format!("::{name}"))
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn summary_line(m: &Model) -> String {
    let r = &m.result;
    let mut parts = vec![format!("ok: {}", r.passed), format!("fail: {}", r.failed)];
    for (word, n) in [
        ("skipped", r.skipped),
        ("xfailed", r.xfailed),
        ("xpassed", r.xpassed),
        ("errors", r.errors),
        ("warnings", r.warnings),
    ] {
        if n > 0 {
            parts.push(format!("{word}: {n}"));
        }
    }
    parts.push(r.time.clone());
    parts.join(" | ")
}

/// Entries of one status, grouped by file: a file line, then its ids indented.
fn push_group(out: &mut Vec<String>, entries: &[&Entry]) {
    let mut by_file: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for e in entries {
        let (file, leaf) = e.node.split_once("::").unwrap_or((e.node.as_str(), ""));
        let leaf = if e.reason.is_empty() { leaf.to_string() } else { format!("{leaf} {}", e.reason) };
        by_file.entry(file).or_default().push(leaf);
    }
    for (file, mut leaves) in by_file {
        leaves.sort();
        out.push(file.to_string());
        out.extend(leaves.into_iter().map(|l| format!("  {l}")));
    }
}

/// The separator line pytest prints for `title` (`TerminalWriter.sep`): the fill on both sides of
/// ` title `, split evenly (at least one), and one more `sep` when it fits in `SEP_WIDTH`.
pub fn centred(title: &str, sep: char) -> String {
    let fill = sep.to_string().repeat((SEP_WIDTH.saturating_sub(title.chars().count() + 2) / 2).max(1));
    let line = format!("{fill} {title} {fill}");
    if line.chars().count() < SEP_WIDTH {
        format!("{line}{sep}")
    } else {
        line
    }
}

/// The banner `=== test session starts ===`: a fixed sentence, dropped by Normal.
fn is_banner(line: &str) -> bool {
    section_title(line).is_some_and(|t| t.starts_with("test session starts"))
}

/// Whether the text has pytest's platform line. Every form but `-q` prints it; `-q` also prints
/// its final line bare, so the undo pads a bare final line only when this line is there.
fn has_platform(lines: &[String]) -> bool {
    lines.iter().any(|l| l.starts_with("platform "))
}

/// `=== X ===` as `== X`, or `____ X ____` as `__ X`, when `centred` gives the line back exactly;
/// any other line as it is.
fn compact_rule(line: &str) -> String {
    if let Some(title) = section_title(line) {
        if centred(title, '=') == line {
            return format!("== {title}");
        }
    } else if let Some(name) = block_name(line) {
        if centred(&name, '_') == line {
            return format!("__ {name}");
        }
    }
    line.to_string()
}

/// The final line without its padding (`3 failed in 0.05s`), when the padding gives the line back
/// exactly and the text has a platform line for the undo to read.
fn compact_final(line: &str, platform: bool) -> String {
    let body = final_body(line);
    if platform && line.starts_with('=') && centred(&body, '=') == line {
        body
    } else {
        line.to_string()
    }
}

/// The undo of the Normal layout, line by line: a compact section title or block header is put
/// back as pytest's separator line, and the last bare final line is padded again when the text
/// has a platform line. Any other line stays as it is.
pub fn undo_normal(lines: &[String]) -> Vec<String> {
    let platform = has_platform(lines);
    let bare_final = lines.iter().rposition(|l| !l.starts_with('=') && final_line(l, true).is_some());
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if let Some(t) = l.strip_prefix("== ").filter(|t| !t.starts_with('=')) {
                centred(t, '=')
            } else if let Some(n) = l.strip_prefix("__ ").filter(|n| !n.starts_with('_')) {
                centred(n, '_')
            } else if platform && bare_final == Some(i) {
                centred(l.trim(), '=')
            } else {
                l.clone()
            }
        })
        .collect()
}

/// `warnings.warn(...)` under a warning: two spaces, then the call. pytest echoes the source line.
fn is_echo(line: &str) -> bool {
    line.starts_with("  ") && line.trim_start().starts_with("warnings.warn(")
}

/// A `file:line: SomethingWarning: message` line (the start of a warning block).
fn is_warning_header(line: &str) -> bool {
    location_of(line).is_some() && line.split(": ").nth(1).is_some_and(|w| w.ends_with("Warning"))
}

/// The blank line at `blank` ends a warning block: a warning header and the lines under it, with no
/// blank line in between (the run of non-blank lines directly above the blank holds one).
fn warning_block_before(rest: &[String], blank: usize) -> bool {
    rest[..blank].iter().rev().take_while(|l| !l.trim().is_empty()).any(|l| is_warning_header(l))
}

/// Whether a short summary line is one a block above already says: its test is a block's name (the
/// same test name, a class's method), the block has a `file:line:` line of the node's file, and an
/// `E` line of the block has the message. A message pytest cut short (`...`) is not matched.
fn short_line_is_in_a_block(line: &str, blocks: &[&Block]) -> bool {
    let Some((node, Some(msg))) = short_parts(line) else { return false };
    if msg.is_empty() || msg.ends_with("...") {
        return false;
    }
    let file = node.split("::").next().unwrap_or(&node);
    blocks.iter().any(|b| {
        short_names(&node, error_test_name(&b.name))
            && b.lines.iter().any(|l| location_of(l).is_some_and(|(p, _)| p == file))
            && b.lines.iter().any(|l| e_text(l) == Some(msg))
    })
}

/// Which lines of `m.rest` Normal drops: the `warnings.warn(...)` echo with the blank line before it
/// (rule 3), the short summary lines that a block above already says, and the short summary's
/// title when no line is left (rule 2). Every other line stays.
fn rest_drops(m: &Model) -> Vec<bool> {
    let rest = &m.rest;
    let mut drop = vec![false; rest.len()];
    for j in 1..rest.len() {
        if is_echo(&rest[j]) && rest[j - 1].trim().is_empty() && warning_block_before(rest, j - 1) {
            drop[j] = true;
            drop[j - 1] = true;
        }
    }
    let Some(s) = rest.iter().position(|l| section_title(l) == Some("short test summary info")) else {
        return drop;
    };
    let final_at = rest.iter().rposition(|l| final_line(l, m.dots).is_some()).unwrap_or(rest.len());
    let next_title = (s + 1..rest.len()).find(|&k| section_title(&rest[k]).is_some()).unwrap_or(rest.len());
    let end = next_title.min(final_at);
    let blocks: Vec<&Block> = m.failures.iter().chain(m.errors.iter()).collect();
    let (mut matched, mut kept) = (0, 0);
    for k in s + 1..end {
        if rest[k].trim().is_empty() {
            continue;
        }
        if short_line_is_in_a_block(&rest[k], &blocks) {
            drop[k] = true;
            matched += 1;
        } else {
            kept += 1;
        }
    }
    if matched > 0 && kept == 0 {
        drop[s] = true;
    }
    drop
}

/// The rest of the output: the lines `rest_drops` keeps, the final line without its padding, the
/// titles compact.
fn push_rest(out: &mut Vec<String>, m: &Model, drops: &[bool], platform: bool) {
    let final_at = m.rest.iter().rposition(|l| final_line(l, m.dots).is_some());
    for (k, l) in m.rest.iter().enumerate() {
        if drops[k] {
            continue;
        }
        out.push(if Some(k) == final_at { compact_final(l, platform) } else { compact_rule(l) });
    }
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let platform = has_platform(&m.header);
    let drops = rest_drops(m);
    if m.dots {
        // The default and `-q` forms: the original lines, with the progress padding collapsed,
        // the banner and the blank lines before a block header dropped (a block's trailing blank
        // is not kept by the model, so the Normal text does not keep it either).
        let offset = m.body.len() - m.rest.len();
        let collapsed: BTreeMap<usize, String> =
            m.progress_at.iter().copied().zip(m.progress.iter().map(Progress::collapsed)).collect();
        let mut out = Vec::new();
        for (i, l) in m.body[..offset].iter().enumerate() {
            if is_banner(l) {
                continue;
            }
            if let Some(c) = collapsed.get(&i) {
                out.push(c.clone());
                continue;
            }
            if l.trim().is_empty() && m.body.get(i + 1).is_some_and(|n| block_name(n).is_some()) {
                continue;
            }
            out.push(compact_rule(l));
        }
        push_rest(&mut out, m, &drops, platform);
        return out;
    }
    let mut out: Vec<String> = m.header.iter().filter(|l| !is_banner(l)).cloned().collect();
    out.push(summary_line(m));
    let of = |s: Status| -> Vec<&Entry> { m.entries.iter().filter(|e| e.status == s).collect() };
    push_group(&mut out, &of(Status::Passed));
    for (word, status) in [
        ("failed", Status::Failed),
        ("skipped", Status::Skipped),
        ("xfailed", Status::XFail),
        ("xpassed", Status::XPass),
        ("errors", Status::Error),
    ] {
        let group = of(status);
        if !group.is_empty() {
            out.push(format!("{word}: {}", group.len()));
            push_group(&mut out, &group);
        }
    }
    for (header, blocks) in [(&m.failures_header, &m.failures), (&m.errors_header, &m.errors)] {
        if let Some(h) = header {
            out.push(compact_rule(h));
            for b in blocks {
                out.push(compact_rule(&b.lines[0]));
                out.extend(b.lines[1..].iter().cloned());
            }
        }
    }
    push_rest(&mut out, m, &drops, platform);
    out
}

/// The `E` assertion lines of a block, verbatim (verbose Ultra keeps at most `ULTRA_E_LINES`).
fn assertion_lines(b: &Block) -> Vec<String> {
    b.lines.iter().filter(|l| e_text(l).is_some()).map(|l| l.trim().to_string()).collect()
}

/// The assertion of a block for the default and `-q` forms: the `E` texts without the empty
/// ones and pytest's `+  where` explanations (`E        +  where -5 = add(-2, -3)`).
fn assertion_texts(b: &Block) -> Vec<String> {
    b.lines
        .iter()
        .filter_map(|l| e_text(l))
        .filter(|t| !t.is_empty() && !t.starts_with("+  "))
        .map(String::from)
        .collect()
}

/// `path:N` of a traceback line `path.py:N: …`.
fn location_of(line: &str) -> Option<(&str, &str)> {
    let (path, rest) = line.split_once(':')?;
    let (line_no, _) = rest.split_once(':')?;
    let is_py = path.ends_with(".py") && !path.contains(' ');
    (is_py && is_digits(line_no)).then_some((path, line_no))
}

/// The location where a block's failure was raised: the last `file.py:LINE:` of its traceback.
/// With `file` (the node's own file), the last location in that file is taken, so a failure
/// raised in a helper module reports the test's line. The captured sections come after the
/// traceback and are skipped, so a `file.py:3:` inside a test's printed output is not taken.
fn location(b: &Block, file: Option<&str>) -> Option<String> {
    let traceback = b
        .lines
        .iter()
        .position(|l| l.starts_with("----- ") || l.starts_with("--- Captured"))
        .map_or(&b.lines[..], |i| &b.lines[..i]);
    let found: Vec<(&str, &str)> = traceback.iter().rev().filter_map(|l| location_of(l)).collect();
    let (path, line) = file.and_then(|f| found.iter().find(|(p, _)| *p == f)).or(found.first()).copied()?;
    Some(format!("{path}:{line}"))
}

/// The node a failure block belongs to: the failed entry it names (verbose), or the node of its
/// short summary line (default and `-q`); a collection error is its file; otherwise the block name.
fn failure_node(m: &Model, b: &Block) -> String {
    if let Some(file) = b.name.strip_prefix("ERROR collecting ") {
        return file.to_string();
    }
    let name = error_test_name(&b.name);
    m.entries
        .iter()
        .find(|e| e.status == Status::Failed && short_names(&e.node, name))
        .map(|e| e.node.clone())
        .or_else(|| m.short.iter().find(|n| short_names(n, name)).cloned())
        .unwrap_or_else(|| b.name.clone())
}

/// One failure of Ultra: `FAIL <node>  line N`, then its assertion lines, at most `ULTRA_E_LINES`.
/// `own_file` takes the location in the node's own file (the default and `-q` forms).
fn push_failure(out: &mut Vec<String>, m: &Model, b: &Block, asserts: Vec<String>, own_file: bool) {
    let node = failure_node(m, b);
    let file = node.split("::").next().unwrap_or(&node);
    let loc = location(b, own_file.then_some(file));
    out.push(crate::rewrite::ultra_head(&node, file, loc.as_deref()));
    for e in asserts.iter().take(ULTRA_E_LINES) {
        out.push(format!("  {e}"));
    }
    if asserts.len() > ULTRA_E_LINES {
        out.push(format!("  +{} lines", asserts.len() - ULTRA_E_LINES));
    }
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    if m.dots {
        // The default and `-q` forms: the final line as printed, errors first (pytest's order).
        let mut out = vec![m.final_text.clone()];
        for b in m.errors.iter().chain(m.failures.iter()) {
            push_failure(&mut out, m, b, assertion_texts(b), true);
        }
        return out;
    }
    let mut out = vec![summary_line(m)];
    for b in m.failures.iter().chain(m.errors.iter()) {
        push_failure(&mut out, m, b, assertion_lines(b), false);
    }
    out
}

// ── Facts and the decoder ────────────────────────────────────────────────────

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    // The banner is a fixed sentence, and the lines `rest_drops` names are copies of what a block
    // says: neither is a fact of its own (both sides of the oracle leave them out).
    for l in m.header.iter().filter(|l| !is_banner(l)) {
        f.insert(format!("note:{l}"));
    }
    for e in &m.entries {
        f.insert(format!("entry:{:?}|{}|{}", e.status, e.node, e.reason));
    }
    for p in &m.progress {
        let file = p.file.as_deref().unwrap_or("");
        f.insert(format!("progress:{file}|{}|{}", p.chars, p.pct.as_deref().unwrap_or("")));
    }
    if let Some(h) = &m.failures_header {
        f.insert(format!("note:{h}"));
    }
    for b in m.failures.iter().chain(m.errors.iter()) {
        f.insert(format!("block:{}", b.name));
        for l in &b.lines {
            let t = l.trim();
            if !t.is_empty() {
                f.insert(format!("blockline:{}|{t}", b.name));
            }
        }
    }
    if let Some(h) = &m.errors_header {
        f.insert(format!("note:{h}"));
    }
    let drops = rest_drops(m);
    for (k, l) in m.rest.iter().enumerate() {
        if !drops[k] {
            f.insert(format!("note:{l}"));
        }
    }
    let r = &m.result;
    f.insert(format!(
        "result:passed={}|failed={}|skipped={}|xfailed={}|xpassed={}|errors={}|warnings={}|time={}",
        r.passed, r.failed, r.skipped, r.xfailed, r.xpassed, r.errors, r.warnings, r.time
    ));
    f
}

/// A Normal rendering starts with the header, then the summary line, which
/// always names `ok:` and `fail:`. Raw output has no such line.
fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| is_summary_line(l))
}

fn is_summary_line(l: &str) -> bool {
    l.starts_with("ok: ") && l.contains(" | fail: ")
}

/// Rebuild the model from this family's Normal rendering.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    while i < lines.len() && !is_summary_line(&lines[i]) {
        m.header.push(lines[i].clone());
        i += 1;
    }
    let summary = lines.get(i)?;
    m.result = parse_summary(summary)?;
    i += 1;
    // Groups. The passed ids come first, without a heading.
    let mut status = Status::Passed;
    let mut module: Option<String> = None;
    while i < lines.len() {
        let l = &lines[i];
        if is_failures_section(l) || is_errors_section(l) || section_title(l).is_some() {
            break;
        }
        if let Some(word) = group_heading(l) {
            status = word;
            module = None;
            i += 1;
            continue;
        }
        if let Some(leaf) = l.strip_prefix("  ") {
            let file = module.clone()?;
            push_decoded_entry(&mut m, &file, leaf, status)?;
        } else if lines.get(i + 1).is_some_and(|n| n.starts_with("  ")) {
            module = Some(l.clone());
        } else {
            // A file with no ids is not a group this renderer writes.
            return None;
        }
        i += 1;
    }
    // Sections.
    while i < lines.len() {
        let l = &lines[i];
        if is_failures_section(l) && m.failures_header.is_none() {
            m.failures_header = Some(l.clone());
            i += 1;
            m.failures = decode_blocks(lines, &mut i)?;
            continue;
        }
        if is_errors_section(l) && m.errors_header.is_none() {
            m.errors_header = Some(l.clone());
            i += 1;
            m.errors = decode_blocks(lines, &mut i)?;
            continue;
        }
        break;
    }
    m.rest = lines[i..].to_vec();
    Some(m)
}

fn parse_summary(line: &str) -> Option<Result> {
    let parts: Vec<&str> = line.split(" | ").collect();
    let (time, rest) = parts.split_last()?;
    let mut r = Result { time: time.to_string(), ..Result::default() };
    if !is_elapsed(&r.time) {
        return None;
    }
    for part in rest {
        let (word, n) = part.split_once(": ")?;
        let n: usize = n.parse().ok()?;
        match word {
            "ok" => r.passed = n,
            "fail" => r.failed = n,
            "skipped" => r.skipped = n,
            "xfailed" => r.xfailed = n,
            "xpassed" => r.xpassed = n,
            "errors" => r.errors = n,
            "warnings" => r.warnings = n,
            _ => return None,
        }
    }
    Some(r)
}

fn group_heading(l: &str) -> Option<Status> {
    let (word, n) = l.split_once(": ")?;
    n.parse::<usize>().ok()?;
    match word {
        "failed" => Some(Status::Failed),
        "skipped" => Some(Status::Skipped),
        "xfailed" => Some(Status::XFail),
        "xpassed" => Some(Status::XPass),
        "errors" => Some(Status::Error),
        _ => None,
    }
}

fn push_decoded_entry(m: &mut Model, file: &str, leaf: &str, status: Status) -> Option<()> {
    // Skip, xfail and xpass ids carry their reason in parentheses after the id.
    let (name, reason) = match status {
        Status::Skipped | Status::XFail | Status::XPass if leaf.ends_with(')') => {
            match leaf.rfind(" (") {
                Some(i) => (&leaf[..i], leaf[i + 1..].to_string()),
                None => (leaf, String::new()),
            }
        }
        _ => (leaf, String::new()),
    };
    m.entries.push(Entry { node: format!("{file}::{name}"), status, reason });
    Some(())
}

fn decode_blocks(lines: &[String], i: &mut usize) -> Option<Vec<Block>> {
    read_blocks(lines, i)
}

// ── Tests of the parser itself ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const RUN: &str = "============================= test session starts ==============================
platform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0
collecting ... collected 3 items

tests/test_m.py::test_add[1-2-3] PASSED                               [ 33%]
tests/test_m.py::test_add[0-0-1] FAILED                               [ 66%]
tests/test_m.py::test_skipped SKIPPED (not yet)                       [100%]

=================================== FAILURES ===================================
_______________________________ test_add[0-0-1] ________________________________

a = 0, b = 0, want = 1

>       assert add(a, b) == want
E       assert 0 == 1

tests/test_m.py:10: AssertionError
=========================== short test summary info ============================
FAILED tests/test_m.py::test_add[0-0-1] - assert 0 == 1
=== 1 failed, 1 passed, 1 skipped in 0.12s ===
";

    /// T-304: a run of a minute or more ends with `61.07s (0:01:01)`, as pytest 8.3.5 prints it with
    /// `-v` (captured; the `rootdir` line is left out).
    #[test]
    fn a_summary_of_a_minute_or_more_is_read_with_its_clock() {
        let text = "============================= test session starts ==============================
platform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0 -- /usr/bin/python3
collecting ... collected 2 items

test_slow.py::test_takes_a_minute PASSED                                 [ 50%]
test_slow.py::test_quick PASSED                                          [100%]

========================= 2 passed in 61.07s (0:01:01) =========================
";
        let m = Pytest.parse("pytest test_slow.py", &text_lines(text)).expect("the clock form is a run time");
        assert_eq!(m.result.time, "61.07s (0:01:01)");
    }

    #[test]
    fn parses_statuses_reasons_and_blocks() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        assert_eq!(m.entries.len(), 3);
        assert_eq!(m.entries[2].status, Status::Skipped);
        assert_eq!(m.entries[2].reason, "(not yet)");
        assert_eq!(m.failures.len(), 1);
        assert_eq!(m.failures[0].name, "test_add[0-0-1]");
        assert_eq!(m.result.passed, 1);
        assert_eq!(m.result.time, "0.12s");
    }

    #[test]
    fn ultra_is_summary_then_the_assertion_and_location() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "ok: 1 | fail: 1 | skipped: 1 | 0.12s".to_string(),
                "FAIL tests/test_m.py::test_add[0-0-1]  line 10".to_string(),
                "  E       assert 0 == 1".to_string(),
            ]
        );
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_model(&text_lines(RUN)).unwrap();
        let back = decode_normal(&undo_normal(&normal_lines(&m))).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_count_that_disagrees_with_the_statuses_is_not_parsed() {
        assert!(parse_model(&text_lines(&RUN.replace("1 failed, 1 passed", "2 failed, 1 passed"))).is_none());
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
    }

    /// T-306: the default form, one failure, a `+  where` explanation, a parametrized id.
    const DOTS: &str = "============================= test session starts ==============================
platform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0
collected 3 items

tests/test_m.py .F.                                                      [100%]

=================================== FAILURES ===================================
_______________________________ test_add[0-0-1] ________________________________

>       assert add(a, b) == want
E       assert 0 == 1
E        +  where 0 = add(0, 0)

tests/test_m.py:10: AssertionError
=========================== short test summary info ============================
FAILED tests/test_m.py::test_add[0-0-1] - assert 0 == 1
======================== 1 failed, 2 passed in 0.12s ==========================
";

    #[test]
    fn progress_lines_keep_their_file_and_percentage_or_none_of_them() {
        let p = progress_line("tests/test_a.py ....  [ 66%]").unwrap();
        assert_eq!((p.file.as_deref(), p.chars.as_str(), p.pct.as_deref()), (Some("tests/test_a.py"), "....", Some("[66%]")));
        let q = progress_line("..F  [100%]").unwrap();
        assert_eq!((q.file, q.chars.as_str(), q.pct.as_deref()), (None, "..F", Some("[100%]")));
        let x = progress_line("tests/test_a.py .F").unwrap();
        assert_eq!((x.file.as_deref(), x.pct), (Some("tests/test_a.py"), None));
        assert!(progress_line("tests/test_a.txt .").is_none(), "a file must be a .py module");
        assert!(progress_line("collected 3 items").is_none());
        assert!(progress_line("").is_none());
    }

    #[test]
    fn the_collapsed_line_keeps_one_space_and_the_percentage_without_its_padding() {
        let m = parse_model(&text_lines(DOTS)).unwrap();
        assert!(normal_lines(&m).contains(&"tests/test_m.py .F. [100%]".to_string()));
        assert_eq!(decode_normal_facts(&m), facts_of(&m), "the collapsed text reads back to the same facts");
    }

    /// The Normal text's facts equal the raw's: the Normal text is undone, then read as a run.
    fn decode_normal_facts(m: &Model) -> Facts {
        facts_of(&parse_model(&undo_normal(&normal_lines(m))).expect("the Normal text is read"))
    }

    #[test]
    fn default_form_ultra_is_the_summary_then_the_failure_and_its_assertion() {
        let m = parse_model(&text_lines(DOTS)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "1 failed, 2 passed in 0.12s".to_string(),
                "FAIL tests/test_m.py::test_add[0-0-1]  line 10".to_string(),
                "  assert 0 == 1".to_string(),
            ]
        );
    }

    #[test]
    fn a_count_of_result_characters_that_disagrees_with_the_final_line_is_not_parsed() {
        assert!(parse_model(&text_lines(&DOTS.replace("1 failed, 2 passed", "2 failed, 1 passed"))).is_none());
    }

    #[test]
    fn a_short_summary_node_is_cut_before_its_message_outside_brackets() {
        assert_eq!(short_node("FAILED tests/t.py::test_it[x - y] - AssertionError: x").as_deref(), Some("tests/t.py::test_it[x - y]"));
        assert_eq!(short_node("ERROR tests/t.py::test_setup - RuntimeError").as_deref(), Some("tests/t.py::test_setup"));
        assert_eq!(short_node("PASSED tests/t.py::test_ok"), None);
    }

    #[test]
    fn a_class_method_block_name_matches_its_node() {
        assert!(short_names("tests/test_ut.py::MeanTests::test_mean", "MeanTests.test_mean"));
        assert!(short_names("tests/test_m.py::test_add[0-0-1]", "test_add[0-0-1]"));
        assert!(!short_names("tests/test_m.py::test_other", "test_add"));
    }

    #[test]
    fn a_verbose_class_method_failure_is_parsed_and_its_node_is_the_class_method() {
        // T-317: the verbose check matched a block name to its node with `::` only, so `C.test_bad`
        // never matched `tests/m.py::C::test_bad` and the run fell to the generic rendering.
        let head = format!(
            "{}\nplatform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0\ncollecting ... collected 2 items\n\n\
             tests/m.py::C::test_ok PASSED                    [ 50%]\ntests/m.py::C::test_bad FAILED                   [100%]\n\n",
            centred("test session starts", '='),
        );
        let failures = block("C.test_bad", &["", "self = <m.C object at 0x7f>", "", ">       assert 1 == 2", "E       assert 1 == 2", "", "tests/m.py:3: AssertionError"]);
        let short = format!("{}\nFAILED tests/m.py::C::test_bad - assert 1 == 2\n", centred("short test summary info", '='));
        let text = format!("{head}{}\n{failures}{short}{}\n", centred("FAILURES", '='), centred("1 failed, 1 passed in 0.01s", '='));
        let m = parse_model(&text_lines(&text)).expect("a verbose class method failure is parsed");
        let ultra = ultra_lines(&m);
        assert!(ultra.iter().any(|l| l.starts_with("FAIL tests/m.py::C::test_bad")), "{ultra:?}");
        assert!(!normal_lines(&m).is_empty());
    }

    #[test]
    fn an_assertion_drops_pytests_explanations_and_empty_lines() {
        let b = Block {
            name: "test_x".into(),
            lines: text_lines("E       assert 2 == 3\nE        +  where 2 = f()\nE         \nE         - 3\nE         + 2"),
        };
        assert_eq!(assertion_texts(&b), vec!["assert 2 == 3", "- 3", "+ 2"]);
    }

    /// A default-form run for the rules of T-310: the banner, one progress line, the failure blocks,
    /// the short summary lines and the final line. The titles are pytest's 80-column separators.
    fn run_with(progress: &str, final_counts: &str, blocks: &[String], short: &[&str]) -> String {
        let mut t = format!("{}\n", centred("test session starts", '='));
        t.push_str("platform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0\ncollected 3 items\n\n");
        t.push_str(&format!("tests/m.py {progress}  [100%]\n\n"));
        if !blocks.is_empty() {
            t.push_str(&format!("{}\n", centred("FAILURES", '=')));
            for b in blocks {
                t.push_str(b);
            }
        }
        if !short.is_empty() {
            t.push_str(&format!("{}\n", centred("short test summary info", '=')));
            for s in short {
                t.push_str(&format!("{s}\n"));
            }
        }
        t.push_str(&format!("{}\n", centred(final_counts, '=')));
        t
    }

    /// One failure block: its separator, then its lines.
    fn block(name: &str, lines: &[&str]) -> String {
        format!("{}\n{}\n", centred(name, '_'), lines.join("\n"))
    }

    fn normal_text(text: &str) -> Vec<String> {
        normal_lines(&parse_model(&text_lines(text)).expect("the run is parsed"))
    }

    fn assertion_block(name: &str, e: &str) -> String {
        block(name, &["", ">       assert x", &format!("E       {e}"), "", "tests/m.py:10: AssertionError"])
    }

    /// T-310 rule 2: a short summary line goes only when its test, its file and its message are all in
    /// a block above.
    #[test]
    fn a_short_line_a_block_says_is_dropped_with_its_title() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[assertion_block("test_add[0-0-1]", "assert 0 == 1")],
            &["FAILED tests/m.py::test_add[0-0-1] - assert 0 == 1"],
        );
        let out = normal_text(&text).join("\n");
        assert!(!out.contains("short test summary"), "{out}");
        assert!(!out.contains("FAILED tests/m.py"), "{out}");
    }

    #[test]
    fn a_collection_or_setup_error_with_no_block_stays_with_the_title() {
        let text = run_with(
            "E..",
            "1 error, 2 passed in 0.10s",
            &[],
            &["ERROR tests/m.py::test_setup - RuntimeError: boom"],
        );
        let out = normal_text(&text);
        assert!(out.contains(&"== short test summary info".to_string()), "{out:?}");
        assert!(out.contains(&"ERROR tests/m.py::test_setup - RuntimeError: boom".to_string()), "{out:?}");
    }

    #[test]
    fn tb_no_has_no_blocks_so_the_whole_section_stays() {
        let text = run_with(".F.", "1 failed, 2 passed in 0.12s", &[], &["FAILED tests/m.py::test_m - assert 0 == 1"]);
        let out = normal_text(&text);
        assert!(out.contains(&"FAILED tests/m.py::test_m - assert 0 == 1".to_string()), "{out:?}");
    }

    #[test]
    fn a_message_pytest_cut_short_stays() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[assertion_block("test_m", "assert 0 == 1")],
            &["FAILED tests/m.py::test_m - assert 0 == 1..."],
        );
        assert!(normal_text(&text).contains(&"FAILED tests/m.py::test_m - assert 0 == 1...".to_string()));
    }

    #[test]
    fn a_parametrized_id_with_spaces_and_a_dash_in_its_brackets_is_matched_whole() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[assertion_block("test_it[x - y]", "AssertionError: x")],
            &["FAILED tests/m.py::test_it[x - y] - AssertionError: x"],
        );
        assert!(!normal_text(&text).join("\n").contains("FAILED tests/m.py"));
    }

    #[test]
    fn a_class_method_is_matched_by_its_dotted_block_name() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[assertion_block("Cls.test_m", "AssertionError: 3.0 != 4")],
            &["FAILED tests/m.py::Cls::test_m - AssertionError: 3.0 != 4"],
        );
        assert!(!normal_text(&text).join("\n").contains("FAILED tests/m.py"));
    }

    #[test]
    fn the_same_name_in_two_files_matches_inside_its_own_block_only() {
        let a = block("test_m", &["", "tests/a.py:3: AssertionError", "E       assert 1 == 2"]);
        let b = block("test_m", &["", "tests/b.py:7: AssertionError", "E       assert 3 == 4"]);
        let text = run_with(
            "FF.",
            "2 failed, 1 passed in 0.12s",
            &[a, b],
            &["FAILED tests/b.py::test_m - assert 3 == 4", "FAILED tests/a.py::test_m - assert 3 == 4"],
        );
        let out = normal_text(&text);
        assert!(!out.contains(&"FAILED tests/b.py::test_m - assert 3 == 4".to_string()), "{out:?}");
        assert!(out.contains(&"FAILED tests/a.py::test_m - assert 3 == 4".to_string()), "{out:?}");
    }

    #[test]
    fn a_long_assertion_is_matched_by_its_first_e_line_and_its_lines_stay() {
        let long = block(
            "test_long",
            &[
                "",
                "E       assert [1, 2] == [1, 3]",
                "E         At index 1 diff: 2 != 3",
                "E         Full diff:",
                "E         - [1, 3]",
                "E         + [1, 2]",
                "",
                "tests/m.py:10: AssertionError",
            ],
        );
        let text = run_with(".F.", "1 failed, 2 passed in 0.12s", &[long], &["FAILED tests/m.py::test_long - assert [1, 2] == [1, 3]"]);
        let out = normal_text(&text);
        assert!(!out.iter().any(|l| l.starts_with("FAILED ")), "{out:?}");
        assert!(out.contains(&"E         At index 1 diff: 2 != 3".to_string()), "{out:?}");
    }

    #[test]
    fn xfail_and_skip_lines_stay_with_the_title_and_the_failure_goes() {
        let text = run_with(
            "Fsx.",
            "1 failed, 1 passed, 1 skipped, 1 xfailed in 0.12s",
            &[assertion_block("test_m", "assert 0 == 1")],
            &[
                "FAILED tests/m.py::test_m - assert 0 == 1",
                "SKIPPED [1] tests/m.py:3: not ready",
                "XFAIL tests/m.py::test_k - known bug",
            ],
        );
        let out = normal_text(&text);
        assert!(out.contains(&"== short test summary info".to_string()), "{out:?}");
        assert!(out.contains(&"SKIPPED [1] tests/m.py:3: not ready".to_string()), "{out:?}");
        assert!(out.contains(&"XFAIL tests/m.py::test_k - known bug".to_string()), "{out:?}");
        assert!(!out.iter().any(|l| l.starts_with("FAILED ")), "{out:?}");
    }

    /// T-310 rule 3: the echo and the blank before it go only after a warning block.
    #[test]
    fn the_warnings_echo_goes_after_a_warning_block() {
        let mut text = run_with(".F.", "1 failed, 2 passed in 0.12s", &[], &[]);
        text.push_str("\n/x/plugin.py:208: PytestDeprecationWarning: The thing is old.\n\n  warnings.warn(PytestDeprecationWarning(x))\n");
        let out = normal_text(&text);
        assert!(out.contains(&"/x/plugin.py:208: PytestDeprecationWarning: The thing is old.".to_string()), "{out:?}");
        assert!(!out.iter().any(|l| l.contains("warnings.warn(")), "{out:?}");
    }

    /// The same text after a line that is not a warning block (test output) stays.
    #[test]
    fn a_warnings_warn_line_under_no_warning_block_stays() {
        let mut text = run_with(".F.", "1 failed, 2 passed in 0.12s", &[], &[]);
        text.push_str("captured line from the test\n\n  warnings.warn(x)\n");
        let out = normal_text(&text);
        assert!(out.contains(&"  warnings.warn(x)".to_string()), "{out:?}");
    }

    /// T-310 rule 1: the banner goes, `=== X ===` becomes `== X`, `____ X ____` becomes `__ X`, and
    /// the final line loses its padding; the rest of the lines stay verbatim.
    #[test]
    fn the_rules_of_the_titles_and_the_final_line() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[assertion_block("test_m", "assert 0 == 1")],
            &["FAILED tests/m.py::test_m - assert 0 == 1"],
        );
        assert_eq!(
            normal_text(&text),
            vec![
                "platform linux -- Python 3.8.10, pytest-8.3.5, pluggy-1.5.0".to_string(),
                "collected 3 items".to_string(),
                String::new(),
                "tests/m.py .F. [100%]".to_string(),
                String::new(),
                "== FAILURES".to_string(),
                "__ test_m".to_string(),
                String::new(),
                ">       assert x".to_string(),
                "E       assert 0 == 1".to_string(),
                String::new(),
                "tests/m.py:10: AssertionError".to_string(),
                "1 failed, 2 passed in 0.12s".to_string(),
            ]
        );
    }

    /// T-310 rule 1, the `_ _ _` separator inside a traceback is not a title: it stays verbatim.
    #[test]
    fn a_chained_traceback_separator_stays() {
        let text = run_with(
            ".F.",
            "1 failed, 2 passed in 0.12s",
            &[block("test_m", &["", "_ _ _ _ _ _ _ _", "tests/m.py:10: AssertionError"])],
            &[],
        );
        assert!(normal_text(&text).contains(&"_ _ _ _ _ _ _ _".to_string()));
    }

    /// T-310 rule 1 and S5: a title pytest drew at another width (COLUMNS set) is not compacted,
    /// because the undo would not give it back; a title wider than 80 keeps one character a side.
    #[test]
    fn a_title_at_another_width_is_kept_and_a_wide_title_keeps_one_character_a_side() {
        let wide_100 = format!("{} FAILURES {}", "=".repeat(45), "=".repeat(45));
        assert_eq!(wide_100.len(), 100);
        assert_eq!(compact_rule(&wide_100), wide_100, "a title at 100 columns is not undone at 80");
        assert_eq!(compact_rule(&centred("FAILURES", '=')), "== FAILURES");
        // A title wider than 80 columns gets one character a side; the parser reads a section title
        // only with `===` on both sides, so such a line is kept as it is (lossless, not compacted).
        let long = "x".repeat(90);
        let line = centred(&long, '=');
        assert_eq!(line, format!("= {long} ="), "one character a side when the title is wider than 80");
        assert_eq!(compact_rule(&line), line);
    }

    /// S5: the undo gives the separator lines back at 80 columns.
    #[test]
    fn undo_gives_pytests_separator_lines_back() {
        let lines = text_lines("platform linux -- Python 3.8.10\n== FAILURES\n__ test_m\n3 failed, 2 passed in 0.12s");
        let back = undo_normal(&lines);
        assert_eq!(back[1], centred("FAILURES", '='));
        assert_eq!(back[2], centred("test_m", '_'));
        assert_eq!(back[3], centred("3 failed, 2 passed in 0.12s", '='));
        assert_eq!(back[1].chars().count(), 80);
    }

    #[test]
    fn matches_pytest_commands() {
        assert!(Pytest.matches("pytest -v"));
        assert!(Pytest.matches("python3 -m pytest tests/ -v"));
        assert!(Pytest.matches("uv run pytest -v"));
        assert!(!Pytest.matches("grep pytest log.txt"));
        assert!(!Pytest.matches("cargo test"));
    }
}
