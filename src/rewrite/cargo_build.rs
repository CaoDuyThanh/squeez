//! `cargo build`, `cargo check` and `cargo clippy` (`docs/command-formats.md`
//! section 2.2).
//!
//! The parser reads cargo's top-level lines: `Compiling` and `Checking` (a local
//! crate when its source is in parentheses, a registry crate otherwise),
//! `Downloaded` and `Downloading` (a crate name and version), the progress lines
//! (`Updating`, `Locking`, ...), the `Finished` line, diagnostic blocks
//! (`warning:`, `error:`, `error[CODE]:`, each running to the next blank line)
//! and cargo's own summary lines. Any other top-level line makes `parse` return
//! `None`, and the generic renderer takes over.
//!
//! Normal: the header `build: <crate> | <profile> | <time>`, the progress lines,
//! `deps: N compiled` (registry crates are folded into the count, a local crate
//! line is kept), every diagnostic block verbatim grouped by file in compiler
//! order, the footer `errors: N | warnings: M`, then cargo's summary lines.
//!
//! Ultra, success: `ok: built | warnings: N | <time>`. Ultra, failure:
//! `error: N | warn: M`, one line per error (`CODE location message`), then the
//! warnings grouped by lint with their count and first location.

use super::columns::{counted, is_elapsed};
use super::columns::is_digits;
use super::paths::{is_program};
use crate::rewrite::make_gcc::program_index;
use crate::rewrite::{Facts, Rewriter};

/// Top-level progress lines that carry no crate name and no diagnostic.
const PROGRESS_PREFIXES: &[&str] = &[
    "Updating ",
    "Locking ",
    "Adding ",
    "Removing ",
    "Blocking waiting for file lock",
    "Downloading crates",
];

pub struct CargoBuild;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Error,
    Warning,
}

/// One diagnostic block, verbatim in `lines` (the header is `lines[0]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub kind: Kind,
    /// `E0308` in `error[E0308]: ...`.
    pub code: Option<String>,
    /// The lint of a `#[warn(...)]` or `#[deny(...)]` note, when there is one.
    pub lint: Option<String>,
    /// The header text after the kind and code.
    pub message: String,
    /// `src/main.rs:2:22` from the first ` --> ` line.
    pub location: Option<String>,
    /// The text after the primary `^^^` marker of the code frame.
    pub label: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Progress lines (`Updating`, `Locking`, ...), verbatim.
    pub pre: Vec<String>,
    /// `Compiling` and `Checking` lines of local crates, verbatim.
    pub local: Vec<String>,
    /// Registry crates compiled or checked (folded).
    pub compiled: usize,
    /// `Downloaded` and `Downloading` lines of crates (folded).
    pub downloaded: usize,
    /// `dev [unoptimized + debuginfo]`, from the `Finished` line.
    pub profile: Option<String>,
    /// `0.21s`, from the `Finished` line.
    pub time: Option<String>,
    /// Diagnostic blocks in compiler order.
    pub diags: Vec<Diag>,
    /// Cargo's summary lines (`error: could not compile ...`), verbatim.
    pub tail: Vec<String>,
    /// Cargo's `warning: \`pkg\` (bin "pkg") generated N warnings` line, when it parses.
    pub generated: Option<Generated>,
}

/// Cargo's per-target summary line, parsed: `warning: \`pkg\` (bin "pkg")
/// generated 3 warnings (run \`cargo clippy --fix ...\` to apply 1 suggestion)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    /// The package name in backticks.
    pub name: String,
    /// `bin`, `lib`, `example`, ...
    pub kind: String,
    /// The target name in quotes.
    pub target: String,
    pub count: usize,
    /// `N` of `to apply N suggestion`, when the line has that hint.
    pub fixable: Option<usize>,
    /// The line as printed (empty for a line rebuilt from a Normal rendering).
    pub raw: String,
}

impl Generated {
    /// Normal can carry this line as a footer suffix only when the footer can
    /// rebuild it: the target is the package, and the count is the diagnostics'.
    fn compressible(&self, warnings: usize) -> bool {
        self.name == self.target && self.count == warnings
    }
}

impl Model {
    fn errors(&self) -> usize {
        self.diags.iter().filter(|d| d.kind == Kind::Error).count()
    }

    fn warnings(&self) -> usize {
        self.diags.iter().filter(|d| d.kind == Kind::Warning).count()
    }
}

impl Rewriter for CargoBuild {
    type Model = Model;

    fn name(&self) -> &'static str {
        "cargo_build"
    }

    /// The first word after `cargo` that is not a `+toolchain` is `build`,
    /// `check` or `clippy`. `cargo test` and `cargo nextest` are other families.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let Some(i) = program_index(&words) else {
            return false;
        };
        if !is_program(words[i], "cargo") {
            return false;
        }
        words
            .iter()
            .skip(i + 1)
            .find(|w| !w.starts_with('+'))
            .is_some_and(|w| matches!(*w, "build" | "check" | "clippy"))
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
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let model = if is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

// ── Parsing ──────────────────────────────────────────────────────────────────

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        let t = line.trim();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if is_summary(line) {
            match parse_generated(line) {
                Some(g) if m.generated.is_none() => m.generated = Some(g),
                _ => m.tail.push(line.to_string()),
            }
            i += 1;
            continue;
        }
        if header_parts(line).is_some() {
            let end = block_end(lines, i);
            m.diags.push(Diag::from_block(&lines[i..end])?);
            i = end;
            continue;
        }
        if t.starts_with("Finished ") {
            if m.profile.is_some() {
                return None;
            }
            let (profile, time) = parse_finished(t)?;
            m.profile = Some(profile);
            m.time = Some(time);
        } else if t.starts_with("Compiling ") || t.starts_with("Checking ") {
            if is_local(t) {
                m.local.push(line.to_string());
            } else if t.split_whitespace().count() == 3 {
                m.compiled += 1;
            } else {
                return None;
            }
        } else if t.starts_with("Downloaded ") || t.starts_with("Downloading ") {
            if is_versioned_crate(t) {
                m.downloaded += 1;
            } else if t.starts_with("Downloading ") {
                m.pre.push(line.to_string());
            } else {
                return None;
            }
        } else if is_progress(t) {
            m.pre.push(line.to_string());
        } else {
            // Not a shape this family understands.
            return None;
        }
        i += 1;
    }
    // A success always ends with the `Finished` line; a failure has errors.
    if m.errors() == 0 && m.profile.is_none() {
        return None;
    }
    Some(m)
}

/// `error[E0308]: msg`, `error: msg`, `warning: msg`: the kind, the code and
/// the message. `None` for any other line.
fn header_parts(line: &str) -> Option<(Kind, Option<String>, String)> {
    if is_summary(line) {
        return None;
    }
    let (kind, rest) = if let Some(r) = line.strip_prefix("error") {
        (Kind::Error, r)
    } else if let Some(r) = line.strip_prefix("warning") {
        (Kind::Warning, r)
    } else {
        return None;
    };
    if let Some(r) = rest.strip_prefix('[') {
        let (code, msg) = r.split_once("]: ")?;
        Some((kind, Some(code.to_string()), msg.to_string()))
    } else {
        let msg = rest.strip_prefix(": ")?;
        Some((kind, None, msg.to_string()))
    }
}

/// Cargo's own lines after the diagnostics: the per-crate warning count, the
/// failure summary, the error-code hints.
fn is_summary(line: &str) -> bool {
    (line.starts_with("warning: `") && line.contains(" generated "))
        || line.starts_with("error: could not compile `")
        || line.starts_with("error: aborting due to ")
        || line.starts_with("warning: build failed, waiting for other jobs")
        || (line.starts_with("warning: ")
            && (line.ends_with(" warnings emitted") || line.ends_with(" warning emitted")))
        || line.starts_with("For more information about this error")
        || line.starts_with("Some errors have detailed explanations")
}

/// `warning: \`pkg\` (bin "pkg") generated 3 warnings (run \`...\` to apply 1
/// suggestion)`. `None` for any other shape: the line then stays verbatim.
fn parse_generated(line: &str) -> Option<Generated> {
    let rest = line.strip_prefix("warning: `")?;
    let (name, rest) = rest.split_once("` (")?;
    let (target_part, rest) = rest.split_once(") generated ")?;
    let (kind, quoted) = target_part.split_once(' ')?;
    let target = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut words = rest.splitn(3, ' ');
    let count: usize = words.next()?.parse().ok()?;
    if !matches!(words.next()?, "warning" | "warnings") {
        return None;
    }
    let fixable = match words.next() {
        None => None,
        Some(hint) => {
            if !(hint.starts_with("(run `") && hint.ends_with(')')) {
                return None;
            }
            let after = &hint[hint.find("to apply ")? + "to apply ".len()..];
            let n: usize = after.split_whitespace().next()?.parse().ok()?;
            Some(n)
        }
    };
    Some(Generated {
        name: name.to_string(),
        kind: kind.to_string(),
        target: target.to_string(),
        count,
        fixable,
        raw: line.to_string(),
    })
}

/// The end (exclusive) of the diagnostic block that starts at `start`: the next
/// blank line, or the end of the output.
/// A diagnostic block ends at a blank line, at the next diagnostic header, or at
/// cargo's own summary: compilers separate blocks with a blank line, but a
/// block that runs straight into the next header must not swallow it.
fn block_end(lines: &[String], start: usize) -> usize {
    let mut end = start + 1;
    while end < lines.len() {
        let l = lines[end].as_str();
        if l.trim().is_empty() || header_parts(l).is_some() || is_summary(l) {
            break;
        }
        end += 1;
    }
    end
}

/// `Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s` (clippy)
/// and `Finished dev [unoptimized + debuginfo] target(s) in 0.59s` (build).
fn parse_finished(t: &str) -> Option<(String, String)> {
    let rest = t.strip_prefix("Finished ")?;
    let (name, rest) = match rest.strip_prefix('`') {
        Some(r) => r.split_once("` profile ")?,
        None => rest.split_once(' ')?,
    };
    let (body, time) = rest.rsplit_once(" target(s) in ")?;
    if !is_elapsed(time.trim()) {
        return None;
    }
    let body = body.trim();
    let profile = if body.is_empty() { name.to_string() } else { format!("{name} {body}") };
    Some((profile, time.trim().to_string()))
}

/// `Compiling name v1.2.3 (/path)`: a local crate has its source in parentheses.
fn is_local(t: &str) -> bool {
    t.contains(" (") && t.ends_with(')')
}

/// `Downloaded name v1.2.3`: the last word is a version.
fn is_versioned_crate(t: &str) -> bool {
    let words: Vec<&str> = t.split_whitespace().collect();
    words.len() == 3
        && words[2].starts_with('v')
        && words[2][1..].starts_with(|c: char| c.is_ascii_digit())
}

fn is_progress(t: &str) -> bool {
    PROGRESS_PREFIXES.iter().any(|p| t.starts_with(p))
}

impl Diag {
    fn from_block(block: &[String]) -> Option<Diag> {
        let (kind, code, header_message) = header_parts(&block[0])?;
        // Some output puts the location on the header line: `warning: msg --> path:l:c`.
        let (message, inline_location) = match header_message.split_once(" --> ") {
            Some((msg, loc)) => (msg.to_string(), Some(loc.to_string())),
            None => (header_message, None),
        };
        let location = block
            .iter()
            .find_map(|l| l.trim_start().strip_prefix("--> ").map(str::to_string))
            .or(inline_location);
        Some(Diag {
            kind,
            code,
            lint: lint_of(block),
            message,
            location,
            label: primary_label(block),
            lines: block.to_vec(),
        })
    }
}

/// The lint named by the first `#[warn(...)]` or `#[deny(...)]` note.
fn lint_of(block: &[String]) -> Option<String> {
    for l in block {
        for marker in ["#[warn(", "#[deny("] {
            let Some(p) = l.find(marker) else { continue };
            let name = l[p + marker.len()..].split(')').next().unwrap_or("");
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// The text after the first `^^^` marker of the code frame.
fn primary_label(block: &[String]) -> Option<String> {
    for l in block.iter().skip(1) {
        let Some(bar) = l.find('|') else { continue };
        let frame = &l[bar + 1..];
        let Some(p) = frame.find('^') else { continue };
        let run = frame[p..].chars().take_while(|c| *c == '^').count();
        let rest = frame[p + run..].trim();
        return (!rest.is_empty()).then(|| rest.to_string());
    }
    None
}

/// The file part of `src/main.rs:2:22`, `src/main.rs:2` or `src/main.rs`.
fn file_of(location: &str) -> &str {
    let parts: Vec<&str> = location.rsplitn(3, ':').collect();
    match parts.as_slice() {
        [col, line, file] if is_digits(col) && is_digits(line) => file,
        [line, file, ..] if is_digits(line) => file,
        _ => location,
    }
}

// ── Rendering ────────────────────────────────────────────────────────────────

/// `build: ct v0.1.0`, then the profile and the time when the build finished.
fn header(m: &Model) -> String {
    let crate_part = match m.local.as_slice() {
        [] if m.errors() == 0 => "up to date".to_string(),
        [] => "-".to_string(),
        [one] => {
            let words: Vec<&str> = one.split_whitespace().collect();
            if words.len() >= 3 {
                format!("{} {}", words[1], words[2])
            } else {
                "-".to_string()
            }
        }
        many => counted(many.len(), "crate", "crates"),
    };
    let mut parts = vec![format!("build: {crate_part}")];
    parts.extend(m.profile.clone());
    parts.extend(m.time.clone());
    parts.join(" | ")
}

fn deps_line(m: &Model) -> Option<String> {
    let mut parts = Vec::new();
    if m.compiled > 0 {
        parts.push(format!("deps: {} compiled", m.compiled));
    }
    if m.downloaded > 0 {
        parts.push(format!("downloaded: {}", m.downloaded));
    }
    (!parts.is_empty()).then(|| parts.join(" | "))
}

/// `errors: N | warnings: M`, then the target and fixable hint of cargo's own
/// summary line when the footer can carry them: `| bin: pkg | fixable: 1`.
fn footer(m: &Model) -> String {
    let mut s = format!("errors: {} | warnings: {}", m.errors(), m.warnings());
    if let Some(g) = m.generated.as_ref().filter(|g| g.compressible(m.warnings())) {
        s.push_str(&format!(" | {}: {}", g.kind, g.target));
        if let Some(n) = g.fixable {
            s.push_str(&format!(" | fixable: {n}"));
        }
    }
    s
}

fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = vec![header(m)];
    out.extend(m.pre.iter().cloned());
    out.extend(deps_line(m));
    out.extend(m.local.iter().cloned());
    // Diagnostics grouped by file; groups in the order their first block came.
    let mut groups: Vec<(&str, Vec<&Diag>)> = Vec::new();
    for d in &m.diags {
        let key = d.location.as_deref().map_or("", file_of);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(d),
            None => groups.push((key, vec![d])),
        }
    }
    for (key, diags) in groups {
        if !key.is_empty() {
            out.push(key.to_string());
        }
        for d in diags {
            out.extend(d.lines.iter().cloned());
            out.push(String::new());
        }
    }
    out.push(footer(m));
    if let Some(g) = m.generated.as_ref().filter(|g| !g.compressible(m.warnings())) {
        out.push(g.raw.clone());
    }
    out.extend(m.tail.iter().cloned());
    out
}

fn ultra_lines(m: &Model) -> Vec<String> {
    if m.errors() == 0 {
        let mut line = format!("ok: built | warnings: {}", m.warnings());
        if let Some(t) = &m.time {
            line.push_str(" | ");
            line.push_str(t);
        }
        let mut out = vec![line];
        out.extend(warning_lines(m));
        return out;
    }
    let mut out = vec![format!("error: {} | warn: {}", m.errors(), m.warnings())];
    for d in m.diags.iter().filter(|d| d.kind == Kind::Error) {
        let id = d.code.as_deref().unwrap_or("error");
        let loc = d.location.as_deref().unwrap_or("-");
        let msg = match &d.label {
            Some(label) => format!("{}: {label}", d.message),
            None => d.message.clone(),
        };
        out.push(format!("{id} {loc} {msg}"));
    }
    out.extend(warning_lines(m));
    out
}

/// The warnings grouped by lint, in first-seen order: `warn unused_variables x1
/// (src/main.rs:2:9)`. A warning whose note is missing (cargo prints the note on
/// the first occurrence only) joins the lint of a warning with the same message.
fn warning_lines(m: &Model) -> Vec<String> {
    let warnings: Vec<&Diag> = m.diags.iter().filter(|d| d.kind == Kind::Warning).collect();
    let mut groups: Vec<(String, usize, Option<String>)> = Vec::new();
    for d in &warnings {
        let lint = d.lint.clone().or_else(|| {
            warnings
                .iter()
                .find(|o| o.message == d.message && o.lint.is_some())
                .and_then(|o| o.lint.clone())
        });
        let key = lint
            .or_else(|| d.code.clone())
            .unwrap_or_else(|| d.message.clone());
        match groups.iter_mut().find(|(k, _, _)| *k == key) {
            Some((_, n, _)) => *n += 1,
            None => groups.push((key, 1, d.location.clone())),
        }
    }
    groups
        .into_iter()
        .map(|(key, n, loc)| match loc {
            Some(loc) => format!("warn {key} x{n} ({loc})"),
            None => format!("warn {key} x{n}"),
        })
        .collect()
}

// ── Facts and the decoder ────────────────────────────────────────────────────

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    f.insert(format!("compiled:{}", m.compiled));
    f.insert(format!("downloaded:{}", m.downloaded));
    f.insert(format!("profile:{}", m.profile.as_deref().unwrap_or("")));
    f.insert(format!("time:{}", m.time.as_deref().unwrap_or("")));
    for l in &m.pre {
        f.insert(format!("pre:{}", l.trim()));
    }
    for l in &m.local {
        f.insert(format!("local:{}", l.trim()));
    }
    for d in &m.diags {
        let loc = d.location.as_deref().unwrap_or("");
        f.insert(format!(
            "diag:{:?}|{}|{loc}|{}|{}|{}",
            d.kind,
            d.code.as_deref().unwrap_or(""),
            d.message,
            d.label.as_deref().unwrap_or(""),
            d.lint.as_deref().unwrap_or("")
        ));
        for l in &d.lines {
            let t = l.trim();
            if !t.is_empty() {
                f.insert(format!("diagline:{:?}|{loc}|{t}", d.kind));
            }
        }
    }
    match &m.generated {
        Some(g) if g.compressible(m.warnings()) => f.insert(format!(
            "generated:{}|{}|{}|{}|{}",
            g.name,
            g.kind,
            g.target,
            g.count,
            g.fixable.map_or(String::new(), |n| n.to_string())
        )),
        Some(g) => f.insert(format!("tail:{}", g.raw.trim())),
        None => false,
    };
    f.insert(format!("errors:{}", m.errors()));
    f.insert(format!("warnings:{}", m.warnings()));
    for l in &m.tail {
        f.insert(format!("tail:{}", l.trim()));
    }
    f
}

/// A Normal rendering starts with `build: `. Raw cargo output never does.
fn is_normal_layout(lines: &[String]) -> bool {
    lines.first().is_some_and(|l| l.starts_with("build: "))
}

fn is_pre_line(l: &str) -> bool {
    is_progress(l.trim())
}

fn is_deps_line(l: &str) -> bool {
    let t = l.trim_start();
    t.starts_with("deps: ") || t.starts_with("downloaded: ")
}

fn is_local_line(l: &str) -> bool {
    let t = l.trim();
    (t.starts_with("Compiling ") || t.starts_with("Checking ")) && is_local(t)
}

/// The footer of a Normal rendering: the counts, then the optional `kind: target`
/// and `fixable: K` that carry cargo's summary line.
struct Footer {
    errors: usize,
    warnings: usize,
    /// `(kind, target)`.
    target: Option<(String, String)>,
    fixable: Option<usize>,
}

fn parse_footer(l: &str) -> Option<Footer> {
    let mut parts = l.split(" | ");
    let errors = parts.next()?.strip_prefix("errors: ")?.parse().ok()?;
    let warnings = parts.next()?.strip_prefix("warnings: ")?.parse().ok()?;
    let mut f = Footer { errors, warnings, target: None, fixable: None };
    for p in parts {
        if let Some(n) = p.strip_prefix("fixable: ") {
            f.fixable = Some(n.parse().ok()?);
        } else if f.target.is_none() && f.fixable.is_none() {
            let (kind, target) = p.split_once(": ")?;
            f.target = Some((kind.to_string(), target.to_string()));
        } else {
            return None;
        }
    }
    Some(f)
}

/// Rebuild the model from this family's Normal rendering. `None` when the
/// lines are not one of its renderings or the footer disagrees with the blocks.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let body = lines.first()?.strip_prefix("build: ")?;
    let parts: Vec<&str> = body.split(" | ").collect();
    match parts.len() {
        1 => {}
        3 => {
            m.profile = Some(parts[1].to_string());
            m.time = Some(parts[2].to_string());
        }
        _ => return None,
    }
    let mut i = 1;
    while i < lines.len() && is_pre_line(&lines[i]) {
        m.pre.push(lines[i].clone());
        i += 1;
    }
    if i < lines.len() && is_deps_line(&lines[i]) {
        for part in lines[i].trim_start().split(" | ") {
            if let Some(n) = part.strip_prefix("deps: ").and_then(|p| p.strip_suffix(" compiled")) {
                m.compiled = n.parse().ok()?;
            } else if let Some(n) = part.strip_prefix("downloaded: ") {
                m.downloaded = n.parse().ok()?;
            } else {
                return None;
            }
        }
        i += 1;
    }
    while i < lines.len() && is_local_line(&lines[i]) {
        m.local.push(lines[i].clone());
        i += 1;
    }
    let mut counts = None;
    while i < lines.len() {
        let l = &lines[i];
        if l.trim().is_empty() {
            i += 1;
        } else if let Some(c) = parse_footer(l) {
            counts = Some(c);
            i += 1;
            break;
        } else if header_parts(l).is_some() {
            let end = block_end(lines, i);
            m.diags.push(Diag::from_block(&lines[i..end])?);
            i = end;
        } else {
            // A file heading: it must name the diagnostics that follow.
            let next = lines.get(i + 1)?;
            if next.trim().is_empty() || header_parts(next).is_none() {
                return None;
            }
            i += 1;
        }
    }
    let footer = counts?;
    if footer.errors != m.errors() || footer.warnings != m.warnings() {
        return None;
    }
    if let Some((kind, target)) = footer.target {
        m.generated = Some(Generated {
            name: target.clone(),
            kind,
            target,
            count: footer.warnings,
            fixable: footer.fixable,
            raw: String::new(),
        });
    }
    m.tail = lines[i..].to_vec();
    Some(m)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const CLIPPY: &str = "    Checking demo v0.2.0 (/p/demo)
warning: unused variable: `unused`
 --> src/main.rs:2:9
  |
2 |     let unused = 5;
  |         ^^^^^^ help: prefix it with an underscore: `_unused`
  |
  = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

warning: unused variable: `other`
 --> src/main.rs:9:9
  |
9 |     let other = 1;
  |         ^^^^^ help: prefix it with an underscore: `_other`

warning: `demo` (bin \"demo\") generated 2 warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.09s
";

    const ERROR: &str = "   Compiling errapp v0.1.0 (/p/errapp)
error[E0308]: mismatched types
 --> src/main.rs:2:22
  |
2 |     let label: u32 = \"wide\";
  |                ---   ^^^^^^ expected `u32`, found `&str`
  |                |
  |                expected due to this

For more information about this error, try `rustc --explain E0308`.
error: could not compile `errapp` (bin \"errapp\") due to 1 previous error
";

    #[test]
    fn matches_build_check_and_clippy_with_a_toolchain_or_flags() {
        assert!(CargoBuild.matches("cargo build"));
        assert!(CargoBuild.matches("cargo build --release"));
        assert!(CargoBuild.matches("cargo +stable check --all-targets"));
        assert!(CargoBuild.matches("cargo clippy -- -D warnings"));
        assert!(!CargoBuild.matches("cargo test"));
        assert!(!CargoBuild.matches("cargo nextest run"));
        assert!(!CargoBuild.matches("cargo build-helper"));
        assert!(!CargoBuild.matches("grep cargo build log.txt"));
    }

    #[test]
    fn parses_the_success_summary_and_the_local_crate() {
        let m = parse_model(&text_lines(CLIPPY)).unwrap();
        assert_eq!(m.local, vec!["    Checking demo v0.2.0 (/p/demo)".to_string()]);
        assert_eq!(m.profile.as_deref(), Some("dev [unoptimized + debuginfo]"));
        assert_eq!(m.time.as_deref(), Some("0.09s"));
        assert_eq!(m.diags.len(), 2);
        assert_eq!(m.diags[0].lint.as_deref(), Some("unused_variables"));
        assert_eq!(m.diags[0].label.as_deref(), Some("help: prefix it with an underscore: `_unused`"));
        let generated = m.generated.as_ref().expect("the generated-warnings line is parsed");
        assert_eq!(generated.name, "demo");
        assert_eq!(generated.kind, "bin");
        assert_eq!(generated.target, "demo");
        assert_eq!(generated.count, 2);
        assert_eq!(generated.fixable, None, "no suggestion hint in this line");
        assert!(m.tail.is_empty(), "nothing else follows the summary");
    }

    #[test]
    fn parses_a_failure_without_a_finished_line() {
        let m = parse_model(&text_lines(ERROR)).unwrap();
        assert!(m.profile.is_none());
        assert_eq!(m.diags.len(), 1);
        assert_eq!(m.diags[0].code.as_deref(), Some("E0308"));
        assert_eq!(m.diags[0].location.as_deref(), Some("src/main.rs:2:22"));
        assert_eq!(m.diags[0].label.as_deref(), Some("expected `u32`, found `&str`"));
        assert_eq!(m.tail.len(), 2, "the `For more information` hint and the `could not compile` line");
    }

    #[test]
    fn registry_crates_are_folded_into_a_count() {
        let text = "    Downloaded serde v1.0.195\n   Compiling serde v1.0.195\n   Compiling syn v2.0.48\n   Compiling demo v0.1.0 (/p/demo)\n    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.00s\n";
        let m = parse_model(&text_lines(text)).unwrap();
        assert_eq!(m.compiled, 2);
        assert_eq!(m.downloaded, 1);
        assert_eq!(m.local.len(), 1);
        let normal = normal_lines(&m);
        assert_eq!(normal[1], "deps: 2 compiled | downloaded: 1");
        assert!(!normal.iter().any(|l| l.contains("serde")), "registry names are folded");
        assert!(normal.iter().any(|l| l == "   Compiling demo v0.1.0 (/p/demo)"));
    }

    #[test]
    fn an_unknown_top_level_line_is_not_parsed() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_model(&text_lines("")).is_none());
        let with_junk = format!("{CLIPPY}surprise line\n");
        assert!(parse_model(&text_lines(&with_junk)).is_none());
    }

    #[test]
    fn a_success_without_a_finished_line_is_not_parsed() {
        assert!(parse_model(&text_lines("   Compiling demo v0.1.0 (/p/demo)\n")).is_none());
    }

    #[test]
    fn the_normal_layout_round_trips_through_the_decoder() {
        for text in [CLIPPY, ERROR] {
            let m = parse_model(&text_lines(text)).unwrap();
            let back = decode_normal(&normal_lines(&m)).unwrap();
            assert_eq!(facts_of(&back), facts_of(&m));
        }
    }

    #[test]
    fn a_footer_that_disagrees_with_the_blocks_is_not_decoded() {
        let m = parse_model(&text_lines(ERROR)).unwrap();
        let mut lines = normal_lines(&m);
        let footer = lines.iter().position(|l| l.starts_with("errors: ")).unwrap();
        lines[footer] = "errors: 2 | warnings: 0".to_string();
        assert!(decode_normal(&lines).is_none());
    }

    #[test]
    fn file_of_drops_the_line_and_column() {
        assert_eq!(file_of("src/main.rs:2:22"), "src/main.rs");
        assert_eq!(file_of("src/main.rs:2"), "src/main.rs");
        assert_eq!(file_of("src/main.rs"), "src/main.rs");
        assert_eq!(file_of("C:\\src\\main.rs:2:22"), "C:\\src\\main.rs");
    }

    #[test]
    fn normal_layout_groups_by_file_and_carries_cargos_summary_in_the_footer() {
        let m = parse_model(&text_lines(CLIPPY)).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(normal[0], "build: demo v0.2.0 | dev [unoptimized + debuginfo] | 0.09s");
        assert_eq!(normal.iter().filter(|l| *l == "src/main.rs").count(), 1, "one heading per file");
        // The target and count of cargo's summary line are in the footer; the line
        // itself is not repeated.
        assert_eq!(normal.last().unwrap(), "errors: 0 | warnings: 2 | bin: demo");
        assert!(!normal.iter().any(|l| l.starts_with("warning: `demo`")));
    }

    #[test]
    fn cargos_summary_stays_verbatim_when_the_footer_cannot_rebuild_it() {
        // The package and the target differ: the footer cannot carry the line.
        let mut lines = text_lines(CLIPPY);
        for l in &mut lines {
            *l = l.replace("warning: `demo` (bin \"demo\")", "warning: `pkg` (bin \"demo\")");
        }
        let m = parse_model(&lines).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(normal.last().unwrap(), "warning: `pkg` (bin \"demo\") generated 2 warnings");
        assert!(normal.contains(&"errors: 0 | warnings: 2".to_string()));
        assert_eq!(decode_normal(&normal).unwrap().tail, vec!["warning: `pkg` (bin \"demo\") generated 2 warnings".to_string()]);
    }

    #[test]
    fn normal_layout_folds_registry_crates_and_keeps_the_failure_summary() {
        let m = parse_model(&text_lines(ERROR)).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(normal[0], "build: errapp v0.1.0");
        assert_eq!(normal.last().unwrap(), "error: could not compile `errapp` (bin \"errapp\") due to 1 previous error");
        assert!(normal.contains(&"errors: 1 | warnings: 0".to_string()));
    }

    #[test]
    fn primary_label_is_the_text_after_the_carets() {
        let block = text_lines("error[E0425]: cannot find value `x`\n --> a.rs:1:5\n  |\n1 |     x\n  |     ^ not found in this scope\n");
        assert_eq!(primary_label(&block).as_deref(), Some("not found in this scope"));
    }

    /// T-304: a build that takes a minute ends with `in 1m 05s`, as cargo prints it (captured).
    #[test]
    fn a_finished_line_of_minutes_is_read_as_the_build_time() {
        let lines = text_lines(
            "   Compiling tp v0.1.0 (/x/tp)\n    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1m 05s\n",
        );
        let m = CargoBuild.parse("cargo build", &lines).expect("the minutes form is a build time");
        assert_eq!(m.time.as_deref(), Some("1m 05s"));
    }
}

