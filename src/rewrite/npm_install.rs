//! `npm install | i | ci`, `pnpm install | add | i`, `yarn install | add`,
//! `bun install | add` (`docs/command-formats.md` section 2.2).
//!
//! One parser reads all four tools. Their line shapes do not overlap
//! (`npm warn`, ` WARN  `, `warning `, `warn: `; `added N packages`,
//! `Packages: +N`, `N packages installed [T]`; `npm error`, ` ERR_PNPM_`,
//! `error `, `error: `), so one pass needs no command, and the fact oracle
//! needs none either.
//!
//! The model: an optional summary (total packages, counts, time), warnings
//! (deprecations, vulnerability counts: the text after the tool's prefix),
//! direct dependency changes (pnpm `dependencies:` block, bun `+ name@ver`),
//! notices (funding, audit prose, banners, the update box: verbatim) and the
//! error region (every line from the first error line to the end, verbatim).
//!
//! Not facts: progress lines (`Progress:`, bars of `+` and `-`, `[1/4]` steps);
//! their final values are in the summary. Blank lines are never facts.
//!
//! Normal:
//! ```text
//! installed: 49 packages | 3 added, 1 removed, 12 updated | 6s
//! warn: deprecated request@2.88.2: request has been deprecated ...
//! warn: 5 vulnerabilities (3 moderate, 2 critical)
//! added: lodash@4.18.1
//! <notices, verbatim>
//! <errors, verbatim>
//! ```
//! A failed install has the head `failed` and no counts. A total that the tool
//! does not print is `installed` alone, and counts the tool does not print are
//! left out (`installed | 3.2s`).
//!
//! Ultra success is ONE line: `ok: install | +3 -1 ~12 | audit: 2 critical | 6s`
//! (zero counters dropped, `no changes` when all are zero). Ultra failure is
//! `fail: install`, then for each failing unit `ERROR <id>` (the failing package
//! or the error code) and up to eight message lines, then the last 15 raw lines
//! that are not already shown.

use std::collections::BTreeSet;
use super::generic::{ULTRA_MESSAGE_LINES, ULTRA_TAIL_LINES};
use super::columns::is_digits;
use super::paths::{base_name};

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;


pub struct NpmInstall;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Counts {
    pub added: usize,
    pub removed: usize,
    pub updated: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// Packages in the tree, when the tool prints it (npm `audited N`, bun `across N`).
    pub total: Option<usize>,
    pub counts: Option<Counts>,
    /// As printed, e.g. `781ms`, `4.4s`.
    pub time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The cleaned input lines (empty for a model decoded from Normal output).
    pub raw: Vec<String>,
    /// `None` on a failed install.
    pub summary: Option<Summary>,
    /// Warning text after the tool's prefix (`deprecated x@1: ...`, `5 vulnerabilities (...)`).
    pub warnings: Vec<String>,
    /// `('+' | '-', "name@version [suffix]")`.
    pub directs: Vec<(char, String)>,
    /// Verbatim notice lines, in order.
    pub notices: Vec<String>,
    /// Error region: (index in `raw`, verbatim line).
    pub errors: Vec<(usize, String)>,
}

impl Rewriter for NpmInstall {
    type Model = Model;

    fn name(&self) -> &'static str {
        "npm_install"
    }

    fn matches(&self, cmd: &str) -> bool {
        install_command(cmd)
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_lines(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let model = if cleaned.first().is_some_and(|l| is_normal_head(l)) {
            decode_normal(&cleaned)?
        } else {
            parse_lines(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

/// `npm install`, `pnpm add`, `yarn install`, `bun add` and their aliases. The
/// first word that is not a launcher is the tool; the first word after it that
/// is not a flag is the subcommand.
pub fn install_command(cmd: &str) -> bool {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() && matches!(words[i], "npx" | "bunx" | "dlx" | "-y" | "--yes") {
        i += 1;
    }
    let Some(tool) = words.get(i) else {
        return false;
    };
    let base = base_name(tool);
    let Some(sub) = words[i + 1..].iter().find(|w| !w.starts_with('-')) else {
        return false;
    };
    match base {
        "npm" => matches!(*sub, "install" | "i" | "ci"),
        "pnpm" => matches!(*sub, "install" | "add" | "i"),
        "yarn" | "bun" => matches!(*sub, "install" | "add"),
        _ => false,
    }
}

// ── Shapes ───────────────────────────────────────────────────────────────────

/// A duration as the tools print it: `781ms`, `2s`, `4.4s`, `1m`.
fn is_duration(s: &str) -> bool {
    let num = s
        .strip_suffix("ms")
        .or_else(|| s.strip_suffix('s'))
        .or_else(|| s.strip_suffix('m'));
    match num {
        Some(n) => n.chars().any(|c| c.is_ascii_digit()) && n.chars().all(|c| c.is_ascii_digit() || c == '.'),
        None => false,
    }
}

fn number(s: &str) -> Option<usize> {
    if !is_digits(s) {
        return None;
    }
    s.parse().ok()
}

/// The first line of an error region: `npm error ...`, ` ERR_PNPM_...`,
/// `error ...` (yarn), `error: ...` (bun). Everything after it is error text.
fn is_error_start(line: &str) -> bool {
    line.starts_with("npm error")
        || line.trim_start().starts_with("ERR_PNPM_")
        || line.starts_with("error ")
        || line.starts_with("error:")
}

/// A line that can only be the head of a Normal rendering.
fn is_normal_head(line: &str) -> bool {
    line == "failed"
        || line.starts_with("failed | ")
        || line == "installed"
        || line.starts_with("installed: ")
        || line.starts_with("installed | ")
}

/// npm: `added 1 package, and audited 2 packages in 781ms`,
/// `up to date, audited 2 packages in 1s`, `removed 47 packages, and audited 2 packages in 597ms`.
fn parse_npm_summary(line: &str) -> Option<Summary> {
    let (body, time) = match line.rfind(" in ") {
        Some(i) if is_duration(&line[i + 4..]) => (&line[..i], Some(line[i + 4..].to_string())),
        _ => (line, None),
    };
    let mut counts = Counts::default();
    let mut total = None;
    let mut parts = body.split(", ");
    let first = parts.next()?;
    if first != "up to date" && !(first.starts_with("added ") || first.starts_with("removed ") || first.starts_with("changed ")) {
        return None;
    }
    for (k, part) in std::iter::once(first).chain(parts).enumerate() {
        let part = if k == 0 { part } else { part.strip_prefix("and ").unwrap_or(part) };
        if part == "up to date" {
            continue;
        }
        let (word, rest) = part.split_once(' ')?;
        let (n, unit) = rest.split_once(' ')?;
        if unit != "package" && unit != "packages" {
            return None;
        }
        let n = number(n)?;
        match word {
            "added" => counts.added = n,
            "removed" => counts.removed = n,
            "changed" => counts.updated = n,
            "audited" => total = Some(n),
            _ => return None,
        }
    }
    Some(Summary { total, counts: Some(counts), time })
}

/// bun: `48 packages installed [1.23s]`, `Checked 49 installs across 60 packages (no changes) [5.00ms]`.
fn parse_bun_summary(line: &str) -> Option<Summary> {
    let inner = line.strip_suffix(']')?;
    let (head, time) = inner.rsplit_once(" [")?;
    if !is_duration(time) {
        return None;
    }
    let time = Some(time.to_string());
    let words: Vec<&str> = head.split_whitespace().collect();
    match words.as_slice() {
        [n, pkgs, "installed"] if *pkgs == "packages" || *pkgs == "package" => {
            let n = number(n)?;
            Some(Summary { total: None, counts: Some(Counts { added: n, ..Counts::default() }), time })
        }
        ["Checked", _, "installs", "across", total, "packages", "(no", "changes)"] => {
            Some(Summary { total: Some(number(total)?), counts: Some(Counts::default()), time })
        }
        _ => None,
    }
}

/// The text of a warning line: `npm warn x`, pnpm `WARN x` (pnpm pads the word
/// with U+2009 THIN SPACE, which `trim_start` removes), yarn `warning x`, bun `warn: x`.
fn warning_text(line: &str) -> Option<String> {
    if let Some(w) = line.strip_prefix("npm warn ").or_else(|| line.strip_prefix("warning ")).or_else(|| line.strip_prefix("warn: ")) {
        return Some(w.to_string());
    }
    let rest = line.trim_start().strip_prefix("WARN")?;
    rest.starts_with(char::is_whitespace).then(|| rest.trim_start().to_string())
}

/// Progress that carries no fact: `Progress: ...`, bars of `+` and `-`, `[1/4] ...`.
fn is_progress(t: &str) -> bool {
    if t.starts_with("Progress: ") {
        return true;
    }
    if !t.is_empty() && t.chars().all(|c| c == '+' || c == '-') {
        return true;
    }
    t.starts_with('[') && t.split(']').next().is_some_and(|n| n[1..].contains('/') && n[1..].chars().all(|c| c.is_ascii_digit() || c == '/'))
}

/// pnpm `Packages: +48`, `Packages: -47`, `Packages: +6 -1`.
fn parse_pnpm_packages(rest: &str) -> Option<Counts> {
    let mut c = Counts::default();
    for tok in rest.split_whitespace() {
        let mut chars = tok.chars();
        let sign = chars.next()?;
        let n = number(chars.as_str())?;
        match sign {
            '+' => c.added = n,
            '-' => c.removed = n,
            _ => return None,
        }
    }
    Some(c)
}

fn merge_summary(m: &mut Model, s: Summary) -> Option<()> {
    match m.summary.as_mut() {
        None => m.summary = Some(s),
        Some(cur) => {
            if (s.total.is_some() && cur.total.is_some()) || (s.time.is_some() && cur.time.is_some()) {
                return None;
            }
            cur.total = cur.total.or(s.total);
            cur.time = cur.time.take().or(s.time);
            if cur.counts.is_none() {
                cur.counts = s.counts;
            }
        }
    }
    Some(())
}

// ── Parsing ──────────────────────────────────────────────────────────────────

pub fn parse_lines(lines: &[String]) -> Option<Model> {
    let mut m = Model { raw: lines.to_vec(), ..Model::default() };
    let mut in_deps = false;
    let mut in_errors = false;
    let mut after_audit = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            in_deps = false;
            continue;
        }
        if in_errors || is_error_start(line) {
            in_errors = true;
            m.errors.push((i, line.clone()));
            continue;
        }
        let t = line.trim();
        if let Some(w) = warning_text(line) {
            m.warnings.push(w);
            continue;
        }
        if line.starts_with("npm notice") {
            m.notices.push(line.clone());
            continue;
        }
        if is_progress(t) {
            continue;
        }
        if let Some(rest) = t.strip_prefix("Packages: ") {
            let c = parse_pnpm_packages(rest)?;
            merge_summary(&mut m, Summary { total: None, counts: Some(c), time: None })?;
            continue;
        }
        if t == "dependencies:" {
            in_deps = true;
            continue;
        }
        if in_deps && (line.starts_with("+ ") || line.starts_with("- ")) {
            let sign = line.chars().next()?;
            let mut it = line[2..].splitn(3, ' ');
            let name = it.next().filter(|s| !s.is_empty())?;
            let version = it.next().filter(|s| !s.is_empty())?;
            let suffix = it.next().unwrap_or("").trim();
            let token = if suffix.is_empty() { format!("{name}@{version}") } else { format!("{name}@{version} {suffix}") };
            m.directs.push((sign, token));
            continue;
        }
        if (line.starts_with("+ ") || line.starts_with("- ")) && is_bun_direct(&line[2..]) {
            m.directs.push((line.chars().next()?, line[2..].to_string()));
            continue;
        }
        if let Some(rest) = t.strip_prefix("Done in ") {
            let rest = rest.trim_end_matches('.');
            let (time, pnpm) = match rest.split_once(" using ") {
                Some((time, tool)) => {
                    m.notices.push(format!("using {tool}"));
                    (time, true)
                }
                None => (rest, false),
            };
            if !is_duration(time) {
                return None;
            }
            // pnpm prints its counts only when something changed: the Done line
            // then says there were none.
            let counts = pnpm.then(Counts::default);
            merge_summary(&mut m, Summary { total: None, counts, time: Some(time.to_string()) })?;
            continue;
        }
        if t.starts_with("bun install v") || t.starts_with("yarn install v") || t.starts_with("info ") || t.starts_with("success ") || t.starts_with("Blocked ") || t.starts_with("Lockfile is up to date") || t == "Already up to date" {
            m.notices.push(line.clone());
            continue;
        }
        if t.starts_with('╭') || t.starts_with('│') || t.starts_with('╰') {
            m.notices.push(line.clone());
            continue;
        }
        if let Some(s) = parse_npm_summary(t).or_else(|| parse_bun_summary(t)) {
            merge_summary(&mut m, s)?;
            continue;
        }
        if t == "found 0 vulnerabilities" {
            continue;
        }
        if is_vulnerability_line(t) {
            m.warnings.push(t.to_string());
            after_audit = true;
            continue;
        }
        if t == "run `npm fund` for details" || (t.ends_with("looking for funding") && t.chars().next()?.is_ascii_digit()) {
            m.notices.push(line.clone());
            continue;
        }
        if after_audit {
            m.notices.push(line.clone());
            continue;
        }
        return None;
    }
    if m.errors.is_empty() {
        m.summary.as_ref()?;
    } else if m.summary.is_some() {
        return None;
    }
    Some(m)
}

/// `5 vulnerabilities (3 moderate, 2 critical)`, `1 vulnerability`.
fn is_vulnerability_line(t: &str) -> bool {
    let mut words = t.split_whitespace();
    matches!(words.next(), Some(n) if is_digits(n))
        && matches!(words.next(), Some("vulnerabilities" | "vulnerability"))
}

/// bun direct change: `lodash@4.17.21` (an `@` after the first character, no space).
fn is_bun_direct(body: &str) -> bool {
    !body.contains(' ') && body.find('@').is_some_and(|at| at > 0 && at + 1 < body.len())
}

// ── Units (for Ultra) ────────────────────────────────────────────────────────

/// One failing unit: its id and the message lines (raw index, text), prefix removed.
struct Unit {
    id: String,
    start: usize,
    lines: Vec<(usize, String)>,
}

fn is_unit_start(line: &str) -> bool {
    line.starts_with("npm error code ") || line.trim_start().starts_with("ERR_PNPM_") || line.starts_with("error ") || line.starts_with("error:")
}

/// The message text of an error line, with its tool prefix removed. `None` for
/// a line that is only the code (its code is the id).
fn message_of(line: &str) -> (Option<String>, Option<String>) {
    if let Some(code) = line.strip_prefix("npm error code ") {
        return (Some(code.trim().to_string()), None);
    }
    if let Some(rest) = line.strip_prefix("npm error ") {
        return (None, Some(rest.trim().to_string()));
    }
    let t = line.trim_start();
    if t.starts_with("ERR_PNPM_") {
        let (code, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        return (Some(code.to_string()), Some(rest.trim().to_string()));
    }
    if let Some(rest) = line.strip_prefix("error: ").or_else(|| line.strip_prefix("error ")) {
        return (None, Some(rest.trim().to_string()));
    }
    (None, Some(line.trim().to_string()))
}

/// The first token that names a package: `name@spec`, quotes and punctuation trimmed.
fn package_in(texts: &[String]) -> Option<String> {
    for text in texts {
        for tok in text.split_whitespace() {
            let tok = tok.trim_matches(|c: char| matches!(c, '\'' | '"' | '.' | ',' | ':' | '(' | ')'));
            if tok.contains("://") {
                continue;
            }
            if let Some(at) = tok.rfind('@') {
                if at > 0 && at + 1 < tok.len() {
                    return Some(tok.to_string());
                }
            }
        }
    }
    None
}

fn units(errors: &[(usize, String)]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for (idx, text) in errors {
        if is_unit_start(text) || out.is_empty() {
            let (code, msg) = message_of(text);
            let mut lines = Vec::new();
            if let Some(m) = msg.filter(|m| !m.is_empty()) {
                lines.push((*idx, m));
            }
            out.push(Unit { id: code.unwrap_or_else(|| "error".to_string()), start: *idx, lines });
        } else {
            let (_, msg) = message_of(text);
            if let Some(m) = msg.filter(|m| !m.is_empty()) {
                let u = out.last_mut().expect("a unit exists");
                u.lines.push((*idx, m));
            }
        }
    }
    for u in &mut out {
        let texts: Vec<String> = u.lines.iter().map(|(_, t)| t.clone()).collect();
        if let Some(pkg) = package_in(&texts) {
            u.id = if u.id == "error" { pkg } else { format!("{pkg} ({})", u.id) };
        }
    }
    out
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn counts_normal(c: &Counts) -> String {
    let mut parts = Vec::new();
    if c.added > 0 {
        parts.push(format!("{} added", c.added));
    }
    if c.removed > 0 {
        parts.push(format!("{} removed", c.removed));
    }
    if c.updated > 0 {
        parts.push(format!("{} updated", c.updated));
    }
    if parts.is_empty() {
        "no changes".to_string()
    } else {
        parts.join(", ")
    }
}

fn counts_compact(c: &Counts) -> String {
    let mut parts = Vec::new();
    if c.added > 0 {
        parts.push(format!("+{}", c.added));
    }
    if c.removed > 0 {
        parts.push(format!("-{}", c.removed));
    }
    if c.updated > 0 {
        parts.push(format!("~{}", c.updated));
    }
    if parts.is_empty() {
        "no changes".to_string()
    } else {
        parts.join(" ")
    }
}

/// Severity counts of a vulnerability line, ordered most severe first.
/// `5 vulnerabilities (3 moderate, 2 critical)` gives `audit: 2 critical, 3 moderate`.
fn audit_segment(warnings: &[String]) -> Option<String> {
    let line = warnings.iter().find(|w| is_vulnerability_line(w))?;
    let total = line.split_whitespace().next()?;
    let Some(open) = line.find('(') else {
        return Some(format!("audit: {total} vulnerabilities"));
    };
    let inner = line[open + 1..].trim_end_matches(')');
    let mut pairs: Vec<(usize, String)> = Vec::new();
    for part in inner.split(", ") {
        let (n, sev) = part.split_once(' ')?;
        let rank = match sev {
            "critical" => 0,
            "high" => 1,
            "moderate" => 2,
            "low" => 3,
            "info" => 4,
            _ => return None,
        };
        pairs.push((rank, format!("{n} {sev}")));
    }
    pairs.sort();
    let text: Vec<String> = pairs.into_iter().map(|(_, s)| s).collect();
    Some(format!("audit: {}", text.join(", ")))
}

fn normal_head(m: &Model) -> String {
    let Some(s) = &m.summary else {
        return "failed".to_string();
    };
    let mut parts = vec![match s.total {
        Some(n) => format!("installed: {n} packages"),
        None => "installed".to_string(),
    }];
    if let Some(c) = &s.counts {
        parts.push(counts_normal(c));
    }
    if let Some(t) = &s.time {
        parts.push(t.clone());
    }
    parts.join(" | ")
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = vec![normal_head(m)];
    out.extend(m.warnings.iter().map(|w| format!("warn: {w}")));
    for (sign, word) in [('+', "added"), ('-', "removed")] {
        let toks: Vec<&str> = m.directs.iter().filter(|(s, _)| *s == sign).map(|(_, t)| t.as_str()).collect();
        if !toks.is_empty() {
            out.push(format!("{word}: {}", toks.join(", ")));
        }
    }
    out.extend(m.notices.iter().cloned());
    out.extend(m.errors.iter().map(|(_, t)| t.clone()));
    out
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let audit = audit_segment(&m.warnings);
    if m.errors.is_empty() {
        let s = m.summary.clone().unwrap_or_default();
        let mut parts = vec!["ok: install".to_string()];
        if let Some(c) = &s.counts {
            parts.push(counts_compact(c));
        }
        parts.extend(audit);
        parts.extend(s.time);
        return vec![parts.join(" | ")];
    }
    let mut head = vec!["fail: install".to_string()];
    head.extend(audit);
    let mut out = vec![head.join(" | ")];
    let mut shown = BTreeSet::new();
    for u in units(&m.errors) {
        out.push(format!("ERROR {}", u.id));
        shown.insert(u.start);
        for (idx, text) in u.lines.iter().take(ULTRA_MESSAGE_LINES) {
            out.push(format!("  {text}"));
            shown.insert(*idx);
        }
    }
    let from = m.raw.len().saturating_sub(ULTRA_TAIL_LINES);
    for (i, line) in m.raw.iter().enumerate().skip(from) {
        if !shown.contains(&i) && !line.trim().is_empty() {
            out.push(line.clone());
        }
    }
    out
}

// ── Facts and the decoder ────────────────────────────────────────────────────

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    f.insert(format!("summary:{:?}", m.summary));
    for w in &m.warnings {
        f.insert(format!("warn:{w}"));
    }
    for (sign, t) in &m.directs {
        f.insert(format!("direct:{sign}{t}"));
    }
    for n in &m.notices {
        f.insert(format!("notice:{n}"));
    }
    for (_, e) in &m.errors {
        f.insert(format!("error:{e}"));
    }
    f
}

/// Rebuild the model from this family's Normal rendering.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let head = lines.first()?;
    let mut m = Model { summary: decode_head(head)?, ..Model::default() };
    let mut i = 1;
    while i < lines.len() {
        let l = &lines[i];
        if is_error_start(l) {
            m.errors.extend((i..lines.len()).map(|j| (j, lines[j].clone())));
            break;
        }
        if let Some(w) = l.strip_prefix("warn: ") {
            m.warnings.push(w.to_string());
        } else if let Some(names) = l.strip_prefix("added: ") {
            m.directs.extend(names.split(", ").map(|t| ('+', t.to_string())));
        } else if let Some(names) = l.strip_prefix("removed: ") {
            m.directs.extend(names.split(", ").map(|t| ('-', t.to_string())));
        } else {
            m.notices.push(l.clone());
        }
        i += 1;
    }
    Some(m)
}

/// `Some(None)` for `failed`, `Some(Some(summary))` for the success head.
fn decode_head(head: &str) -> Option<Option<Summary>> {
    if head == "failed" || head.starts_with("failed | ") {
        return Some(None);
    }
    let mut parts = head.split(" | ");
    let first = parts.next()?;
    let total = if first == "installed" {
        None
    } else {
        let n = first.strip_prefix("installed: ")?.strip_suffix(" packages")?;
        Some(number(n)?)
    };
    let mut counts = None;
    let mut time = None;
    for p in parts {
        if p == "no changes" || p.split(", ").all(|x| x.split_once(' ').is_some_and(|(_, w)| matches!(w, "added" | "removed" | "updated"))) {
            let mut c = Counts::default();
            if p != "no changes" {
                for x in p.split(", ") {
                    let (n, w) = x.split_once(' ')?;
                    let n = number(n)?;
                    match w {
                        "added" => c.added = n,
                        "removed" => c.removed = n,
                        _ => c.updated = n,
                    }
                }
            }
            counts = Some(c);
        } else if is_duration(p) {
            time = Some(p.to_string());
        } else {
            return None;
        }
    }
    Some(Some(Summary { total, counts, time }))
}

// ── Tests of the parser itself ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const NPM_OK: &str = "added 48 packages, and audited 49 packages in 2s

3 packages are looking for funding
  run `npm fund` for details

5 vulnerabilities (3 moderate, 2 critical)

Some issues need review, and may require choosing
a different dependency.

Run `npm audit` for details.
";

    #[test]
    fn parses_npm_summary_and_notices() {
        let mut lines = text_lines("npm warn deprecated request@2.88.2: request has been deprecated\n");
        lines.extend(text_lines(NPM_OK));
        let m = parse_lines(&lines).unwrap();
        let s = m.summary.clone().unwrap();
        assert_eq!(s.total, Some(49));
        assert_eq!(s.counts, Some(Counts { added: 48, removed: 0, updated: 0 }));
        assert_eq!(s.time.as_deref(), Some("2s"));
        assert_eq!(m.warnings.len(), 2);
        assert_eq!(m.warnings[0], "deprecated request@2.88.2: request has been deprecated");
        assert_eq!(m.warnings[1], "5 vulnerabilities (3 moderate, 2 critical)");
        assert!(m.notices.iter().any(|n| n == "  run `npm fund` for details"));
        assert!(m.notices.iter().any(|n| n == "a different dependency."));
    }

    #[test]
    fn up_to_date_has_zero_counts_and_no_total_is_allowed() {
        let m = parse_lines(&text_lines("up to date, audited 2 packages in 1s\n\nfound 0 vulnerabilities\n")).unwrap();
        assert_eq!(normal_lines(&m)[0], "installed: 2 packages | no changes | 1s");
        let m = parse_lines(&text_lines("added 1 package in 2s\n")).unwrap();
        assert_eq!(normal_lines(&m)[0], "installed | 1 added | 2s");
    }

    #[test]
    fn pnpm_packages_block_and_directs() {
        let raw = text_lines("Progress: resolved 1, reused 0, downloaded 0, added 0\n\
            Packages: +48\n\
            ++++++++++++++++++++++++++++++++++++++++++++++++\n\
            Progress: resolved 48, reused 0, downloaded 48, added 48, done\n\n\
            dependencies:\n\
            + lodash 4.18.1\n\
            + request 2.88.2 deprecated\n\n\
            Done in 4.4s using pnpm v10.8.0\n");
        let m = parse_lines(&raw).unwrap();
        assert_eq!(normal_lines(&m)[0], "installed | 48 added | 4.4s");
        assert_eq!(m.directs[1], ('+', "request@2.88.2 deprecated".to_string()));
        assert!(m.notices.iter().any(|n| n == "using pnpm v10.8.0"));
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_lines(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_lines(&text_lines("npm warn something\n")).is_none(), "no summary and no error");
        assert!(parse_lines(&text_lines("added 1 package in 2s\nsurprise shape\n")).is_none());
    }

    #[test]
    fn a_summary_with_an_error_is_not_understood() {
        let raw = text_lines("added 1 package in 2s\nnpm error code E404\n");
        assert!(parse_lines(&raw).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let raw = text_lines("npm warn deprecated x@1.0.0: old\nadded 2 packages, removed 1 package, and audited 9 packages in 900ms\n");
        let m = parse_lines(&raw).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn matches_install_commands_of_the_four_tools() {
        for cmd in ["npm install", "npm i", "npm ci", "npm install lodash --save", "pnpm install", "pnpm add x", "yarn install", "yarn add x", "bun install", "bun add x"] {
            assert!(install_command(cmd), "{cmd}");
        }
        for cmd in ["npm run build", "npm test", "yarn build", "git install", "pnpm run install"] {
            assert!(!install_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn ultra_failure_shows_the_package_and_the_message() {
        let raw = text_lines("npm error code E404\nnpm error 404 'squeez-no-such@^1.0.0' is not in this registry.\nnpm error A complete log of this run can be found in: /x/y.log\n");
        let m = parse_lines(&raw).unwrap();
        let ultra = ultra_lines(&m);
        assert_eq!(ultra[0], "fail: install");
        assert_eq!(ultra[1], "ERROR squeez-no-such@^1.0.0 (E404)");
        assert_eq!(ultra[2], "  404 'squeez-no-such@^1.0.0' is not in this registry.");
    }
}
