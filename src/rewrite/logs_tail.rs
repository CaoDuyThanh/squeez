//! `docker logs`, `kubectl logs` and `journalctl` (`docs/command-formats.md`
//! section 2.4).
//!
//! The output is a log: any lines. Nothing is parsed out of them, so no line is
//! refused. Timestamps and ANSI codes are not touched here (the framework strips
//! ANSI codes before the parse, as for every family).
//!
//! Normal: every line verbatim, except that a run of identical consecutive lines
//! becomes one line `text [xN]`.
//!
//! Ultra: the lines that match `error`, `warn`, `fatal` or `panic` (any case) with
//! their line number as `L<n>: text` (those already in the last 30 lines are not
//! repeated), then the last 30 lines verbatim. At most 40 matches, then `+N more`.

use crate::rewrite::columns::more_marker;
use super::paths::{base_name};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const TAIL_LINES: usize = 30;
const MATCH_LINES: usize = 40;
const KEYWORDS: [&str; 4] = ["error", "warn", "fatal", "panic"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Log {
    pub lines: Vec<String>,
}

pub struct LogTail;

impl Rewriter for LogTail {
    type Model = Log;

    fn name(&self) -> &'static str {
        "log_tail"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time")
            .collect();
        let Some(first) = words.first() else {
            return false;
        };
        let base = base_name(first);
        match base {
            "journalctl" => true,
            "docker" | "kubectl" => words.get(1) == Some(&"logs"),
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Log> {
        Some(Log { lines: lines.to_vec() })
    }

    fn normal(&self, l: &Log) -> Vec<String> {
        normal_lines(&l.lines)
    }

    fn ultra(&self, l: &Log) -> Vec<String> {
        ultra_lines(&l.lines)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        // Normal writes a run as `line [xN]`: read it back as the run it is.
        let runs_of: Vec<(String, usize)> = cleaned
            .iter()
            .map(|l| match l.rsplit_once(" [x") {
                Some((text, n)) if n.ends_with(']') && n[..n.len() - 1].parse::<usize>().is_ok() => {
                    (text.to_string(), n[..n.len() - 1].parse().unwrap_or(1))
                }
                _ => (l.clone(), 1),
            })
            .collect();
        let expanded: Vec<String> = runs_of
            .iter()
            .flat_map(|(text, n)| (0..*n).map(move |_| text.clone()))
            .collect();
        Some(
            runs(&expanded)
                .into_iter()
                .enumerate()
                .map(|(i, (text, n))| format!("run{i}|{n}|{text}"))
                .collect(),
        )
    }
}

/// Normal of a log: each run of identical lines as `line [xN]`. Shared with the
/// journalctl family, which renders the default format its own way.
pub fn normal_lines(lines: &[String]) -> Vec<String> {
    runs(lines)
        .into_iter()
        .map(|(line, n)| if n > 1 { format!("{line} [x{n}]") } else { line })
        .collect()
}

/// Ultra of a log: the problem lines with their numbers, then the last 30 lines.
pub fn ultra_lines(lines: &[String]) -> Vec<String> {
    let tail_from = lines.len().saturating_sub(TAIL_LINES);
    let mut matched: Vec<String> = lines
        .iter()
        .enumerate()
        .filter(|(i, line)| *i < tail_from && is_problem(line))
        .map(|(i, line)| format!("L{}: {line}", i + 1))
        .collect();
    let more = matched.len().saturating_sub(MATCH_LINES);
    matched.truncate(MATCH_LINES);
    if more > 0 {
        matched.push(more_marker(more));
    }
    matched.extend(lines[tail_from..].iter().cloned());
    matched
}

fn is_problem(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    KEYWORDS.iter().any(|k| lower.contains(k))
}

/// Consecutive identical lines as `(line, count)`.
pub fn runs(lines: &[String]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for l in lines {
        match out.last_mut() {
            Some((prev, n)) if prev == l => *n += 1,
            _ => out.push((l.clone(), 1)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    #[test]
    fn a_run_of_identical_lines_is_one_line_with_its_count() {
        let raw = v(&["a", "retry", "retry", "retry", "b"]);
        let out = LogTail.normal(&LogTail.parse("docker logs web", &raw).unwrap());
        assert_eq!(out, v(&["a", "retry [x3]", "b"]));
    }

    #[test]
    fn ultra_is_the_problem_lines_with_their_numbers_then_the_last_thirty() {
        let mut raw: Vec<String> = (1..=100).map(|i| format!("line {i}")).collect();
        raw[9] = "WARN pool exhausted".to_string();
        raw[49] = "ERROR connection lost".to_string();
        let out = LogTail.ultra(&LogTail.parse("docker logs web", &raw).unwrap());
        assert_eq!(out[0], "L10: WARN pool exhausted");
        assert_eq!(out[1], "L50: ERROR connection lost");
        assert_eq!(out.len(), 2 + 30);
        assert_eq!(out.last().unwrap(), "line 100");
    }

    #[test]
    fn a_problem_line_in_the_tail_is_not_repeated() {
        let mut raw: Vec<String> = (1..=40).map(|i| format!("line {i}")).collect();
        raw[39] = "fatal: out".to_string();
        let out = LogTail.ultra(&LogTail.parse("kubectl logs api", &raw).unwrap());
        assert_eq!(out.iter().filter(|l| l.contains("fatal: out")).count(), 1);
    }

    #[test]
    fn facts_read_the_run_counts_back() {
        let raw = v(&["a", "retry", "retry", "b"]);
        let normal = LogTail.normal(&LogTail.parse("docker logs x", &raw).unwrap());
        assert_eq!(LogTail.facts(&normal), LogTail.facts(&raw));
    }

    #[test]
    fn only_docker_and_kubectl_logs_and_journalctl_match() {
        assert!(LogTail.matches("docker logs -f web"));
        assert!(LogTail.matches("kubectl logs api-0"));
        assert!(LogTail.matches("journalctl -u nginx"));
        assert!(!LogTail.matches("docker ps"));
        assert!(for_command("journalctl -n 5").is_some());
        assert!(LogTail.parse("x", &v(&["one"])).is_some());
        let _ = Level::Normal;
    }
}
