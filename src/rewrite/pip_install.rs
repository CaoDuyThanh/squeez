//! `pip install`, `pip3 install`, `python -m pip install`, `uv pip install`,
//! `uv add` (`docs/command-formats.md` section 2.2).
//!
//! pip and uv share one parser: their line shapes do not overlap (`Collecting`,
//! `Successfully installed`, `Requirement already satisfied` for pip;
//! `Resolved N packages in T`, ` + name==ver`, `  × ...` for uv), so one pass
//! reads both and the oracle needs no command.
//!
//! The model: the installed and the uninstalled `name-version` tokens (pip) or
//! `name==version` tokens (uv), the requirements already satisfied (pip), the
//! downloads and cache hits, warnings, notices (`[notice]`, uv phase timings,
//! banners: verbatim) and the error region (from the first error line to the
//! end, verbatim).
//!
//! Counts are not stored: they are derived from the lists (a name in both
//! lists is an update), so Normal and Ultra compute them the same way on both
//! sides of the oracle. Progress lines (`Collecting`, `Installing collected
//! packages`, `Attempting uninstall`, `.metadata` fetches, bars) carry no fact.
//!
//! Normal:
//! ```text
//! installed | 2 added, 1 removed, 1 updated | 4.4s
//! downloaded: requests-2.34.2-py3-none-any.whl (73 kB)
//! cached: idna-3.20-py3-none-any.whl (69 kB)
//! added: idna-3.20, requests-2.34.2
//! removed: requests-2.33.0
//! satisfied in ./venv/lib/python3.13/site-packages: requests 2.34.2; certifi 2026.11.20 (from requests)
//! <notices, verbatim>
//! <errors, verbatim>
//! ```
//! Ultra success is ONE line: `ok: install | +2 -1 ~1 | 4.4s`. Ultra failure is
//! `fail: install`, then per failing unit `ERROR <id>` (the requirement or
//! package named by the tool) and up to eight message lines, then the last 15 raw
//! lines not already shown.

use std::collections::BTreeSet;
use super::generic::{ULTRA_MESSAGE_LINES, ULTRA_TAIL_LINES};
use super::columns::is_digits;

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;


pub struct PipInstall;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Counts {
    pub added: usize,
    pub removed: usize,
    pub updated: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub counts: Counts,
    /// uv phase timings, summed and printed (`1.45s`); pip prints none.
    pub time: Option<String>,
}

/// A requirement that pip reports as already satisfied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Satisfied {
    /// `charset_normalizer<4,>=2`
    pub req: String,
    /// `requests` when pip says `(from requests)`.
    pub from: Option<String>,
    pub version: String,
    pub location: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The cleaned input lines (empty for a model decoded from Normal output).
    pub raw: Vec<String>,
    /// `None` on a failed install.
    pub summary: Option<Summary>,
    /// Tokens of the installed packages: `requests-2.34.2` (pip), `requests==2.34.2` (uv).
    pub installed: Vec<String>,
    pub removed: Vec<String>,
    pub satisfied: Vec<Satisfied>,
    /// `(cached, "file (size)")`.
    pub fetched: Vec<(bool, String)>,
    pub warnings: Vec<String>,
    /// Verbatim notice lines, in order.
    pub notices: Vec<String>,
    /// Error region: (index in `raw`, verbatim line).
    pub errors: Vec<(usize, String)>,
}

impl Rewriter for PipInstall {
    type Model = Model;

    fn name(&self) -> &'static str {
        "pip_install"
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

/// `pip install`, `pip3 install`, `python -m pip install`, `uv pip install`, `uv add`.
pub fn install_command(cmd: &str) -> bool {
    let w: Vec<&str> = cmd.split_whitespace().collect();
    let mut i = 0;
    while i < w.len() && matches!(w[i], "python" | "python3" | "-m") {
        i += 1;
    }
    match w.get(i).copied() {
        Some("pip" | "pip3") => w.get(i + 1) == Some(&"install"),
        Some("uv") => match w.get(i + 1).copied() {
            Some("add") => true,
            Some("pip") => w.get(i + 2) == Some(&"install"),
            _ => false,
        },
        _ => false,
    }
}

// ── Shapes ───────────────────────────────────────────────────────────────────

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

/// `181ms` -> 181.0 ms, `1.25s` -> 1250.0 ms.
fn millis(s: &str) -> Option<f64> {
    if let Some(n) = s.strip_suffix("ms") {
        return n.parse().ok();
    }
    if let Some(n) = s.strip_suffix('s') {
        return n.parse::<f64>().ok().map(|v| v * 1000.0);
    }
    s.strip_suffix('m')?.parse::<f64>().ok().map(|v| v * 60_000.0)
}

fn format_time(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{}ms", ms.round() as u64)
    } else {
        format!("{:.2}s", ms / 1000.0)
    }
}

/// The first line of an error region: pip `ERROR: ...`, pip/uv `error: ...`,
/// uv `  × ...`. Everything after it is error text.
fn is_error_start(line: &str) -> bool {
    line.starts_with("ERROR: ") || line.starts_with("error: ") || line.starts_with("  × ")
}

fn is_normal_head(line: &str) -> bool {
    line == "failed" || line.starts_with("failed | ") || line == "installed" || line.starts_with("installed | ")
}

/// uv phase lines: `Resolved 5 packages in 1.25s`, `Audited 1 package in 4ms`.
fn uv_phase(t: &str) -> Option<Option<f64>> {
    let mut words = t.split_whitespace();
    let word = words.next()?;
    if !matches!(word, "Resolved" | "Prepared" | "Installed" | "Audited" | "Uninstalled") {
        return None;
    }
    let n = words.next()?;
    if !is_digits(n) {
        return None;
    }
    match words.next()? {
        "package" | "packages" => {}
        _ => return None,
    }
    match (words.next(), words.next(), words.next()) {
        (None, None, None) => Some(None),
        (Some("in"), Some(d), None) if is_duration(d) => Some(millis(d)),
        _ => None,
    }
}

/// pip `Requirement already satisfied: requests in ./venv/... (from x) (2.34.2)`.
fn parse_satisfied(rest: &str) -> Option<Satisfied> {
    let (head, version) = rest.rsplit_once(" (")?;
    let version = version.strip_suffix(')')?.to_string();
    let (head, from) = match head.strip_suffix(')').and_then(|h| h.rsplit_once(" (from ")) {
        Some((h, f)) if !f.is_empty() => (h, Some(f.to_string())),
        _ => (head, None),
    };
    let (req, location) = head.split_once(" in ")?;
    if req.is_empty() || location.is_empty() {
        return None;
    }
    Some(Satisfied { req: req.to_string(), from, version, location: location.to_string() })
}

/// A progress line that carries no fact.
fn is_progress(t: &str) -> bool {
    t.starts_with("Collecting ")
        || t.starts_with("Installing collected packages:")
        || t.starts_with("Attempting uninstall:")
        || t.starts_with("Found existing installation:")
        || t.starts_with("Uninstalling ")
        || (t.starts_with("Using cached ") && t.ends_with(')') && t.contains(".metadata ("))
        || t.starts_with('━')
        || t.starts_with('╸')
}

/// `name-version` -> `name`; `name==version` -> `name`.
fn token_name(token: &str) -> &str {
    if let Some((name, _)) = token.split_once("==") {
        return name;
    }
    token.rsplit_once('-').map_or(token, |(name, _)| name)
}

/// A name in both lists is an update: it counts once, not as an add and a remove.
pub fn derive_counts(installed: &[String], removed: &[String]) -> Counts {
    let added_names: BTreeSet<&str> = installed.iter().map(|t| token_name(t)).collect();
    let removed_names: BTreeSet<&str> = removed.iter().map(|t| token_name(t)).collect();
    let updated = added_names.intersection(&removed_names).count();
    Counts {
        added: installed.len().saturating_sub(updated),
        removed: removed.len().saturating_sub(updated),
        updated,
    }
}

// ── Parsing ──────────────────────────────────────────────────────────────────

pub fn parse_lines(lines: &[String]) -> Option<Model> {
    let mut m = Model { raw: lines.to_vec(), ..Model::default() };
    let mut in_errors = false;
    let mut phase_ms: Option<f64> = None;
    let mut phase_seen = false;
    let mut counts_seen = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if in_errors || is_error_start(line) {
            in_errors = true;
            m.errors.push((i, line.clone()));
            continue;
        }
        let t = line.trim();
        if let Some(w) = line.strip_prefix("WARNING: ") {
            m.warnings.push(w.to_string());
            continue;
        }
        if let Some(w) = line.strip_prefix("warning: ") {
            m.warnings.push(w.to_string());
            continue;
        }
        if t.starts_with("[notice]") || t.starts_with("Looking in indexes:") || t.starts_with("Using CPython ") || t.starts_with("Using Python ") || t.starts_with("Creating virtual environment at:") {
            m.notices.push(line.clone());
            continue;
        }
        if let Some(rest) = t.strip_prefix("Requirement already satisfied: ") {
            m.satisfied.push(parse_satisfied(rest)?);
            continue;
        }
        if let Some(rest) = t.strip_prefix("Successfully installed ") {
            m.installed.extend(rest.split_whitespace().map(str::to_string));
            continue;
        }
        if let Some(rest) = t.strip_prefix("Successfully uninstalled ") {
            m.removed.push(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = t.strip_prefix("Downloading ") {
            m.fetched.push((false, rest.to_string()));
            continue;
        }
        if let Some(rest) = t.strip_prefix("Using cached ") {
            if !rest.contains(".metadata (") {
                m.fetched.push((true, rest.to_string()));
            }
            continue;
        }
        if let Some(d) = uv_phase(t) {
            phase_seen = true;
            if let Some(ms) = d {
                phase_ms = Some(phase_ms.unwrap_or(0.0) + ms);
            }
            m.notices.push(t.to_string());
            continue;
        }
        if let Some(tok) = line.strip_prefix(" + ") {
            m.installed.push(tok.trim().to_string());
            counts_seen = true;
            continue;
        }
        if let Some(tok) = line.strip_prefix(" - ") {
            m.removed.push(tok.trim().to_string());
            counts_seen = true;
            continue;
        }
        if is_progress(t) {
            continue;
        }
        return None;
    }
    let time = phase_ms.map(format_time);
    let understood = !m.installed.is_empty() || !m.removed.is_empty() || !m.satisfied.is_empty() || phase_seen || counts_seen;
    if m.errors.is_empty() {
        if !understood {
            return None;
        }
        m.summary = Some(Summary { counts: derive_counts(&m.installed, &m.removed), time });
    } else if !(m.installed.is_empty() && m.removed.is_empty() && m.satisfied.is_empty()) {
        // A failed run lists no installs: an error and a success never mix.
        return None;
    }
    Some(m)
}

// ── Units (for Ultra) ────────────────────────────────────────────────────────

struct Unit {
    id: String,
    start: usize,
    lines: Vec<(usize, String)>,
}

/// The message of an error line: the tool's prefix and box-drawing marks removed.
fn message_text(line: &str) -> String {
    let mut t = line.trim();
    for p in ["ERROR: ", "error: ", "×", "╰─▶", "│"] {
        if let Some(r) = t.strip_prefix(p) {
            t = r.trim();
        }
    }
    t.to_string()
}

/// The package or requirement the tool names: `requirement X`, `found for X`, `Because X was not found`.
fn name_in(texts: &[String]) -> Option<String> {
    for text in texts {
        for marker in ["requirement ", "found for ", "Because "] {
            if let Some(at) = text.find(marker) {
                let word = text[at + marker.len()..].split_whitespace().next()?;
                let word = word.trim_matches(|c: char| matches!(c, '\'' | '"' | '.' | ',' | ':' | '(' | ')'));
                if !word.is_empty() {
                    return Some(word.to_string());
                }
            }
        }
    }
    None
}

fn units(errors: &[(usize, String)]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for (idx, text) in errors {
        if is_error_start(text) || out.is_empty() {
            out.push(Unit { id: String::new(), start: *idx, lines: Vec::new() });
        }
        if text.contains("[notice]") {
            continue;
        }
        let msg = message_text(text);
        if !msg.is_empty() {
            if let Some(u) = out.last_mut() {
                u.lines.push((*idx, msg));
            }
        }
    }
    for u in &mut out {
        let texts: Vec<String> = u.lines.iter().map(|(_, t)| t.clone()).collect();
        u.id = name_in(&texts).unwrap_or_else(|| "error".to_string());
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

fn satisfied_entry(s: &Satisfied) -> String {
    match &s.from {
        Some(f) => format!("{} (from {f}) {}", s.req, s.version),
        None => format!("{} {}", s.req, s.version),
    }
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let head = match &m.summary {
        None => "failed".to_string(),
        Some(s) => {
            let mut parts = vec!["installed".to_string(), counts_normal(&s.counts)];
            parts.extend(s.time.clone());
            parts.join(" | ")
        }
    };
    let mut out = vec![head];
    out.extend(m.warnings.iter().map(|w| format!("warn: {w}")));
    for cached in [false, true] {
        let items: Vec<&str> = m.fetched.iter().filter(|(c, _)| *c == cached).map(|(_, t)| t.as_str()).collect();
        if !items.is_empty() {
            out.push(format!("{}: {}", if cached { "cached" } else { "downloaded" }, items.join(", ")));
        }
    }
    if !m.installed.is_empty() {
        out.push(format!("added: {}", m.installed.join(", ")));
    }
    if !m.removed.is_empty() {
        out.push(format!("removed: {}", m.removed.join(", ")));
    }
    let mut locations: Vec<&str> = Vec::new();
    for s in &m.satisfied {
        if !locations.contains(&s.location.as_str()) {
            locations.push(&s.location);
        }
    }
    for loc in locations {
        let entries: Vec<String> = m.satisfied.iter().filter(|s| s.location == loc).map(satisfied_entry).collect();
        out.push(format!("satisfied in {loc}: {}", entries.join("; ")));
    }
    out.extend(m.notices.iter().cloned());
    out.extend(m.errors.iter().map(|(_, t)| t.clone()));
    out
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    if m.errors.is_empty() {
        let s = m.summary.clone().unwrap_or_default();
        let mut parts = vec!["ok: install".to_string(), counts_compact(&s.counts)];
        parts.extend(s.time);
        return vec![parts.join(" | ")];
    }
    let mut out = vec!["fail: install".to_string()];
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
    for t in &m.installed {
        f.insert(format!("installed:{t}"));
    }
    for t in &m.removed {
        f.insert(format!("removed:{t}"));
    }
    for s in &m.satisfied {
        f.insert(format!("satisfied:{s:?}"));
    }
    for (cached, t) in &m.fetched {
        f.insert(format!("fetched:{cached}|{t}"));
    }
    for w in &m.warnings {
        f.insert(format!("warn:{w}"));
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
    let mut m = Model::default();
    if head != "failed" {
        // The counts are recomputed from the lists below; the time is printed.
        let time = head.split(" | ").nth(2).map(str::to_string);
        m.summary = Some(Summary { counts: Counts::default(), time });
    }
    let mut i = 1;
    while i < lines.len() {
        let l = &lines[i];
        if is_error_start(l) {
            m.errors.extend((i..lines.len()).map(|j| (j, lines[j].clone())));
            break;
        }
        if let Some(w) = l.strip_prefix("warn: ") {
            m.warnings.push(w.to_string());
        } else if let Some(items) = l.strip_prefix("downloaded: ") {
            m.fetched.extend(items.split(", ").map(|t| (false, t.to_string())));
        } else if let Some(items) = l.strip_prefix("cached: ") {
            m.fetched.extend(items.split(", ").map(|t| (true, t.to_string())));
        } else if let Some(items) = l.strip_prefix("added: ") {
            m.installed.extend(items.split(", ").map(str::to_string));
        } else if let Some(items) = l.strip_prefix("removed: ") {
            m.removed.extend(items.split(", ").map(str::to_string));
        } else if let Some(rest) = l.strip_prefix("satisfied in ") {
            let (loc, entries) = rest.split_once(": ")?;
            for e in entries.split("; ") {
                m.satisfied.push(decode_satisfied(e, loc)?);
            }
        } else {
            m.notices.push(l.clone());
        }
        i += 1;
    }
    // The counts are derived from the lists, as the parser derives them.
    if let Some(s) = m.summary.as_mut() {
        s.counts = derive_counts(&m.installed, &m.removed);
    }
    Some(m)
}

fn decode_satisfied(entry: &str, location: &str) -> Option<Satisfied> {
    let (head, version) = entry.rsplit_once(' ')?;
    let (req, from) = match head.strip_suffix(')').and_then(|h| h.rsplit_once(" (from ")) {
        Some((r, f)) => (r, Some(f.to_string())),
        None => (head, None),
    };
    Some(Satisfied { req: req.to_string(), from, version: version.to_string(), location: location.to_string() })
}

// ── Tests of the parser itself ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    #[test]
    fn pip_install_and_already_satisfied() {
        let raw = text_lines("Collecting requests\n  Using cached requests-2.34.2-py3-none-any.whl (73 kB)\n\
            Installing collected packages: idna, requests\n\
            Successfully installed idna-3.20 requests-2.34.2\n\
            Requirement already satisfied: charset_normalizer<4,>=2 in ./v/lib/python3.13/site-packages (from requests) (3.5.3)\n\
            Requirement already satisfied: urllib3 in ./v/lib/python3.13/site-packages (2.8.0)\n");
        let m = parse_lines(&raw).unwrap();
        assert_eq!(m.installed, vec!["idna-3.20".to_string(), "requests-2.34.2".to_string()]);
        assert_eq!(m.satisfied[0].from.as_deref(), Some("requests"));
        assert_eq!(m.satisfied[1].version, "2.8.0");
        assert_eq!(normal_lines(&m)[0], "installed | 2 added");
    }

    #[test]
    fn uv_phases_sum_into_one_time_and_plus_minus_lines_make_updates() {
        let raw = text_lines("Resolved 2 packages in 1.25s\nPrepared 2 packages in 182ms\nInstalled 2 packages in 13ms\n + a==2.0\n - a==1.0\n + b==1\n");
        let m = parse_lines(&raw).unwrap();
        let s = m.summary.unwrap();
        assert_eq!(s.time.as_deref(), Some("1.45s"));
        assert_eq!(s.counts, Counts { added: 1, removed: 0, updated: 1 });
    }

    #[test]
    fn plain_text_and_unknown_shapes_are_not_parsed() {
        assert!(parse_lines(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_lines(&text_lines("Collecting requests\nsurprise\n")).is_none());
    }

    #[test]
    fn no_match_failure_names_the_requirement() {
        let raw = text_lines("ERROR: Could not find a version that satisfies the requirement squeez-x (from versions: none)\nERROR: No matching distribution found for squeez-x\n");
        let m = parse_lines(&raw).unwrap();
        assert!(m.summary.is_none());
        let ultra = ultra_lines(&m);
        assert_eq!(ultra[1], "ERROR squeez-x");
    }

    #[test]
    fn matches_pip_and_uv_install_commands() {
        for cmd in ["pip install requests", "pip3 install -r x.txt", "python3 -m pip install x", "uv pip install x", "uv add requests"] {
            assert!(install_command(cmd), "{cmd}");
        }
        for cmd in ["pip list", "uv run pytest", "pip freeze", "uv sync", "npm install"] {
            assert!(!install_command(cmd), "{cmd}");
        }
    }
}
