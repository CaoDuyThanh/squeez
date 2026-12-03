//! `lsof -i` (rewrite.md entry 16; `docs/command-formats.md` section 2.4).
//!
//! The header is nine cells: `COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME`. Every row
//! has eight single-word cells and then NAME, which holds spaces (`(ESTABLISHED)`), so NAME is
//! the rest of the line. A row is understood only when its TYPE is `IPv4` or `IPv6`, its NODE
//! is `TCP` or `UDP`, its PID is digits and a TCP row has its `(STATE)`. A missing SIZE/OFF or
//! NODE cell shifts the words, so the check above fails and the whole listing is `None`
//! (today's path). `lsof` without `-i` is not this layout (`matches`).
//!
//! Normal: runs of spaces become one, on the header and on every row; NAME is byte for byte.
//!
//! Ultra, with no listener: `N sockets | STATE n, ... | command n, ... | no listeners`.
//! With listeners, the state counts, `by process: ...` (the five busiest commands), then
//! `listening:` and one `pid command address` line per listening socket, capped at ten. The
//! state of a UDP row is `UDP` (lsof prints no state for it). Equal counts keep the order of
//! their first row. No rows: `0 sockets | no listeners`.

use super::columns::counted;
use super::columns::is_digits;
use super::paths::{is_program};
use crate::rewrite::{Facts, Rewriter};
use crate::rewrite::columns::split_fields;
use crate::strategies::normal;

/// The nine header cells of `lsof -i`.
const HEADER: [&str; 9] = ["COMMAND", "PID", "USER", "FD", "TYPE", "DEVICE", "SIZE/OFF", "NODE", "NAME"];
/// The busiest commands the Ultra names.
const TOP_PROCESSES: usize = 5;
/// The listening sockets the Ultra lists.
const LISTENERS: usize = 10;

/// One socket row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socket {
    /// The eight leading cells: COMMAND, PID, USER, FD, TYPE, DEVICE, SIZE/OFF, NODE.
    pub cells: Vec<String>,
    /// NAME, byte for byte.
    pub name: String,
    /// `LISTEN`, `ESTABLISHED` and the other TCP states; `UDP` for a UDP row.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub sockets: Vec<Socket>,
}

pub struct Lsof;

impl Rewriter for Lsof {
    type Model = Model;

    fn name(&self) -> &'static str {
        "lsof"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd.split_whitespace().filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        let Some(first) = words.next() else { return false };
        if !is_program(first, "lsof") {
            return false;
        }
        words.any(is_internet_flag)
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        let header = lines.first()?;
        let (cells, name) = split_fields(header, 8)?;
        let name = name.trim_end();
        if cells != HEADER[..8] || name != HEADER[8] {
            return None;
        }
        let sockets = lines[1..].iter().map(|l| socket(l)).collect::<Option<Vec<_>>>()?;
        Some(Model { sockets })
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        let mut out = vec![format!("{} {}", HEADER[..8].join(" "), HEADER[8])];
        for s in &m.sockets {
            out.push(format!("{} {}", s.cells.join(" "), s.name));
        }
        out
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        if m.sockets.is_empty() {
            return vec!["0 sockets | no listeners".to_string()];
        }
        let states: Vec<(&str, usize)> = tally(m.sockets.iter().map(|s| s.state.as_str()));
        let state_text: Vec<String> = states.iter().map(|(s, n)| format!("{s} {n}")).collect();
        let processes: Vec<(&str, usize)> = tally(m.sockets.iter().map(|s| s.cells[0].as_str()));
        let process_text: Vec<String> = processes.iter().take(TOP_PROCESSES).map(|(p, n)| format!("{p} {n}")).collect();
        let head = format!("{} | {}", counted(m.sockets.len(), "socket", "sockets"), state_text.join(", "));
        let listeners: Vec<String> = m
            .sockets
            .iter()
            .filter(|s| s.state == "LISTEN")
            .take(LISTENERS)
            .map(|s| format!("{} {} {}", s.cells[1], s.cells[0], address(&s.name)))
            .collect();
        if listeners.is_empty() {
            return vec![format!("{head} | {} | no listeners", process_text.join(", "))];
        }
        let mut out = vec![head, format!("by process: {}", process_text.join(", ")), "listening:".to_string()];
        out.extend(listeners);
        out
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        // The words of every line, in order: Normal only changes the spaces between them.
        let cleaned = normal::clean_lines(lines);
        let header: Vec<&str> = cleaned.first()?.split_whitespace().collect();
        if header != HEADER {
            return None;
        }
        let mut f = Facts::new();
        for (i, l) in cleaned.iter().enumerate() {
            let words: Vec<&str> = l.split_whitespace().collect();
            f.insert(format!("lsof|{i}|{}", words.join("\u{1f}")));
        }
        Some(f)
    }
}

/// Whether a `lsof` argument turns on Internet sockets: `-i`, or a flag group with an `i` before
/// any `:` (`-nP -iTCP:8787`, `-iUDP`). Long options are not Internet flags.
fn is_internet_flag(arg: &str) -> bool {
    match arg.strip_prefix('-') {
        Some(rest) if !rest.starts_with('-') => rest.split(':').next().is_some_and(|f| f.contains('i')),
        _ => false,
    }
}

/// One socket row, or `None` when it is not a row this layout understands.
fn socket(line: &str) -> Option<Socket> {
    let (cells, name) = split_fields(line, 8)?;
    let name = name.trim_end();
    let pid_ok = is_digits(cells[1]);
    if !pid_ok || !matches!(cells[4], "IPv4" | "IPv6") || !matches!(cells[7], "TCP" | "UDP") {
        return None;
    }
    let state = if cells[7] == "UDP" {
        "UDP".to_string()
    } else {
        state_of(name)?.to_string()
    };
    Some(Socket {
        cells: cells.into_iter().map(String::from).collect(),
        name: name.to_string(),
        state,
    })
}

/// The `(STATE)` at the end of a TCP NAME.
fn state_of(name: &str) -> Option<&str> {
    let body = name.strip_suffix(')')?;
    let (_, state) = body.rsplit_once(" (")?;
    if state.is_empty() {
        None
    } else {
        Some(state)
    }
}

/// The address of a TCP NAME: the NAME without its `(STATE)`.
fn address(name: &str) -> &str {
    match name.rsplit_once(" (") {
        Some((addr, _)) => addr,
        None => name,
    }
}

/// Counts of `items` in the order of their first appearance, most first (a stable sort).
fn tally<'a>(items: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut out: Vec<(&str, usize)> = Vec::new();
    for k in items {
        match out.iter_mut().find(|(name, _)| *name == k) {
            Some(entry) => entry.1 += 1,
            None => out.push((k, 1)),
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.1));
    out
}
