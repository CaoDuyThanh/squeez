//! `apt list` (rewrite.md entry 30, `docs/command-formats.md` section 2.4).
//!
//! apt prints a `WARNING: apt does not have a stable CLI interface...` line, a blank line
//! and `Listing...` (on stderr: a command with `2>&1` has them in its output), then one line
//! per package: `name/suites version arch [state]`. The state is absent for a listing without
//! `--installed` (`[installed]`, `[installed,automatic]`) and `[upgradable from: x]` for
//! `--upgradable`. Lines that are not package lines (blank lines, other warnings, errors)
//! stay where they are.
//!
//! Normal: the template goes (the WARNING line with the blank line before and after it, and
//! `Listing...`; any other blank line stays); every run of packages with the same suites, arch
//! and state gets one header `/suites arch [state]`, then `name version` per package, in
//! apt's order. An upgrade's state differs per package, so it stays on each line
//! (`name version [upgradable from: x]`) and the header has no state. A line that is not a
//! package line ends the group. A line that is not a package line, but would read as one
//! (or as a header) right after a package, makes the listing unreadable: the family returns
//! `None` and the output goes to the generic renderer.
//!
//! Ultra: `N packages | automatic A, manual M, upgradable U` (the states that occur), then
//! `name version` of the packages that are not automatic, at most `ULTRA_LIST_CAP` of them,
//! then `+N more manual packages` (or `+N more packages` when some are not manual). The
//! automatic packages are counted only. Other lines are kept, blank lines are not.

use crate::rewrite::columns::{counted, more_counted, ULTRA_LIST_CAP};
use crate::rewrite::paths::base_name;
use crate::rewrite::{Facts, Rewriter};

/// The two template lines apt prints on stderr before the listing.
const WARNING: &str = "WARNING: apt does not have a stable CLI interface. Use with caution in scripts.";
const LISTING: &str = "Listing...";
/// The state an upgrade carries (`[upgradable from: 2.0.9]`); it stays on the package line.
const UPGRADE: &str = "upgradable from: ";

pub struct AptList;

/// One package line: name, suites, version, architecture and the state without its brackets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkg {
    pub name: String,
    pub suites: String,
    pub version: String,
    pub arch: String,
    pub state: Option<String>,
}

/// A line of the listing: a package, or any other line kept as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Pkg(Pkg),
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub lines: Vec<Line>,
}

/// The header a group shares: suites, architecture and the state (without an upgrade's).
type Key = (String, String, Option<String>);

impl Pkg {
    fn key(&self) -> Key {
        let state = self.state.as_deref().filter(|s| !is_upgrade(s));
        (self.suites.clone(), self.arch.clone(), state.map(str::to_string))
    }
}

fn is_upgrade(state: &str) -> bool {
    state.starts_with(UPGRADE)
}

impl Rewriter for AptList {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "apt list"
    }

    /// `apt list` with any options and package patterns after it.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().filter(|w| !w.contains('=')).collect();
        match words.as_slice() {
            [p, sub, ..] => base_name(p) == "apt" && *sub == "list",
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Listing> {
        Some(Listing { lines: parse_lines(lines)? })
    }

    fn normal(&self, m: &Listing) -> Vec<String> {
        let mut out = Vec::new();
        let mut open: Option<Key> = None;
        for line in &m.lines {
            match line {
                Line::Other(l) => {
                    out.push(l.clone());
                    open = None;
                }
                Line::Pkg(p) => {
                    let key = p.key();
                    if open.as_ref() != Some(&key) {
                        out.push(header_line(&key));
                        open = Some(key);
                    }
                    out.push(pkg_line(p));
                }
            }
        }
        out
    }

    fn ultra(&self, m: &Listing) -> Vec<String> {
        let pkgs: Vec<&Pkg> = m
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Pkg(p) => Some(p),
                Line::Other(_) => None,
            })
            .collect();
        let listed: Vec<&Pkg> = pkgs.iter().copied().filter(|p| class(p) != "automatic").collect();
        let only_manual = listed.iter().all(|p| class(p) == "manual");
        let (one, many) = if only_manual {
            ("more manual package", "more manual packages")
        } else {
            ("more package", "more packages")
        };
        let mut out = vec![summary(&pkgs)];
        let mut seen = 0;
        for line in &m.lines {
            match line {
                Line::Other(l) if !l.is_empty() => out.push(l.clone()),
                Line::Other(_) => {}
                Line::Pkg(p) if class(p) == "automatic" => {}
                Line::Pkg(p) => {
                    seen += 1;
                    if seen == ULTRA_LIST_CAP + 1 {
                        out.push(more_counted(listed.len() - ULTRA_LIST_CAP, one, many));
                    }
                    if seen <= ULTRA_LIST_CAP {
                        out.push(ultra_line(p));
                    }
                }
            }
        }
        out
    }

    /// The facts are the lines: each package (name, suites, version, arch, state) and each
    /// other line. Read from the listing or from its Normal layout (a header line decides).
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let model = if cleaned.iter().any(|l| l.starts_with('/')) {
            normal_lines(&cleaned)?
        } else {
            parse_lines(&cleaned)?
        };
        Some(model.iter().map(fact).collect())
    }
}

/// The listing from its raw lines: the template lines are dropped, package lines parsed,
/// any other line kept. `None` when a kept line would read back as a header or a package
/// line in the Normal layout.
fn parse_lines(lines: &[String]) -> Option<Vec<Line>> {
    let template = template_lines(lines);
    let mut out: Vec<Line> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if template[i] {
            continue;
        }
        if let Some(p) = raw_pkg(l) {
            out.push(Line::Pkg(p));
            continue;
        }
        if l.starts_with('/') {
            return None;
        }
        if matches!(out.last(), Some(Line::Pkg(_))) && normal_pkg(l).is_some() {
            return None;
        }
        out.push(Line::Other(l.clone()));
    }
    Some(out)
}

/// The template lines apt prints on stderr: the WARNING line with the blank line before and
/// after it, and `Listing...`. Any other blank line stays.
fn template_lines(lines: &[String]) -> Vec<bool> {
    let mut gone = vec![false; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        if l == WARNING {
            gone[i] = true;
            if i > 0 && lines[i - 1].is_empty() {
                gone[i - 1] = true;
            }
            if lines.get(i + 1).is_some_and(|next| next.is_empty()) {
                gone[i + 1] = true;
            }
        } else if l == LISTING {
            gone[i] = true;
        }
    }
    gone
}

/// The listing from its Normal layout: a header sets the group, a line in a group that has
/// the shape of a package is one, every other line is kept.
fn normal_lines(lines: &[String]) -> Option<Vec<Line>> {
    let mut out = Vec::new();
    let mut open: Option<Key> = None;
    for l in lines {
        if l.starts_with('/') {
            open = Some(header(l)?);
            continue;
        }
        if let (Some((suites, arch, state)), Some((name, version, line_state))) = (&open, normal_pkg(l)) {
            out.push(Line::Pkg(Pkg {
                name,
                suites: suites.clone(),
                version,
                arch: arch.clone(),
                state: line_state.or_else(|| state.clone()),
            }));
            continue;
        }
        open = None;
        out.push(Line::Other(l.clone()));
    }
    Some(out)
}

/// `name/suites version arch [state]`.
fn raw_pkg(line: &str) -> Option<Pkg> {
    let (head, rest) = line.split_once(' ')?;
    let (name, suites) = head.split_once('/')?;
    let mut cells = rest.splitn(3, ' ');
    let version = cells.next()?;
    let arch = cells.next()?;
    let state = bracket(cells.next())?;
    if name.is_empty() || suites.is_empty() || version.is_empty() || arch.is_empty() {
        return None;
    }
    Some(Pkg {
        name: name.to_string(),
        suites: suites.to_string(),
        version: version.to_string(),
        arch: arch.to_string(),
        state,
    })
}

/// `name version` with an optional `[state]` (the Normal form of a package line).
fn normal_pkg(line: &str) -> Option<(String, String, Option<String>)> {
    let mut cells = line.splitn(3, ' ');
    let name = cells.next()?;
    let version = cells.next()?;
    let state = bracket(cells.next())?;
    if name.is_empty() || name.contains('/') || version.is_empty() {
        return None;
    }
    Some((name.to_string(), version.to_string(), state))
}

/// `/suites arch [state]`: the Normal header of a group.
fn header(line: &str) -> Option<Key> {
    let body = line.strip_prefix('/')?;
    let mut cells = body.splitn(3, ' ');
    let suites = cells.next()?;
    let arch = cells.next()?;
    let state = bracket(cells.next())?;
    if suites.is_empty() || arch.is_empty() {
        return None;
    }
    Some((suites.to_string(), arch.to_string(), state))
}

/// The optional last cell as a bracketed state: `Some(None)` for no cell, `Some(Some(state))`
/// for `[state]`, and `None` (the line is not in this shape) for any other cell.
fn bracket(cell: Option<&str>) -> Option<Option<String>> {
    match cell {
        None => Some(None),
        Some(c) => Some(Some(c.strip_prefix('[')?.strip_suffix(']')?.to_string())),
    }
}

fn header_line(key: &Key) -> String {
    let (suites, arch, state) = key;
    match state {
        Some(s) => format!("/{suites} {arch} [{s}]"),
        None => format!("/{suites} {arch}"),
    }
}

fn pkg_line(p: &Pkg) -> String {
    match p.state.as_deref().filter(|s| is_upgrade(s)) {
        Some(s) => format!("{} {} [{s}]", p.name, p.version),
        None => format!("{} {}", p.name, p.version),
    }
}

/// The class a package's state puts it in: `manual` (installed by hand), `automatic`,
/// `upgradable`, `plain` (no state: a listing without `--installed`), or `other`.
fn class(p: &Pkg) -> &'static str {
    match p.state.as_deref() {
        None => "plain",
        Some(s) if is_upgrade(s) => "upgradable",
        Some(s) if s.split(',').any(|w| w == "automatic") => "automatic",
        Some(s) if s.split(',').any(|w| w == "installed") => "manual",
        Some(_) => "other",
    }
}

fn summary(pkgs: &[&Pkg]) -> String {
    let mut text = counted(pkgs.len(), "package", "packages");
    let parts: Vec<String> = ["automatic", "manual", "upgradable"]
        .iter()
        .filter_map(|c| {
            let n = pkgs.iter().filter(|p| class(p) == *c).count();
            (n > 0).then(|| format!("{c} {n}"))
        })
        .collect();
    if !parts.is_empty() {
        text.push_str(" | ");
        text.push_str(&parts.join(", "));
    }
    text
}

/// `name version`, with the state kept for every class but manual (an upgrade's `from` version
/// is a fact the agent needs).
fn ultra_line(p: &Pkg) -> String {
    match p.state.as_deref() {
        Some(s) if class(p) != "manual" => format!("{} {} [{s}]", p.name, p.version),
        _ => format!("{} {}", p.name, p.version),
    }
}

/// One fact per line: a package with all its cells (`None` for no state), or the other line.
fn fact(line: &Line) -> String {
    match line {
        Line::Pkg(p) => format!("pkg|{}|{}|{}|{}|{:?}", p.name, p.suites, p.version, p.arch, p.state),
        Line::Other(l) => format!("other|{l}"),
    }
}
