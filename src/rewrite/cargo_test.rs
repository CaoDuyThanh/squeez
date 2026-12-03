//! `cargo test` (`docs/command-formats.md` section 2.1): the reference family.
//!
//! One parser (libtest output, several suites), two renderers:
//!
//! - Normal: `build:` line, then per suite `suite:`, the `ok:` group, the
//!   `failed:` group, the `ignored:` group (when non-zero; an ignored test's reason
//!   follows its name as `  name  # reason`), the `output:` block
//!   (lines a test printed, each indented by two spaces, when there are any), every
//!   failure block verbatim, `finished <t>`. Test names are grouped by module and
//!   sorted. The cargo footer lines are kept verbatim at the end.
//! - Ultra: one summary line `ok: N | fail: M | ignored: I | T`, then per failure
//!   `FAIL <name>  <file:line:col>` and its message (first line plus up to seven
//!   more). Passing and ignored names are dropped.
//!
//! The parser fails closed: any line it does not recognise in a suite makes
//! `parse` return `None`, and the caller renders the generic fallback. A compile
//! error before the first suite is such a line.
//!
//! `facts` works on raw output and on this family's Normal output: a Normal
//! text is recognised by its `suite:` lines and decoded back into a `Model`,
//! so the oracle compares the same fact set on both sides.

use super::columns::{counted, elapsed_seconds, is_elapsed};
use super::generic::{ULTRA_MESSAGE_LINES};
use std::collections::BTreeMap;

use crate::rewrite::{Facts, Rewriter};


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Failed,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    pub name: String,
    pub status: Status,
    /// The reason an ignored test gives (`#[ignore = "needs network"]`), after `ignored, ` in libtest's
    /// line. Only ignored tests have one (T-309).
    pub reason: Option<String>,
}

/// The status word of a test line: `ok`, `FAILED`, `ignored`, or `ignored, <reason>` (T-309).
fn parse_status_word(word: &str) -> Option<(Status, Option<String>)> {
    match word {
        "ok" => Some((Status::Ok, None)),
        "FAILED" => Some((Status::Failed, None)),
        "ignored" => Some((Status::Ignored, None)),
        _ => {
            let reason = word.strip_prefix("ignored, ")?;
            (!reason.is_empty()).then(|| (Status::Ignored, Some(reason.to_string())))
        }
    }
}

/// One failing test: its name and the output block libtest printed for it,
/// verbatim (`---- name stdout ----` header excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub name: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Totals {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub measured: usize,
    pub filtered: usize,
    /// The time as printed, e.g. `0.00s`.
    pub finished: String,
}

/// One line a test printed inside a suite (T-304).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stray {
    /// The number of the suite's test lines before this line.
    pub after: usize,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Suite {
    /// `unittests src/lib.rs (target/debug/deps/ct-…)`, `tests/it.rs (…)`,
    /// `Doc-tests ct`.
    pub label: String,
    pub tests: Vec<Test>,
    pub failures: Vec<Failure>,
    pub totals: Totals,
    /// Lines the tests printed (a child process writes straight to stdout, which libtest does not
    /// capture), in order, with how many tests came before each (T-304).
    pub output: Vec<Stray>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Build {
    /// Every `Compiling` entry, in order, as printed: `libc v0.2.183`,
    /// `squeez v1.50.0 (/path/to/squeez)`. Empty when cargo reused the build.
    pub compiling: Vec<String>,
    /// Every `Downloaded` entry, in order: `libc v0.2.183`.
    pub downloaded: Vec<String>,
    /// `test [unoptimized + debuginfo]`.
    pub profile: Option<String>,
    /// `0.14s`.
    pub time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    pub build: Build,
    /// Build output before the first suite that is neither cargo's progress
    /// lines nor the build summary (warnings, for example), verbatim.
    pub notes: Vec<String>,
    pub suites: Vec<Suite>,
    /// Cargo's trailing lines after the last suite (`error: test failed, …`).
    pub footer: Vec<String>,
}

pub struct CargoTest;

impl Rewriter for CargoTest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "cargo_test"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let Some(i) = words.iter().position(|w| *w == "cargo" || w.ends_with("/cargo")) else {
            return false;
        };
        words
            .iter()
            .skip(i + 1)
            .find(|w| !w.starts_with('+'))
            .is_some_and(|w| *w == "test")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_model(lines)
    }

    fn normal(&self, model: &Model) -> Vec<String> {
        normal_lines(model)
    }

    fn ultra(&self, model: &Model) -> Vec<String> {
        ultra_lines(model)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let model = if is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

// ── Parsing (raw libtest output) ─────────────────────────────────────────────

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut cur: Option<Suite> = None;
    let mut seen_suite = false;
    // Per suite: the `failures:` headers seen so far. The first opens the
    // failure blocks; the second opens the name list, which repeats the names.
    let mut failures_headers = 0usize;
    let mut in_blocks = false;
    let mut in_list = false;
    let mut block: Option<usize> = None;
    // Blank lines inside a suite, not yet known to be the test's output or cargo's separators.
    let mut pending_blank = 0usize;
    // A test whose status line a child process cut: `test x ... ` was written, the child's line came
    // in between, and the status word is on the next line (T-304).
    let mut pending: Option<String> = None;

    for raw in lines {
        let t = raw.trim();
        let Some(s) = cur.as_mut() else {
            // Between suites, or before the first one.
            if t.is_empty() {
                continue;
            }
            if let Some(rest) = t.strip_prefix("Running ") {
                cur = Some(new_suite(rest));
                seen_suite = true;
                failures_headers = 0;
                in_blocks = false;
                in_list = false;
                block = None;
                continue;
            }
            if t.starts_with("Doc-tests ") {
                cur = Some(new_suite(t));
                seen_suite = true;
                failures_headers = 0;
                in_blocks = false;
                in_list = false;
                block = None;
                continue;
            }
            if seen_suite {
                // Cargo's footer: `error: …` lines, and the indented names that
                // follow them (`` `--test it` ``).
                let footer_line = t.starts_with("error") || t.starts_with("warning");
                let footer_continuation = raw.starts_with(' ') && !m.footer.is_empty();
                if footer_line || footer_continuation {
                    m.footer.push(raw.clone());
                    continue;
                }
                return None;
            }
            if let Some(rest) = t.strip_prefix("Compiling ") {
                m.build.compiling.push(rest.trim().to_string());
                continue;
            }
            if let Some(rest) = t.strip_prefix("Downloaded ") {
                m.build.downloaded.push(rest.trim().to_string());
                continue;
            }
            if let Some(rest) = t.strip_prefix("Finished ") {
                match parse_finished(rest) {
                    Some((profile, time)) => {
                        m.build.profile = Some(profile);
                        m.build.time = Some(time);
                    }
                    None => m.notes.push(raw.clone()),
                }
                continue;
            }
            // A compile error stops the test run: the generic path renders it.
            if t.starts_with("error") {
                return None;
            }
            m.notes.push(raw.clone());
            continue;
        };

        if t.is_empty() {
            if let (true, Some(b)) = (in_blocks, block) {
                s.failures[b].lines.push(String::new());
            } else if !in_list {
                pending_blank += 1;
            }
            continue;
        }
        if let Some(name) = pending.take() {
            // Any other line: the status is not where libtest puts it, so the run is not parsed.
            let (status, reason) = parse_status_word(t)?;
            s.tests.push(Test { name, status, reason });
            continue;
        }
        if let Some(rest) = t.strip_prefix("running ") {
            if rest.ends_with(" tests") || rest.ends_with(" test") {
                pending_blank = 0;
                continue;
            }
        }
        if t.starts_with("test result: ") {
            s.totals = parse_result(t)?;
            let done = cur.take()?;
            pending_blank = 0;
            m.suites.push(done);
            in_blocks = false;
            in_list = false;
            block = None;
            continue;
        }
        if t == "failures:" {
            failures_headers += 1;
            pending_blank = 0;
            if failures_headers == 1 {
                in_blocks = true;
            } else {
                in_blocks = false;
                in_list = true;
                block = None;
            }
            continue;
        }
        if in_list {
            continue;
        }
        if in_blocks && t.starts_with("---- ") && t.ends_with(" stdout ----") {
            let name = &t[5..t.len() - " stdout ----".len()];
            s.failures.push(Failure { name: name.to_string(), lines: Vec::new() });
            block = Some(s.failures.len() - 1);
            continue;
        }
        if in_blocks {
            let b = block?;
            s.failures[b].lines.push(raw.clone());
            continue;
        }
        if let Some(rest) = t.strip_prefix("test ") {
            if let Some((name, word)) = rest.rsplit_once(" ... ") {
                if let Some((status, reason)) = parse_status_word(word) {
                    pending_blank = 0;
                    s.tests.push(Test { name: name.to_string(), status, reason });
                    continue;
                }
            }
            // No status word: a child process wrote in the middle of the line. The text is its output,
            // and the status is on a later line.
            if let Some((name, output)) = rest.split_once(" ... ") {
                pending_blank = 0;
                s.output.push(Stray { after: s.tests.len(), line: output.to_string() });
                pending = Some(name.to_string());
                continue;
            }
        }
        // Any other line inside a suite is the test's own output: a child process or a print.
        // Cargo's and the compiler's diagnostics are not output, so they still refuse the run.
        if is_diagnostic(t) {
            return None;
        }
        // Blank lines between two output lines are output too; the ones around the suite are not.
        for _ in 0..std::mem::take(&mut pending_blank) {
            if !s.output.is_empty() {
                s.output.push(Stray { after: s.tests.len(), line: String::new() });
            }
        }
        s.output.push(Stray { after: s.tests.len(), line: raw.clone() });
        continue;
    }

    if cur.is_some() || m.suites.is_empty() {
        return None;
    }
    for s in &mut m.suites {
        for f in &mut s.failures {
            trim_blank_edges(&mut f.lines);
        }
        check_suite(s)?;
    }
    if !m.build_is_consistent() {
        return None;
    }
    Some(m)
}

impl Model {
    fn build_is_consistent(&self) -> bool {
        match &self.build.time {
            Some(t) => is_elapsed(t),
            None => true,
        }
    }
}

fn new_suite(label: &str) -> Suite {
    Suite { label: label.trim().to_string(), ..Suite::default() }
}

/// `` `test` profile [unoptimized + debuginfo] target(s) in 0.14s `` →
/// (`test [unoptimized + debuginfo]`, `0.14s`).
fn parse_finished(rest: &str) -> Option<(String, String)> {
    let rest = rest.strip_prefix('`')?;
    let (name, after) = rest.split_once("` profile ")?;
    let (bracket, time) = after.split_once(" target(s) in ")?;
    Some((format!("{name} {bracket}"), time.trim().to_string()))
}

/// `test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out;
/// finished in 0.00s`
fn parse_result(t: &str) -> Option<Totals> {
    let rest = t.strip_prefix("test result: ")?;
    let (_status, body) = rest.split_once(". ")?;
    let mut tot = Totals::default();
    for part in body.split(';') {
        let p = part.trim();
        if let Some(n) = p.strip_suffix(" passed") {
            tot.passed = n.parse().ok()?;
        } else if let Some(n) = p.strip_suffix(" failed") {
            tot.failed = n.parse().ok()?;
        } else if let Some(n) = p.strip_suffix(" ignored") {
            tot.ignored = n.parse().ok()?;
        } else if let Some(n) = p.strip_suffix(" measured") {
            tot.measured = n.parse().ok()?;
        } else if let Some(n) = p.strip_suffix(" filtered out") {
            tot.filtered = n.parse().ok()?;
        } else if let Some(time) = p.strip_prefix("finished in ") {
            tot.finished = time.to_string();
        } else {
            return None;
        }
    }
    if !is_elapsed(&tot.finished) {
        return None;
    }
    Some(tot)
}

/// The counts printed in the result line must match the test lines, and every
/// failure block must belong to a failed test. Otherwise nothing is guessed.
fn check_suite(s: &Suite) -> Option<()> {
    let count = |st: Status| s.tests.iter().filter(|t| t.status == st).count();
    if s.totals.passed != count(Status::Ok)
        || s.totals.failed != count(Status::Failed)
        || s.totals.ignored != count(Status::Ignored)
    {
        return None;
    }
    for f in &s.failures {
        let failed = s
            .tests
            .iter()
            .any(|t| t.status == Status::Failed && t.name == f.name);
        if !failed {
            return None;
        }
    }
    Some(())
}

fn trim_blank_edges(lines: &mut Vec<String>) {
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
}

// ── Normal rendering ─────────────────────────────────────────────────────────

pub fn normal_lines(m: &Model) -> Vec<String> {
    // Build output that is not cargo's build summary (`info:` lines from
    // rustup, `Updating` and `Downloading` headers, warnings) stays verbatim,
    // in its own order, ahead of the summary lines it precedes.
    let mut out: Vec<String> = m.notes.clone();
    if !m.build.downloaded.is_empty() {
        out.push(format!("downloaded: {}", m.build.downloaded.join(", ")));
    }
    if let Some(line) = build_line(&m.build) {
        out.push(line);
    }
    for s in &m.suites {
        out.push(format!("suite: {}", s.label));
        push_group(&mut out, "ok", s, Status::Ok);
        push_group(&mut out, "failed", s, Status::Failed);
        if s.totals.ignored > 0 {
            push_group(&mut out, "ignored", s, Status::Ignored);
        }
        if s.totals.measured > 0 {
            out.push(format!("measured: {}", s.totals.measured));
        }
        if s.totals.filtered > 0 {
            out.push(format!("filtered: {}", s.totals.filtered));
        }
        if !s.output.is_empty() {
            // The lines a test printed, in order, each indented by two spaces (the entry's layout);
            // the indentation is what tells the block's end when the decoder reads it back.
            out.push("output:".to_string());
            out.extend(s.output.iter().map(|o| format!("  {}", o.line)));
        }
        for f in &s.failures {
            out.push(format!("---- {} ----", f.name));
            out.extend(f.lines.iter().cloned());
        }
        out.push(format!("finished {}", s.totals.finished));
    }
    if m.suites.len() > 1 {
        out.push(summary_line(m, "total: "));
    }
    out.extend(m.footer.iter().cloned());
    out
}

/// `build: libc v0.2.183, squeez v1.50.0 (/path) | test [unoptimized + debuginfo] | 10.03s`
/// Every compiled crate is listed, in order, with its version and path.
fn build_line(b: &Build) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if !b.compiling.is_empty() {
        parts.push(b.compiling.join(", "));
    }
    parts.extend(b.profile.iter().cloned());
    parts.extend(b.time.iter().cloned());
    (!parts.is_empty()).then(|| format!("build: {}", parts.join(" | ")))
}

/// One heading (`ok: N`), then the names grouped by module: a module line, then
/// its leaves indented by two spaces. Top-level names (no `::`) come first,
/// unindented. Everything is sorted.
fn push_group(out: &mut Vec<String>, word: &str, s: &Suite, status: Status) {
    let mut tests: Vec<&Test> = s.tests.iter().filter(|t| t.status == status).collect();
    tests.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    out.push(format!("{word}: {}", tests.len()));
    // An ignored test's reason follows its name: two spaces, `# `, the reason (T-309).
    let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for t in tests {
        let reason = t.reason.as_ref().map_or(String::new(), |r| format!("  # {r}"));
        match t.name.rsplit_once("::") {
            Some((module, leaf)) => groups.entry(module).or_default().push(format!("{leaf}{reason}")),
            None => groups.entry("").or_default().push(format!("{}{reason}", t.name)),
        }
    }
    for (module, leaves) in groups {
        if module.is_empty() {
            out.extend(leaves);
        } else {
            out.push(module.to_string());
            out.extend(leaves.into_iter().map(|l| format!("  {l}")));
        }
    }
}

/// `ok: N | fail: M | ignored: I | 0.14s`, with the zero counters left out
/// (`ok` and `fail` are always shown). `prefix` is `""` (the Ultra summary) or
/// `total: ` (Normal's line after several suites).
fn summary_line(m: &Model, prefix: &str) -> String {
    let normal_totals = !prefix.is_empty();
    let t = totals_of(m);
    // Normal's totals line is `total: ok 120 | fail: 0 | 3.2s` (no colon after
    // `ok`); Ultra's summary is `ok: 120 | fail: 0 | 3.2s`.
    let ok = if prefix.is_empty() {
        format!("ok: {}", t.passed)
    } else {
        format!("ok {}", t.passed)
    };
    let mut parts = vec![ok, format!("fail: {}", t.failed)];
    if t.ignored > 0 {
        parts.push(format!("ignored: {}", t.ignored));
    }
    // Ultra keeps ok, fail, ignored and the time: `measured` and `filtered out`
    // are noise there. Normal's totals keep them when non-zero.
    if normal_totals && t.measured > 0 {
        parts.push(format!("measured: {}", t.measured));
    }
    if normal_totals && t.filtered > 0 {
        parts.push(format!("filtered: {}", t.filtered));
    }
    parts.push(format!("{:.2}s", t.secs));
    format!("{prefix}{}", parts.join(" | "))
}

struct Sum {
    passed: usize,
    failed: usize,
    ignored: usize,
    measured: usize,
    filtered: usize,
    secs: f64,
}

fn totals_of(m: &Model) -> Sum {
    let mut sum = Sum { passed: 0, failed: 0, ignored: 0, measured: 0, filtered: 0, secs: 0.0 };
    for s in &m.suites {
        sum.passed += s.totals.passed;
        sum.failed += s.totals.failed;
        sum.ignored += s.totals.ignored;
        sum.measured += s.totals.measured;
        sum.filtered += s.totals.filtered;
        sum.secs += elapsed_seconds(&s.totals.finished).unwrap_or(0.0);
    }
    sum
}

// ── Ultra rendering ──────────────────────────────────────────────────────────

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let mut out = vec![summary_line(m, "")];
    for s in &m.suites {
        for f in &s.failures {
            let (loc, msg) = failure_message(f);
            out.push(match loc {
                Some(loc) => format!("FAIL {}  {}", f.name, loc),
                None => format!("FAIL {}", f.name),
            });
            for line in msg.iter().take(ULTRA_MESSAGE_LINES) {
                out.push(format!("  {line}"));
            }
            if msg.len() > ULTRA_MESSAGE_LINES {
                out.push(format!("  +{}", counted(msg.len() - ULTRA_MESSAGE_LINES, "line", "lines")));
            }
            for o in s.output.iter().filter(|o| next_to_failure(s, o) == Some(f.name.as_str())) {
                out.push(format!("  output: {}", o.line));
            }
        }
    }
    out
}

/// The failed test a line of a test's output sits next to: the test before it, else the one after
/// it (T-304). Ultra keeps such a line; any other is dropped.
fn next_to_failure<'a>(s: &'a Suite, o: &Stray) -> Option<&'a str> {
    let before = o.after.checked_sub(1).and_then(|k| s.tests.get(k));
    let after = s.tests.get(o.after);
    [before, after].into_iter().flatten().find(|t| t.status == Status::Failed).map(|t| t.name.as_str())
}

/// The `file:line:col` of the panic, and the message after it: trimmed, the
/// libtest `note: run with` hint dropped, and a `left:`/`right:` pair joined on
/// one line.
fn failure_message(f: &Failure) -> (Option<String>, Vec<String>) {
    let panic_at = f.lines.iter().position(|l| l.contains("panicked at "));
    let loc = panic_at.and_then(|i| {
        let rest = f.lines[i].split_once("panicked at ")?.1;
        Some(rest.trim_end_matches(':').trim().to_string())
    });
    let body: &[String] = match panic_at {
        Some(i) => &f.lines[i + 1..],
        None => &f.lines[..],
    };
    let mut msg = Vec::new();
    let mut it = body
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with("note: run with"))
        .peekable();
    while let Some(line) = it.next() {
        if line.starts_with("left: ") {
            if let Some(next) = it.peek().copied() {
                if next.starts_with("right: ") {
                    msg.push(format!("{line} | {next}"));
                    it.next();
                    continue;
                }
            }
        }
        msg.push(line.to_string());
    }
    (loc, msg)
}

// ── Facts (the oracle) ───────────────────────────────────────────────────────

fn status_word(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Failed => "failed",
        Status::Ignored => "ignored",
    }
}

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    for c in &m.build.compiling {
        f.insert(format!("build:compiling:{c}"));
    }
    for d in &m.build.downloaded {
        f.insert(format!("build:downloaded:{d}"));
    }
    if let Some(p) = &m.build.profile {
        f.insert(format!("build:profile:{p}"));
    }
    if let Some(t) = &m.build.time {
        f.insert(format!("build:time:{t}"));
    }
    for n in &m.notes {
        f.insert(format!("note:{n}"));
    }
    for s in &m.suites {
        let l = &s.label;
        f.insert(format!("suite:{l}"));
        for t in &s.tests {
            f.insert(format!("test:{l}|{}|{}|{}", status_word(t.status), t.name, t.reason.as_deref().unwrap_or("")));
        }
        for (k, o) in s.output.iter().enumerate() {
            f.insert(format!("output:{l}|{k}|{}", o.line));
        }
        let t = &s.totals;
        f.insert(format!(
            "result:{l}|passed={}|failed={}|ignored={}|measured={}|filtered={}|finished={}",
            t.passed, t.failed, t.ignored, t.measured, t.filtered, t.finished
        ));
        for fl in &s.failures {
            f.insert(format!("fail:{l}|{}", fl.name));
            for line in &fl.lines {
                let t = line.trim();
                if !t.is_empty() {
                    f.insert(format!("failline:{l}|{}|{t}", fl.name));
                }
            }
        }
    }
    for l in &m.footer {
        f.insert(format!("footer:{l}"));
    }
    f
}

/// A Normal rendering starts with `suite:`, or with the `build:` line when the
/// build had one; raw cargo output has neither at the start of a line.
fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| l.starts_with("suite: ") || l.starts_with("build: "))
}

/// Rebuild the model from this family's Normal rendering. The inverse of
/// `normal_lines` on every shape the renderer produces; anything else is `None`.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    while i < lines.len() && !lines[i].starts_with("suite: ") {
        let l = &lines[i];
        if let Some(rest) = l.strip_prefix("build: ") {
            // Only the build line's fields: the downloads line may come first.
            let b = decode_build_line(rest)?;
            m.build.compiling = b.compiling;
            m.build.profile = b.profile;
            m.build.time = b.time;
        } else if let Some(rest) = l.strip_prefix("downloaded: ") {
            m.build.downloaded = rest.split(", ").map(str::to_string).collect();
        } else {
            m.notes.push(l.clone());
        }
        i += 1;
    }
    while i < lines.len() {
        let l = &lines[i];
        if let Some(label) = l.strip_prefix("suite: ") {
            i += 1;
            let mut s = Suite { label: label.to_string(), ..Suite::default() };
            let mut group: Option<Status> = None;
            let mut module = String::new();
            let mut headings: BTreeMap<&str, usize> = BTreeMap::new();
            loop {
                let l = lines.get(i)?;
                if let Some(rest) = l.strip_prefix("finished ") {
                    s.totals.finished = rest.to_string();
                    i += 1;
                    break;
                }
                if is_block_header(l) {
                    let name = l[5..l.len() - 5].to_string();
                    i += 1;
                    let mut block = Vec::new();
                    while let Some(bl) = lines.get(i) {
                        if bl.starts_with("finished ") || is_block_header(bl) {
                            break;
                        }
                        block.push(bl.clone());
                        i += 1;
                    }
                    s.failures.push(Failure { name, lines: block });
                    continue;
                }
                if l == "output:" {
                    // The block runs to the first line that is neither indented nor blank: the failure
                    // blocks and `finished` always follow it unindented. A blank output line was cleaned
                    // to an empty line.
                    i += 1;
                    while let Some(o) = lines.get(i) {
                        let text = match o.strip_prefix("  ") {
                            Some(text) => text,
                            None if o.is_empty() => "",
                            None => break,
                        };
                        s.output.push(Stray { after: 0, line: text.to_string() });
                        i += 1;
                    }
                    continue;
                }
                if let Some((word, n)) = heading(l) {
                    group = match word {
                        "ok" => Some(Status::Ok),
                        "failed" => Some(Status::Failed),
                        "ignored" => Some(Status::Ignored),
                        "measured" => {
                            s.totals.measured = n;
                            None
                        }
                        "filtered" => {
                            s.totals.filtered = n;
                            None
                        }
                        _ => return None,
                    };
                    if group.is_some() {
                        headings.insert(word_key(word), n);
                    }
                    module.clear();
                    i += 1;
                    continue;
                }
                let status = group?;
                if let Some(leaf) = l.strip_prefix("  ") {
                    if module.is_empty() {
                        return None;
                    }
                    let (leaf, reason) = split_reason(leaf, status);
                    s.tests.push(Test { name: format!("{module}::{leaf}"), status, reason });
                } else if lines.get(i + 1).is_some_and(|n| n.starts_with("  ")) {
                    module = l.clone();
                } else {
                    let (name, reason) = split_reason(l, status);
                    s.tests.push(Test { name, status, reason });
                }
                i += 1;
            }
            let count = |st: Status| s.tests.iter().filter(|t| t.status == st).count();
            s.totals.passed = count(Status::Ok);
            s.totals.failed = count(Status::Failed);
            s.totals.ignored = count(Status::Ignored);
            for (word, n) in headings {
                let want = match word {
                    "ok" => s.totals.passed,
                    "failed" => s.totals.failed,
                    _ => s.totals.ignored,
                };
                if n != want {
                    return None;
                }
            }
            m.suites.push(s);
            continue;
        }
        if l.starts_with("total: ") {
            i += 1;
            continue;
        }
        m.footer.push(l.clone());
        i += 1;
    }
    if m.suites.is_empty() {
        return None;
    }
    Some(m)
}

/// The inverse of `build_line`: the crate list (optional), then the profile and
/// the time (both optional, the time last).
fn decode_build_line(rest: &str) -> Option<Build> {
    let parts: Vec<&str> = rest.split(" | ").collect();
    let mut build = Build::default();
    let (crates, tail): (Option<&str>, Vec<&str>) = match parts.as_slice() {
        [a, b, c] => (Some(*a), vec![*b, *c]),
        [a, b] if is_elapsed(b) => (None, vec![*a, *b]),
        [a, b] => (Some(*a), vec![*b]),
        [a] if is_elapsed(a) => (None, vec![*a]),
        [a] => (Some(*a), vec![]),
        _ => return None,
    };
    if let Some(list) = crates {
        build.compiling = list.split(", ").map(str::to_string).collect();
    }
    match tail.as_slice() {
        [] => {}
        [profile] => build.profile = Some(profile.to_string()),
        [profile, time] => {
            build.profile = Some(profile.to_string());
            build.time = Some(time.to_string());
        }
        _ => return None,
    }
    Some(build)
}


/// The name and the reason of a line of the ignored group: `name  # reason` (T-309). Only that group
/// carries reasons, and a test name has no spaces, so the first `  # ` is the separator.
fn split_reason(text: &str, status: Status) -> (String, Option<String>) {
    match text.split_once("  # ") {
        Some((name, reason)) if status == Status::Ignored && !reason.is_empty() => {
            (name.to_string(), Some(reason.to_string()))
        }
        _ => (text.to_string(), None),
    }
}

fn word_key(word: &str) -> &'static str {
    match word {
        "ok" => "ok",
        "failed" => "failed",
        _ => "ignored",
    }
}

/// A line of the compiler's or cargo's own diagnostics (not a test's output).
fn is_diagnostic(t: &str) -> bool {
    t.starts_with("error") || t.starts_with("warning") || t.starts_with("note:")
}

fn is_block_header(l: &str) -> bool {
    l.starts_with("---- ") && l.ends_with(" ----") && l.len() > 10
}

/// `ok: 3`, `failed: 0`, `ignored: 1`, `measured: 2`, `filtered: 4`.
fn heading(l: &str) -> Option<(&str, usize)> {
    let (word, n) = l.split_once(": ")?;
    if !matches!(word, "ok" | "failed" | "ignored" | "measured" | "filtered") {
        return None;
    }
    Some((word, n.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const OK: &str = "   Compiling ct v0.1.0 (/x/ct)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.08s
     Running unittests src/lib.rs (/x/target/debug/deps/ct-2c7fb5b913fd71cd)

running 6 tests
test tests::text::slow ... ignored
test tests::math::adds ... ok
test tests::math::adds_negative ... ok
test tests::math::adds_wrong ... ok
test tests::text::boom ... ok
test tests::text::trims ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests ct

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";

    const FAIL: &str = "    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.14s
     Running unittests src/lib.rs (/x/target/debug/deps/ct-2c7fb5b913fd71cd)

running 6 tests
test tests::text::slow ... ignored
test tests::math::adds ... ok
test tests::math::adds_negative ... ok
test tests::math::adds_wrong ... FAILED
test tests::text::trims ... ok
test tests::text::boom ... FAILED

failures:

---- tests::math::adds_wrong stdout ----

thread 'tests::math::adds_wrong' (1010309) panicked at src/lib.rs:9:35:
assertion `left == right` failed: two plus two
  left: 4
 right: 5
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- tests::text::boom stdout ----

thread 'tests::text::boom' (1010310) panicked at src/lib.rs:14:64:
index out of bounds: the len is 0 but the index is 3


failures:
    tests::math::adds_wrong
    tests::text::boom

test result: FAILED. 3 passed; 2 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`
";

    #[test]
    fn parses_a_passing_run_with_a_doc_suite() {
        let m = parse_model(&text_lines(OK)).unwrap();
        assert_eq!(m.suites.len(), 2);
        assert_eq!(m.suites[0].totals.passed, 5);
        assert_eq!(m.suites[0].totals.ignored, 1);
        assert_eq!(m.build.compiling.len(), 1);
        assert!(m.build.compiling[0].starts_with("ct v0.1.0 ("));
    }

    #[test]
    fn parses_failures_with_their_blocks_verbatim() {
        let m = parse_model(&text_lines(FAIL)).unwrap();
        let s = &m.suites[0];
        assert_eq!(s.failures.len(), 2);
        assert_eq!(s.failures[0].name, "tests::math::adds_wrong");
        assert!(s.failures[0].lines.iter().any(|l| l.contains("right: 5")));
        assert!(s.failures[0].lines.iter().any(|l| l.contains("RUST_BACKTRACE")));
        assert_eq!(m.footer, vec!["error: test failed, to rerun pass `--lib`".to_string()]);
    }

    #[test]
    fn ultra_success_is_one_line() {
        let m = parse_model(&text_lines(OK)).unwrap();
        assert_eq!(ultra_lines(&m), vec!["ok: 5 | fail: 0 | ignored: 1 | 0.00s".to_string()]);
    }

    #[test]
    fn ultra_failure_matches_the_spec_form() {
        let m = parse_model(&text_lines(FAIL)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "ok: 3 | fail: 2 | ignored: 1 | 0.00s".to_string(),
                "FAIL tests::math::adds_wrong  src/lib.rs:9:35".to_string(),
                "  assertion `left == right` failed: two plus two".to_string(),
                "  left: 4 | right: 5".to_string(),
                "FAIL tests::text::boom  src/lib.rs:14:64".to_string(),
                "  index out of bounds: the len is 0 but the index is 3".to_string(),
            ]
        );
    }

    #[test]
    fn normal_groups_names_by_module_and_keeps_every_fact() {
        let m = parse_model(&text_lines(FAIL)).unwrap();
        let out = normal_lines(&m);
        // The FAIL fixture has no `Compiling` line, so the build line has no crate.
        assert_eq!(out[0], "build: test [unoptimized + debuginfo] | 0.14s");
        assert!(out.contains(&"ok: 3".to_string()));
        assert!(out.contains(&"failed: 2".to_string()));
        assert!(out.contains(&"ignored: 1".to_string()));
        assert!(out.contains(&"tests::math".to_string()));
        assert!(out.contains(&"  adds_negative".to_string()));
        assert!(out.contains(&"---- tests::math::adds_wrong ----".to_string()));
        assert_eq!(out.last().unwrap(), "error: test failed, to rerun pass `--lib`");
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        for text in [OK, FAIL] {
            let m = parse_model(&text_lines(text)).unwrap();
            let back = decode_normal(&normal_lines(&m)).unwrap();
            assert_eq!(facts_of(&back), facts_of(&m));
        }
    }

    #[test]
    fn every_compiled_crate_is_listed_in_order_with_its_path() {
        let text = "   Compiling a v1.0.0 (/p/a)
   Compiling b v2.0.0
   Compiling c v3.0.0 (/p/c)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1.00s
     Running unittests src/lib.rs (/x/ct-1)

running 1 tests
test t ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";
        let m = parse_model(&text_lines(text)).unwrap();
        assert_eq!(m.build.compiling, vec!["a v1.0.0 (/p/a)", "b v2.0.0", "c v3.0.0 (/p/c)"]);
        let line = normal_lines(&m).into_iter().find(|l| l.starts_with("build: ")).unwrap();
        assert_eq!(line, "build: a v1.0.0 (/p/a), b v2.0.0, c v3.0.0 (/p/c) | test [unoptimized + debuginfo] | 1.00s");
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn dropping_a_compiled_crate_from_the_normal_output_fails_the_oracle() {
        let m = parse_model(&text_lines(OK)).unwrap();
        let full = facts_of(&m);
        let mut lines = normal_lines(&m);
        let line = lines.iter_mut().find(|l| l.starts_with("build: ")).unwrap();
        *line = line.replace("ct v0.1.0 (", "gone (");
        let back = decode_normal(&lines).unwrap();
        assert_ne!(facts_of(&back), full, "a lost crate must change the facts");
    }

    #[test]
    fn a_compile_error_is_not_parsed() {
        let text = "error[E0308]: mismatched types\n --> src/lib.rs:1:30\nerror: could not compile `ct` (lib) due to previous error\n";
        assert!(parse_model(&text_lines(text)).is_none());
    }

    #[test]
    fn a_count_that_disagrees_with_the_test_lines_is_not_parsed() {
        let text = OK.replace("5 passed", "6 passed");
        assert!(parse_model(&text_lines(&text)).is_none());
    }

    /// T-304: cargo prints a build that takes a minute as `1m 05s` (captured from a real build).
    const MINUTES: &str = "   Compiling tp v0.1.0 (/x/tp)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1m 05s
     Running tests/it.rs (/x/target/debug/deps/it-1)

running 1 tests
test t ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";

    /// T-304: a child process writes to the test binary's stdout between the test lines; libtest
    /// does not capture it (captured from a real run: the `probe` and `Python` lines). `far away`
    /// sits next to no failure.
    const STRAY: &str = "     Running tests/it.rs (/x/target/debug/deps/it-1)

running 4 tests
test c_quiet ... ok
probe: 42
test b_fails ... FAILED
Python 3.8.10
test a_prints ... ok
far away

failures:

---- b_fails stdout ----

thread 'b_fails' (9) panicked at tests/it.rs:19:5:
assertion `left == right` failed
  left: 4
 right: 5

failures:
    b_fails

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

error: test failed, to rerun pass `--test it`
";

    #[test]
    fn a_build_that_takes_minutes_is_parsed_as_cargo_prints_it() {
        let m = parse_model(&text_lines(MINUTES)).expect("`1m 05s` is a build time");
        assert_eq!(m.build.time.as_deref(), Some("1m 05s"));
        assert_eq!(ultra_lines(&m)[0], "ok: 1 | fail: 0 | 0.00s");
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_line_a_child_process_printed_inside_a_suite_is_output_not_a_refusal() {
        let m = parse_model(&text_lines(STRAY)).expect("the stray lines do not refuse the run");
        let lines: Vec<&str> = m.suites[0].output.iter().map(|o| o.line.as_str()).collect();
        assert_eq!(lines, vec!["probe: 42", "Python 3.8.10", "far away"]);
        let normal = normal_lines(&m);
        let at = normal.iter().position(|l| l == "output:").expect("the output block");
        assert_eq!(&normal[at + 1..at + 4], ["  probe: 42", "  Python 3.8.10", "  far away"]);
        let back = decode_normal(&normal).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m), "the Normal output keeps every output line");
    }

    #[test]
    fn ultra_keeps_stray_output_only_next_to_a_failure() {
        let m = parse_model(&text_lines(STRAY)).unwrap();
        let ultra = ultra_lines(&m);
        let at = ultra.iter().position(|l| l.starts_with("FAIL b_fails")).expect("the failure");
        assert!(ultra[at..].contains(&"  output: probe: 42".to_string()), "{ultra:?}");
        assert!(ultra[at..].contains(&"  output: Python 3.8.10".to_string()), "{ultra:?}");
        assert!(!ultra.iter().any(|l| l.contains("far away")), "a line next to no failure is dropped: {ultra:?}");
    }

    #[test]
    fn a_compiler_diagnostic_inside_a_suite_is_still_refused() {
        let error = OK.replace("test tests::math::adds ... ok\n", "test tests::math::adds ... ok\nerror[E0308]: mismatched types\n");
        assert!(parse_model(&text_lines(&error)).is_none());
        let warning = OK.replace("test tests::math::adds ... ok\n", "test tests::math::adds ... ok\nwarning: unused variable\n");
        assert!(parse_model(&text_lines(&warning)).is_none());
    }

    /// T-309: libtest prints a reason after `ignored, `. The reason is kept in Normal after the name
    /// (`  slow  # needs a database`), the count in Ultra is unchanged, and the Normal decodes back to the
    /// same test with the same reason.
    #[test]
    fn an_ignored_test_keeps_its_reason_in_normal() {
        let text = OK.replace("test tests::text::slow ... ignored", "test tests::text::slow ... ignored, needs a database");
        let m = parse_model(&text_lines(&text)).expect("`ignored, <reason>` is a status");
        assert_eq!(m.suites[0].totals.ignored, 1);
        let slow = m.suites[0].tests.iter().find(|t| t.name == "tests::text::slow").unwrap();
        assert_eq!(slow.reason.as_deref(), Some("needs a database"));
        let normal = normal_lines(&m);
        assert!(normal.contains(&"  slow  # needs a database".to_string()), "{normal:?}");
        assert_eq!(ultra_lines(&m)[0], "ok: 5 | fail: 0 | ignored: 1 | 0.00s");
        let back = decode_normal(&normal).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    /// T-304: a child process printed in the middle of a test's status line: libtest wrote
    /// `test a ... ` before the test ran, the child's `probe: 42` came next, and the status `ok` on the
    /// line after (captured from a real run: tests/it.rs of a throw-away crate).
    const SPLIT: &str = r#"    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.01s
     Running tests/it.rs (target/debug/deps/it-52d1bbcbed876187)

running 3 tests
test c_test_that_passes_quietly ... ok
Python 3.8.10
test a_test_that_prints_a_line_and_passes ... probe: 42
ok
test b_test_that_prints_and_fails ... FAILED

failures:

---- b_test_that_prints_and_fails stdout ----

thread 'b_test_that_prints_and_fails' (2725965) panicked at tests/it.rs:19:5:
assertion `left == right` failed: arithmetic
  left: 4
 right: 5
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    b_test_that_prints_and_fails

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

error: test failed, to rerun pass `--test it`
error: 1 target failed:
    `--test it`
"#;

    #[test]
    fn a_status_split_by_a_child_process_line_is_still_the_test_status() {
        let m = parse_model(&text_lines(SPLIT)).expect("the split status is the test's status");
        let s = &m.suites[0];
        assert_eq!(s.totals.passed, 2);
        assert!(s.tests.iter().any(|t| t.name == "a_test_that_prints_a_line_and_passes" && t.status == Status::Ok));
        let lines: Vec<&str> = s.output.iter().map(|o| o.line.as_str()).collect();
        assert_eq!(lines, vec!["Python 3.8.10", "probe: 42"]);
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn matches_cargo_test_with_a_toolchain_or_flags() {
        assert!(CargoTest.matches("cargo test"));
        assert!(CargoTest.matches("cargo +stable test --lib -- --nocapture"));
        assert!(!CargoTest.matches("cargo build"));
        assert!(!CargoTest.matches("cargo clippy --all-targets"));
    }
}
