//! ESLint (stylish, the default formatter) and the lint model shared by the lint
//! families (`eslint`, `biome`, `ruff`, `mypy`, `golangci-lint`, `shellcheck`).
//!
//! Each family parses its own text into a [`Lint`]. The Normal and Ultra
//! renderers, the facts oracle and the Normal decoder are shared here, so every
//! lint family has the same shape (`docs/command-formats.md` section 2.2):
//!
//! Normal: one heading per file (first-seen order), then one line per diagnostic
//! `  <line>[:<col>] <severity> <rule>[*] <message>` (`*` marks a rule the tool
//! can auto-fix, `-` a diagnostic with no rule), then its continuation lines
//! indented by four spaces (code frames and notes, verbatim), then the footer
//! `errors: N | warnings: N | findings: N | files: N | fixable: N` (zero counters
//! dropped; `ok: clean` when nothing is reported), then the tool's trailer lines.
//!
//! Ultra: `error: N | warn: M in K files` (`findings: N` for tools with no
//! severity), then the violations grouped by rule, errors first: `rule xN
//! file:line, ..., +K more`, then the distinct messages (at most five). Notes are
//! dropped. A clean run is `ok: clean`.

use super::columns::{counted, more_marker};
use super::paths::common_dir;
use super::columns::is_digits;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// Warning and finding locations listed per rule in Ultra. Errors are listed
/// in full: a failure's location and message are what Ultra must keep.
const ULTRA_LOCATIONS: usize = 5;
/// Distinct warning and finding messages listed per rule in Ultra (errors: all).
const ULTRA_MESSAGES: usize = 5;

/// Diagnostic severity. `Finding` is a diagnostic the tool does not classify
/// (shellcheck, golangci-lint); `Note` is a continuation the tool prints as its own line
/// (mypy) and is never counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sev {
    Error,
    Warning,
    Finding,
    Note,
}

impl Sev {
    pub fn word(self) -> &'static str {
        match self {
            Sev::Error => "error",
            Sev::Warning => "warning",
            Sev::Finding => "finding",
            Sev::Note => "note",
        }
    }

    pub fn from_word(word: &str) -> Option<Sev> {
        match word {
            "error" => Some(Sev::Error),
            "warning" => Some(Sev::Warning),
            "finding" => Some(Sev::Finding),
            "note" => Some(Sev::Note),
            _ => None,
        }
    }
}

/// One diagnostic. `line` is 1-based; `col` is 0 when the tool prints none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub sev: Sev,
    /// Rule or code id; empty when the tool gives none.
    pub rule: String,
    /// The tool marks this diagnostic as auto-fixable.
    pub fixable: bool,
    /// The first line of the message, trimmed.
    pub message: String,
    /// Continuation lines (code frames, notes), verbatim.
    pub extra: Vec<String>,
}

impl Diag {
    pub fn new(file: &str, line: u32, col: u32, sev: Sev, rule: &str, message: &str) -> Diag {
        Diag {
            file: file.to_string(),
            line,
            col,
            sev,
            rule: rule.to_string(),
            fixable: false,
            message: message.to_string(),
            extra: Vec::new(),
        }
    }
}

/// A parsed lint run: the diagnostics, the fixable count, and the trailer lines the
/// tool prints after its counts (verbatim, e.g. `Checked 3 files in 2ms`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lint {
    pub diags: Vec<Diag>,
    pub fixable: usize,
    pub tail: Vec<String>,
}

/// The counts a tool states in its own footer. `None` when the footer does not
/// state that count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reported {
    pub errors: Option<usize>,
    pub warnings: Option<usize>,
    pub findings: Option<usize>,
    pub files: Option<usize>,
    pub fixable: Option<usize>,
}

/// The counts derived from the diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub findings: usize,
    pub files: usize,
    pub fixable: usize,
}

impl Lint {
    pub fn count(&self, sev: Sev) -> usize {
        self.diags.iter().filter(|d| d.sev == sev).count()
    }

    pub fn counts(&self) -> Counts {
        let files: BTreeSet<&str> = self
            .diags
            .iter()
            .filter(|d| d.sev != Sev::Note)
            .map(|d| d.file.as_str())
            .collect();
        Counts {
            errors: self.count(Sev::Error),
            warnings: self.count(Sev::Warning),
            findings: self.count(Sev::Finding),
            files: files.len(),
            fixable: self.fixable,
        }
    }

    /// A footer's counts must equal the counts of the diagnostics it describes.
    /// A count the footer does not state is not checked.
    pub fn agrees_with(&self, r: &Reported) -> bool {
        let c = self.counts();
        r.errors.unwrap_or(c.errors) == c.errors
            && r.warnings.unwrap_or(c.warnings) == c.warnings
            && r.findings.unwrap_or(c.findings) == c.findings
            && r.files.unwrap_or(c.files) == c.files
            && r.fixable.unwrap_or(c.fixable) == c.fixable
    }
}

// ── Command matching ─────────────────────────────────────────────────────────

/// Words that may precede the tool name (`npx tsc`, `pnpm exec eslint`,
/// `uv run ruff`, `python3 -m mypy`).
const LAUNCHERS: &[&str] = &[
    "npx", "pnpm", "yarn", "bunx", "bun", "exec", "run", "uv", "uvx", "poetry", "python", "python3",
    "-m", "--", "-y", "--yes", "--no-install",
];

/// The words of `cmd` from the first one that is not a launcher.
pub fn command_words(cmd: &str) -> Vec<&str> {
    cmd.split_whitespace().skip_while(|w| LAUNCHERS.contains(w)).collect()
}

/// The first command word is `name` or a path ending in `/name`.
pub fn is_tool(words: &[&str], name: &str) -> bool {
    words
        .first()
        .is_some_and(|w| *w == name || w.ends_with(&format!("/{name}")))
}

// ── Shared parsing helpers ───────────────────────────────────────────────────

/// `3` or `3:7` as (line, col).
pub fn parse_loc(s: &str) -> Option<(u32, u32)> {
    match s.split_once(':') {
        Some((line, col)) => Some((line.parse().ok()?, col.parse().ok()?)),
        None => Some((s.parse().ok()?, 0)),
    }
}

/// The first whitespace-separated word and the rest, trimmed.
pub fn split_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let i = s.find(char::is_whitespace)?;
    Some((&s[..i], s[i..].trim_start()))
}

/// `path:line:col` (or `path:line`) as (path, line, col). The path may contain
/// colons; the two numbers are taken from the right.
pub fn split_loc(loc: &str) -> Option<(&str, u32, u32)> {
    let parts: Vec<&str> = loc.rsplitn(3, ':').collect();
    match parts.len() {
        3 if is_digits(parts[0]) && is_digits(parts[1]) => {
            Some((parts[2], parts[1].parse().ok()?, parts[0].parse().ok()?))
        }
        2 if is_digits(parts[0]) => Some((parts[1], parts[0].parse().ok()?, 0)),
        _ => None,
    }
}

/// `N word` where `word` is one of `singular` or `plural`.
pub fn count_of(part: &str, singular: &str, plural: &str) -> Option<usize> {
    let (n, word) = part.trim().split_once(' ')?;
    if word != singular && word != plural {
        return None;
    }
    n.parse().ok()
}

// ── Normal and Ultra renderers ───────────────────────────────────────────────

/// The diagnostics grouped by file, files in first-seen order.
pub fn group_by_file(diags: &[Diag]) -> Vec<(&str, Vec<&Diag>)> {
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<(&str, Vec<&Diag>)> = Vec::new();
    for d in diags {
        let i = *index.entry(d.file.as_str()).or_insert_with(|| {
            groups.push((d.file.as_str(), Vec::new()));
            groups.len() - 1
        });
        groups[i].1.push(d);
    }
    groups
}

fn diag_line(d: &Diag) -> String {
    let loc = if d.col > 0 { format!("{}:{}", d.line, d.col) } else { d.line.to_string() };
    let rule = match (d.rule.is_empty(), d.fixable) {
        (true, _) => "-".to_string(),
        (false, true) => format!("{}*", d.rule),
        (false, false) => d.rule.clone(),
    };
    format!("  {loc} {} {rule} {}", d.sev.word(), d.message).trim_end().to_string()
}

fn footer(m: &Lint) -> String {
    let c = m.counts();
    let mut parts = Vec::new();
    if c.errors > 0 {
        parts.push(format!("errors: {}", c.errors));
    }
    if c.warnings > 0 {
        parts.push(format!("warnings: {}", c.warnings));
    }
    if c.findings > 0 {
        parts.push(format!("findings: {}", c.findings));
    }
    if c.files > 0 {
        parts.push(format!("files: {}", c.files));
    }
    if c.fixable > 0 {
        parts.push(format!("fixable: {}", c.fixable));
    }
    if parts.is_empty() {
        "ok: clean".to_string()
    } else {
        parts.join(" | ")
    }
}

/// Lossless, regrouped by file, with the footer and the trailer lines.
pub fn normal_lines(m: &Lint) -> Vec<String> {
    let mut out = Vec::new();
    for (file, diags) in group_by_file(&m.diags) {
        out.push(file.to_string());
        for d in diags {
            out.push(diag_line(d));
            for e in &d.extra {
                out.push(if e.is_empty() { String::new() } else { format!("    {e}") });
            }
        }
    }
    out.push(footer(m));
    out.extend(m.tail.iter().cloned());
    out
}

/// Only what is needed to act: counts, violations grouped by rule, then the
/// messages. Success is one line.
pub fn ultra_lines(m: &Lint) -> Vec<String> {
    let c = m.counts();
    if c.errors + c.warnings + c.findings == 0 {
        return vec!["ok: clean".to_string()];
    }
    let mut head = Vec::new();
    if c.errors > 0 {
        head.push(format!("error: {}", c.errors));
    }
    if c.warnings > 0 {
        head.push(format!("warn: {}", c.warnings));
    }
    if c.findings > 0 {
        head.push(format!("findings: {}", c.findings));
    }
    let mut header = format!("{} in {}", head.join(" | "), counted(c.files, "file", "files"));
    if c.fixable > 0 {
        header.push_str(&format!(" | fixable: {}", c.fixable));
    }
    let mut out = vec![header];

    // The directory every file shares is printed once; locations are relative to it.
    let dir = common_dir(m.diags.iter().filter(|d| d.sev != Sev::Note).map(|d| d.file.as_str()));
    if !dir.is_empty() {
        out.push(format!("dir: {dir}"));
    }

    // BTreeMap order: errors before warnings, then by rule name.
    let mut groups: BTreeMap<(Sev, &str), Vec<&Diag>> = BTreeMap::new();
    for d in m.diags.iter().filter(|d| d.sev != Sev::Note) {
        groups.entry((d.sev, d.rule.as_str())).or_default().push(d);
    }
    for ((sev, rule), diags) in groups {
        let name = if rule.is_empty() { "-" } else { rule };
        // Every error keeps its location and message; warnings and findings are capped.
        let (loc_cap, msg_cap) = if sev == Sev::Error {
            (usize::MAX, usize::MAX)
        } else {
            (ULTRA_LOCATIONS, ULTRA_MESSAGES)
        };
        let locs: Vec<String> = diags
            .iter()
            .take(loc_cap)
            .map(|d| format!("{}:{}", d.file.strip_prefix(dir).unwrap_or(&d.file), d.line))
            .collect();
        let mut line = format!("{name} x{}  {}", diags.len(), locs.join(", "));
        if diags.len() > loc_cap {
            line.push_str(&format!(", {}", more_marker(diags.len() - loc_cap)));
        }
        out.push(line);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let messages: Vec<&str> = diags
            .iter()
            .map(|d| d.message.as_str())
            .filter(|m| !m.is_empty() && seen.insert(m))
            .collect();
        for msg in messages.iter().take(msg_cap) {
            out.push(format!("  {msg}"));
        }
        if messages.len() > msg_cap {
            out.push(format!("  {} messages", more_marker(messages.len() - msg_cap)));
        }
    }
    out
}

// ── Facts and the Normal decoder ─────────────────────────────────────────────

/// The facts of a lint run: every diagnostic with its location, severity, rule,
/// fixable flag and message; its continuation lines; the counts; the trailer.
pub fn facts_of(m: &Lint) -> Facts {
    let mut f = Facts::new();
    for d in &m.diags {
        f.insert(format!(
            "diag|{}|{}|{}|{}|{}|{}|{}",
            d.sev.word(),
            d.file,
            d.line,
            d.col,
            d.rule,
            d.fixable,
            d.message
        ));
        for e in d.extra.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
            f.insert(format!("extra|{}|{}|{}|{}|{e}", d.file, d.line, d.col, d.rule));
        }
    }
    let c = m.counts();
    f.insert(format!(
        "counts|errors={}|warnings={}|findings={}|files={}|fixable={}",
        c.errors, c.warnings, c.findings, c.files, c.fixable
    ));
    for t in m.tail.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        f.insert(format!("tail|{t}"));
    }
    f
}

/// The footer line of a Normal rendering as counts (`ok: clean` is all zero).
/// A line that is not a footer is `None`.
pub fn parse_footer(line: &str) -> Option<Reported> {
    if line.starts_with(' ') {
        return None;
    }
    let mut r = Reported {
        errors: Some(0),
        warnings: Some(0),
        findings: Some(0),
        files: Some(0),
        fixable: Some(0),
    };
    if line == "ok: clean" {
        return Some(r);
    }
    for part in line.split(" | ") {
        let (key, n) = part.split_once(": ")?;
        let n: usize = n.parse().ok()?;
        match key {
            "errors" => r.errors = Some(n),
            "warnings" => r.warnings = Some(n),
            "findings" => r.findings = Some(n),
            "files" => r.files = Some(n),
            "fixable" => r.fixable = Some(n),
            _ => return None,
        }
    }
    Some(r)
}

/// The header of a tsc-style Normal rendering, `errors: N | warnings: M in K files`,
/// as counts. `None` for any other line.
pub fn decode_normal_header(line: &str) -> Option<Reported> {
    let (counts, files) = line.rsplit_once(" in ")?;
    let mut r = parse_footer(counts)?;
    r.files = Some(count_of(files, "file", "files")?);
    Some(r)
}

/// A Normal rendering has a footer line; a raw tool output does not.
pub fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().any(|l| parse_footer(l).is_some())
}

fn parse_normal_diag(rest: &str, file: &str) -> Option<Diag> {
    let (loc, rest) = split_word(rest)?;
    let (line, col) = parse_loc(loc)?;
    let (sev, rest) = split_word(rest)?;
    let sev = Sev::from_word(sev)?;
    let (rule_tok, message) = match rest.split_once(' ') {
        Some((rule, message)) => (rule, message.trim()),
        None => (rest, ""),
    };
    let (rule_tok, fixable) = match rule_tok.strip_suffix('*') {
        Some(rule) => (rule, true),
        None => (rule_tok, false),
    };
    let rule = if rule_tok == "-" { "" } else { rule_tok };
    if rule.is_empty() && fixable {
        return None;
    }
    let mut d = Diag::new(file, line, col, sev, rule, message);
    d.fixable = fixable;
    Some(d)
}

/// Rebuilds the model from a Normal rendering. `None` when the footer does not
/// agree with the diagnostics, or a line is in none of the Normal shapes.
pub fn decode_normal(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut file: Option<&str> = None;
    let mut footer: Option<Reported> = None;
    let mut next = 0;
    for (i, l) in lines.iter().enumerate() {
        next = i + 1;
        if l.is_empty() {
            continue;
        }
        if !l.starts_with(' ') {
            if let Some(r) = parse_footer(l) {
                footer = Some(r);
                break;
            }
            file = Some(l.as_str());
            continue;
        }
        if let Some(extra) = l.strip_prefix("    ") {
            m.diags.last_mut()?.extra.push(extra.to_string());
        } else {
            let f = file?;
            m.diags.push(parse_normal_diag(l.strip_prefix("  ")?, f)?);
        }
    }
    let footer = footer?;
    m.tail = lines[next..].iter().filter(|l| !l.is_empty()).cloned().collect();
    m.fixable = footer.fixable.unwrap_or(0);
    if !m.agrees_with(&footer) {
        return None;
    }
    Some(m)
}

/// The facts of raw output (parsed by `parse`) or of a Normal rendering (decoded).
pub fn facts_with(lines: &[String], parse: fn(&[String]) -> Option<Lint>) -> Option<Facts> {
    let cleaned = normal::clean_lines(lines);
    let model = if is_normal_layout(&cleaned) {
        decode_normal(&cleaned)?
    } else {
        parse(&cleaned)?
    };
    Some(facts_of(&model))
}

// ── ESLint, stylish formatter ────────────────────────────────────────────────

pub struct Eslint;

impl Rewriter for Eslint {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "eslint"
    }

    fn matches(&self, cmd: &str) -> bool {
        is_tool(&command_words(cmd), "eslint")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_stylish(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_stylish)
    }
}

/// `✖ 8 problems (6 errors, 2 warnings)`.
fn parse_problems(rest: &str) -> Option<Reported> {
    let (total, tail) = rest.split_once(' ')?;
    let total: usize = total.parse().ok()?;
    let inner = tail
        .strip_prefix("problems (")
        .or_else(|| tail.strip_prefix("problem ("))?
        .strip_suffix(')')?;
    let (mut errors, mut warnings) = (0, 0);
    for part in inner.split(", ") {
        if let Some(n) = count_of(part, "error", "errors") {
            errors = n;
        } else if let Some(n) = count_of(part, "warning", "warnings") {
            warnings = n;
        } else {
            return None;
        }
    }
    if errors + warnings != total {
        return None;
    }
    Some(Reported { errors: Some(errors), warnings: Some(warnings), ..Reported::default() })
}

/// `  4 errors and 0 warnings potentially fixable with the `--fix` option.`
fn parse_fixable(t: &str) -> Option<usize> {
    let w: Vec<&str> = t.split_whitespace().collect();
    if w.len() < 7 || w[2] != "and" || w[5] != "potentially" {
        return None;
    }
    let errors = count_of(&format!("{} {}", w[0], w[1]), "error", "errors")?;
    let warnings = count_of(&format!("{} {}", w[3], w[4]), "warning", "warnings")?;
    Some(errors + warnings)
}

/// `3:7   error    'x' is never reassigned  prefer-const` (the two-space run
/// before the rule is the only separator the rule can be cut at).
fn parse_stylish_diag(rest: &str, file: &str) -> Option<Diag> {
    let (loc, rest) = split_word(rest)?;
    let (line, col) = parse_loc(loc)?;
    let (sev, rest) = split_word(rest)?;
    let sev = match Sev::from_word(sev)? {
        s @ (Sev::Error | Sev::Warning) => s,
        _ => return None,
    };
    let cut = rest.rfind("  ")?;
    let message = rest[..cut].trim();
    let rule = rest[cut..].trim();
    if rule.is_empty() || rule.contains(' ') || message.is_empty() {
        return None;
    }
    Some(Diag::new(file, line, col, sev, rule, message))
}

/// Parses ESLint's stylish output. `None` for any line outside that shape.
pub fn parse_stylish(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut file: Option<&str> = None;
    let mut reported: Option<Reported> = None;
    let mut fixable: Option<usize> = None;
    // A file heading must be followed by its diagnostics.
    let mut heading_open = false;
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("✖ ") {
            if reported.is_some() {
                return None;
            }
            reported = Some(parse_problems(rest)?);
            continue;
        }
        if l.starts_with("  ") && l.contains("potentially fixable with the") {
            fixable = Some(parse_fixable(l.trim())?);
            continue;
        }
        if let Some(rest) = l.strip_prefix("  ") {
            m.diags.push(parse_stylish_diag(rest, file?)?);
            heading_open = false;
            continue;
        }
        if l.starts_with(' ') || heading_open {
            return None;
        }
        file = Some(l.as_str());
        heading_open = true;
    }
    if heading_open {
        return None;
    }
    // Problems are always followed by the footer; a footer needs problems.
    match &reported {
        Some(r) => {
            m.fixable = fixable.unwrap_or(0);
            if !m.agrees_with(r) {
                return None;
            }
        }
        None if m.diags.is_empty() && fixable.is_none() => {}
        None => return None,
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const STYLISH: &[&str] = &[
        "",
        "/w/src/a.js",
        "  3:7   error    'unused' is assigned a value but never used  no-unused-vars",
        "  5:1   warning  Unexpected console statement                 no-console",
        "",
        "/w/src/b.js",
        "  3:10  error    'helper' is not defined                      no-undef",
        "",
        "✖ 3 problems (2 errors, 1 warning)",
        "  1 error and 0 warnings potentially fixable with the `--fix` option.",
    ];

    #[test]
    fn parses_stylish_and_checks_the_footer() {
        let m = parse_stylish(&v(STYLISH)).unwrap();
        assert_eq!(m.diags.len(), 3);
        assert_eq!(m.diags[0].rule, "no-unused-vars");
        assert_eq!(m.diags[0].message, "'unused' is assigned a value but never used");
        assert_eq!(m.diags[1].sev, Sev::Warning);
        assert_eq!(m.diags[2].file, "/w/src/b.js");
        assert_eq!(m.fixable, 1);
    }

    #[test]
    fn a_footer_that_disagrees_is_not_parsed() {
        let mut lines = v(STYLISH);
        lines[8] = "✖ 3 problems (3 errors, 0 warnings)".to_string();
        assert!(parse_stylish(&lines).is_none());
    }

    #[test]
    fn a_diagnostic_without_a_rule_is_not_guessed() {
        let lines = v(&["/w/a.js", "  1:1  error  Parsing error: Unexpected token =", ""]);
        assert!(parse_stylish(&lines).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_stylish(&v(STYLISH)).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(decode_normal(&normal).unwrap(), Lint { tail: vec![], ..m.clone() });
        assert_eq!(facts_of(&decode_normal(&normal).unwrap()), facts_of(&m));
    }

    #[test]
    fn ultra_groups_by_rule_with_errors_first() {
        let m = parse_stylish(&v(STYLISH)).unwrap();
        let ultra = ultra_lines(&m);
        assert_eq!(ultra[0], "error: 2 | warn: 1 in 2 files | fixable: 1");
        // The shared directory is printed once; errors first, then warnings; rules by name.
        assert_eq!(ultra[1], "dir: /w/src/");
        assert_eq!(ultra[2], "no-undef x1  b.js:3");
        assert_eq!(ultra[3], "  'helper' is not defined");
        assert_eq!(ultra[4], "no-unused-vars x1  a.js:3");
        assert_eq!(ultra[6], "no-console x1  a.js:5");
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_stylish(&v(&["hello world"])).is_none());
    }

    #[test]
    fn matches_eslint_launchers_only() {
        assert!(Eslint.matches("eslint src"));
        assert!(Eslint.matches("npx eslint ."));
        assert!(Eslint.matches("node_modules/.bin/eslint src"));
        assert!(!Eslint.matches("grep eslint log"));
    }
}
