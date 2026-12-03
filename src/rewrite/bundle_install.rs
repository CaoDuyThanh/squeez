//! `bundle install` (`docs/command-formats.md` section 2.2).
//!
//! Bundler prints one line per gem (`Using X`, `Fetching X`, `Installing X`),
//! notices (`Fetching gem metadata`, `Resolving dependencies...`) and a final
//! `Bundle complete! N Gemfile dependencies, M gems now installed.` line. A
//! failure is a block that starts with a bundler error (`Could not find gem`,
//! `Bundler could not find compatible versions`, `An error occurred while
//! installing`, `Bundler::...`) and runs to the end. Anything else is not
//! understood and `parse` returns `None`.
//!
//! The model: the summary (gems now installed, Gemfile dependencies), the gems
//! in use, fetched and installed (`name version`), warnings, notices (verbatim)
//! and the error region (verbatim). Bundler prints no times, so none are kept.
//!
//! Normal:
//! ```text
//! installed: 84 gems | 18 Gemfile dependencies
//! using: rake 1.2.3, concurrent-ruby 1.2.3, ...
//! fetching: nokogiri 1.16.0
//! added: nokogiri 1.16.0 (native extensions)
//! <notices, verbatim>
//! ```
//! Ultra success is ONE line: `ok: install | +1 | 84 gems`. Ultra failure is
//! `fail: install`, then per failing unit `ERROR <gem>` and up to eight message
//! lines, then the last 15 raw lines not already shown.

use super::columns::counted;
use super::generic::{ULTRA_MESSAGE_LINES, ULTRA_TAIL_LINES};
use std::collections::BTreeSet;

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;


pub struct BundleInstall;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// `M` in `M gems now installed`.
    pub gems: usize,
    /// `N` in `N Gemfile dependencies`.
    pub dependencies: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The cleaned input lines (empty for a model decoded from Normal output).
    pub raw: Vec<String>,
    /// `None` on a failed install.
    pub summary: Option<Summary>,
    /// `name version` tokens.
    pub using: Vec<String>,
    pub fetching: Vec<String>,
    /// `name version`, with the ` (native extensions)` suffix when bundler says so.
    pub installing: Vec<String>,
    pub warnings: Vec<String>,
    pub notices: Vec<String>,
    /// Error region: (index in `raw`, verbatim line).
    pub errors: Vec<(usize, String)>,
}

impl Rewriter for BundleInstall {
    type Model = Model;

    fn name(&self) -> &'static str {
        "bundle_install"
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

/// `bundle install` (and `bundle install --flags`).
pub fn install_command(cmd: &str) -> bool {
    let mut words = cmd.split_whitespace();
    words.next() == Some("bundle") && words.find(|w| !w.starts_with('-')) == Some("install")
}

fn is_error_start(line: &str) -> bool {
    line.starts_with("Could not find gem ")
        || line.starts_with("Bundler could not find ")
        || line.starts_with("Bundler::")
        || line.starts_with("An error occurred while installing ")
}

fn is_normal_head(line: &str) -> bool {
    line == "failed" || line.starts_with("installed: ")
}

/// `name version` after a verb: `Using rake 1.2.3` -> `rake 1.2.3`.
fn gem_of(rest: &str) -> Option<String> {
    let mut words = rest.split_whitespace();
    let name = words.next()?;
    let version = words.next()?;
    if words.next().is_some() {
        return None;
    }
    Some(format!("{name} {version}"))
}

/// `Bundle complete! 18 Gemfile dependencies, 84 gems now installed.`, with an
/// optional ` Use ...` sentence after it (returned as the second value).
fn parse_complete(rest: &str) -> Option<(Summary, Option<String>)> {
    let (main, tail) = match rest.find(" Use ") {
        Some(i) => (&rest[..i], Some(rest[i + 1..].to_string())),
        None => (rest, None),
    };
    let body = main.strip_suffix('.')?;
    let (deps, gems) = body.split_once(", ")?;
    let deps = deps.strip_suffix(" Gemfile dependencies")?.parse().ok()?;
    let gems = gems.strip_suffix(" gems now installed")?.parse().ok()?;
    Some((Summary { gems, dependencies: deps }, tail))
}

pub fn parse_lines(lines: &[String]) -> Option<Model> {
    let mut m = Model { raw: lines.to_vec(), ..Model::default() };
    let mut in_errors = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if in_errors || is_error_start(line) {
            in_errors = true;
            m.errors.push((i, line.clone()));
            continue;
        }
        let t = line.trim_end();
        if let Some(rest) = t.strip_prefix("Bundle complete! ") {
            let (summary, tail) = parse_complete(rest)?;
            if m.summary.is_some() {
                return None;
            }
            m.summary = Some(summary);
            if let Some(tail) = tail {
                m.notices.push(tail);
            }
        } else if let Some(rest) = t.strip_prefix("Using ") {
            m.using.push(gem_of(rest)?);
        } else if let Some(rest) = t.strip_prefix("Fetching gem metadata from ") {
            m.notices.push(format!("Fetching gem metadata from {rest}"));
        } else if let Some(rest) = t.strip_prefix("Fetching ") {
            m.fetching.push(gem_of(rest)?);
        } else if let Some(rest) = t.strip_prefix("Installing ") {
            let (gem, native) = match rest.strip_suffix(" with native extensions") {
                Some(g) => (g, " (native extensions)"),
                None => (rest, ""),
            };
            m.installing.push(format!("{}{native}", gem_of(gem)?));
        } else if t == "Resolving dependencies..." {
            m.notices.push(t.to_string());
        } else if let Some(w) = t.strip_prefix("Warning: ") {
            m.warnings.push(w.to_string());
        } else {
            return None;
        }
    }
    if m.errors.is_empty() {
        m.summary.as_ref()?;
    } else if m.summary.is_some() {
        return None;
    }
    Some(m)
}

// ── Units (for Ultra) ────────────────────────────────────────────────────────

/// The gem a bundler error names: `'nosuchgem (= 9.9)'`, `"foo"`, `installing nokogiri (1.16.0)`.
fn gem_named(line: &str) -> Option<String> {
    for (open, close) in [("gem '", '\''), ("gem \"", '"')] {
        if let Some(at) = line.find(open) {
            let rest = &line[at + open.len()..];
            let name = rest.split([close, ' ', '(']).next()?;
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    let rest = line.split_once("while installing ")?.1;
    rest.split([' ', ',', '(']).next().filter(|s| !s.is_empty()).map(str::to_string)
}

struct Unit {
    id: String,
    start: usize,
    lines: Vec<(usize, String)>,
}

fn units(errors: &[(usize, String)]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for (idx, text) in errors {
        if is_error_start(text) || out.is_empty() {
            let id = gem_named(text).unwrap_or_else(|| "bundle".to_string());
            out.push(Unit { id, start: *idx, lines: Vec::new() });
        }
        let t = text.trim();
        if !t.is_empty() {
            if let Some(u) = out.last_mut() {
                u.lines.push((*idx, t.to_string()));
            }
        }
    }
    out
}

// ── Rendering ────────────────────────────────────────────────────────────────

pub fn normal_lines(m: &Model) -> Vec<String> {
    let head = match &m.summary {
        None => "failed".to_string(),
        Some(s) => format!("installed: {} | {}", counted(s.gems, "gem", "gems"), counted(s.dependencies, "Gemfile dependency", "Gemfile dependencies")),
    };
    let mut out = vec![head];
    out.extend(m.warnings.iter().map(|w| format!("warn: {w}")));
    for (label, items) in [("using", &m.using), ("fetching", &m.fetching), ("added", &m.installing)] {
        if !items.is_empty() {
            out.push(format!("{label}: {}", items.join(", ")));
        }
    }
    out.extend(m.notices.iter().cloned());
    out.extend(m.errors.iter().map(|(_, t)| t.clone()));
    out
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    if m.errors.is_empty() {
        let s = m.summary.clone().unwrap_or_default();
        let added = if m.installing.is_empty() {
            "no changes".to_string()
        } else {
            format!("+{}", m.installing.len())
        };
        return vec![format!("ok: install | {added} | {}", counted(s.gems, "gem", "gems"))];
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
    for (label, items) in [("using", &m.using), ("fetching", &m.fetching), ("installing", &m.installing)] {
        for t in items {
            f.insert(format!("{label}:{t}"));
        }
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
        let rest = head.strip_prefix("installed: ")?;
        let (gems, deps) = rest.split_once(" | ")?;
        let gems = gems.strip_suffix(" gems")?.parse().ok()?;
        let deps = deps.strip_suffix(" Gemfile dependencies")?.parse().ok()?;
        m.summary = Some(Summary { gems, dependencies: deps });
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
        } else if let Some(items) = l.strip_prefix("using: ") {
            m.using.extend(items.split(", ").map(str::to_string));
        } else if let Some(items) = l.strip_prefix("fetching: ") {
            m.fetching.extend(items.split(", ").map(str::to_string));
        } else if let Some(items) = l.strip_prefix("added: ") {
            m.installing.extend(items.split(", ").map(str::to_string));
        } else {
            m.notices.push(l.clone());
        }
        i += 1;
    }
    Some(m)
}

// ── Tests of the parser itself ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const OK: &str = "Fetching gem metadata from https://rubygems.org/...
Resolving dependencies...
Using rake 1.2.3
Fetching nokogiri 1.16.0
Installing nokogiri 1.16.0 with native extensions
Bundle complete! 18 Gemfile dependencies, 84 gems now installed. Use `bundle info [gemname]` to see where a bundled gem is installed.
";

    #[test]
    fn parses_gems_and_the_summary() {
        let m = parse_lines(&text_lines(OK)).unwrap();
        assert_eq!(m.summary, Some(Summary { gems: 84, dependencies: 18 }));
        assert_eq!(m.using, vec!["rake 1.2.3".to_string()]);
        assert_eq!(m.installing, vec!["nokogiri 1.16.0 (native extensions)".to_string()]);
        assert!(m.notices.iter().any(|n| n.starts_with("Use `bundle info")));
        assert_eq!(normal_lines(&m)[0], "installed: 84 gems | 18 Gemfile dependencies");
    }

    #[test]
    fn a_failure_has_no_summary_and_names_the_gem() {
        let raw = text_lines("Resolving dependencies...\nCould not find gem 'nosuchgem (= 9.9)' in rubygems repository https://rubygems.org/ or installed locally.\n");
        let m = parse_lines(&raw).unwrap();
        assert!(m.summary.is_none());
        assert_eq!(units(&m.errors)[0].id, "nosuchgem");
    }

    #[test]
    fn plain_text_and_unknown_shapes_are_not_parsed() {
        assert!(parse_lines(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_lines(&text_lines("Using rake 1.2.3\nsurprise\n")).is_none());
        assert!(parse_lines(&text_lines("Using rake 1.2.3\n")).is_none(), "no summary and no error");
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_lines(&text_lines(OK)).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn matches_bundle_install_only() {
        assert!(install_command("bundle install"));
        assert!(install_command("bundle install --jobs 4"));
        assert!(!install_command("bundle exec rspec"));
        assert!(!install_command("bundle update"));
    }
}
