//! `docker build`, `docker buildx build` (`docs/command-formats.md` section 2.2),
//! with BuildKit's plain progress output (what `docker build` prints when its
//! output is not a terminal).
//!
//! The output is a list of steps. A step starts with `#N <header>` (`#1
//! [internal] load build definition from Dockerfile`, `#5 [2/3] RUN echo hi`).
//! Its later lines carry the same `#N`: `#N DONE 0.6s` or `#N CACHED` (the end
//! of the step), `#N ERROR: <message>` (a failed step), `#N <stamp> <text>`
//! (the step's own output, `stamp` is seconds since the step began) and
//! `#N <text>` (progress: `transferring context: 2B done`). A progress line that
//! ends with `:` is unfinished and carries no fact. `#0` lines before the first
//! step are the builder banner. After the steps comes the error region: `------`
//! blocks, the Dockerfile excerpt and the final `ERROR: ...` line, verbatim.
//! Blank lines are never facts.
//!
//! Normal: a summary line, the banner, then each step once, in step order: its
//! header with its end status (`#5 [2/3] RUN echo hi  DONE 3.5s`), its progress
//! and output lines indented by two spaces, then the error region verbatim.
//!
//! ```text
//! built: 3 steps | 4.90s
//! #0 building with "default" instance using docker driver
//! #1 [internal] load build definition from Dockerfile  DONE 0.6s
//!   transferring dockerfile: 130B 0.0s done
//! #5 [2/3] RUN echo hello from squeez  DONE 3.5s
//!   1.259 hello from squeez
//! ```
//!
//! The total time is the sum of the step durations: BuildKit prints no total,
//! and steps run in parallel, so it is an upper bound on the wall time.
//!
//! Ultra success is ONE line: `ok: built | 4.90s`. Ultra failure is
//! `fail: built | <time>`, then for each failed step `ERROR <header>  <location>`
//! (the step, and `Dockerfile:<line>` when the excerpt names one) and the error
//! message, then the last 15 raw lines not already shown.

use super::columns::counted;
use super::generic::{ULTRA_TAIL_LINES};
use super::columns::is_digits;
use std::collections::BTreeSet;

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;


pub struct DockerBuild;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// The step printed no end marker.
    Open,
    /// `DONE 0.6s`, as printed.
    Done(String),
    Cached,
    /// `ERROR: <message>`.
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// `transferring context: 2B done`
    Progress(String),
    /// `#5 1.259 hello`: stamp and text.
    Output(String, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub num: usize,
    /// `[2/3] RUN echo hello`
    pub header: String,
    pub body: Vec<Body>,
    pub status: Status,
    /// Index of the `#N ERROR:` line in the raw input, for Ultra.
    pub error_line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The cleaned input lines (empty for a model decoded from Normal output).
    pub raw: Vec<String>,
    /// Text after `#0 ` before the first step.
    pub banner: Vec<String>,
    /// Steps in step-number order.
    pub steps: Vec<Step>,
    /// The error region, verbatim.
    pub tail: Vec<String>,
}

impl Rewriter for DockerBuild {
    type Model = Model;

    fn name(&self) -> &'static str {
        "docker_build"
    }

    fn matches(&self, cmd: &str) -> bool {
        build_command(cmd)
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

/// `docker build ...` and `docker buildx build ...`.
pub fn build_command(cmd: &str) -> bool {
    let w: Vec<&str> = cmd.split_whitespace().collect();
    if w.first() != Some(&"docker") {
        return false;
    }
    match w.get(1).copied() {
        Some("build") => true,
        Some("buildx") => w.get(2) == Some(&"build"),
        _ => false,
    }
}

// ── Shapes ───────────────────────────────────────────────────────────────────

/// `#N rest` with a number: a step line.
fn step_line(line: &str) -> Option<(usize, &str)> {
    let rest = line.strip_prefix('#')?;
    let (num, text) = rest.split_once(' ')?;
    if !is_digits(num) {
        return None;
    }
    Some((num.parse().ok()?, text))
}

/// `0.741 compiling` (a stamp, then the output text).
fn stamped(text: &str) -> Option<(String, String)> {
    let (stamp, rest) = text.split_once(' ').unwrap_or((text, ""));
    let (secs, frac) = stamp.split_once('.')?;
    let ok = is_digits(secs) && is_digits(frac);
    ok.then(|| (stamp.to_string(), rest.to_string()))
}

/// A duration as BuildKit prints it: `0.6s`, `12ms`.
fn is_duration(s: &str) -> bool {
    let num = s.strip_suffix("ms").or_else(|| s.strip_suffix('s'));
    match num {
        Some(n) => n.chars().any(|c| c.is_ascii_digit()) && n.chars().all(|c| c.is_ascii_digit() || c == '.'),
        None => false,
    }
}

/// `0.6s` -> 600.0 ms, `12ms` -> 12.0 ms.
fn millis(s: &str) -> Option<f64> {
    if let Some(n) = s.strip_suffix("ms") {
        return n.parse().ok();
    }
    s.strip_suffix('s')?.parse::<f64>().ok().map(|v| v * 1000.0)
}

fn format_time(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{}ms", ms.round() as u64)
    } else {
        format!("{:.2}s", ms / 1000.0)
    }
}

fn is_normal_head(line: &str) -> bool {
    (line.starts_with("built: ") || line.starts_with("failed: ")) && line.contains(" steps | ")
}

/// Apply one `#N rest` line to its step.
fn apply(step: &mut Step, text: &str, idx: usize) -> Option<()> {
    if let Some(d) = text.strip_prefix("DONE ") {
        if !is_duration(d) {
            return None;
        }
        step.status = Status::Done(d.to_string());
    } else if text == "CACHED" {
        step.status = Status::Cached;
    } else if let Some(msg) = text.strip_prefix("ERROR: ") {
        step.status = Status::Error(msg.to_string());
        step.error_line = Some(idx);
    } else if let Some((stamp, out)) = stamped(text) {
        step.body.push(Body::Output(stamp, out));
    } else if text.ends_with(':') {
        // Unfinished progress: the finished line carries the same fact.
    } else {
        step.body.push(Body::Progress(text.to_string()));
    }
    Some(())
}

pub fn parse_lines(lines: &[String]) -> Option<Model> {
    let mut m = Model { raw: lines.to_vec(), ..Model::default() };
    let mut in_tail = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match step_line(line) {
            Some((0, text)) if !in_tail && m.steps.is_empty() => m.banner.push(text.to_string()),
            Some((num, text)) if !in_tail => {
                let pos = match m.steps.iter().position(|s| s.num == num) {
                    Some(p) => p,
                    None => {
                        m.steps.push(Step { num, header: text.to_string(), body: Vec::new(), status: Status::Open, error_line: None });
                        continue;
                    }
                };
                apply(&mut m.steps[pos], text, i)?;
            }
            Some(_) => return None,
            None => {
                in_tail = true;
                m.tail.push(line.clone());
            }
        }
    }
    m.steps.sort_by_key(|s| s.num);
    if m.steps.is_empty() {
        return None;
    }
    if m.steps.iter().any(|s| matches!(s.status, Status::Error(_))) && m.tail.is_empty() {
        return None;
    }
    Some(m)
}

fn total_ms(m: &Model) -> f64 {
    m.steps
        .iter()
        .filter_map(|s| match &s.status {
            Status::Done(d) => millis(d),
            _ => None,
        })
        .sum()
}

fn failed(m: &Model) -> bool {
    m.steps.iter().any(|s| matches!(s.status, Status::Error(_)))
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn status_suffix(s: &Status) -> String {
    match s {
        Status::Done(d) => format!("  DONE {d}"),
        Status::Cached => "  CACHED".to_string(),
        Status::Open | Status::Error(_) => String::new(),
    }
}

fn normal_head(m: &Model) -> String {
    let word = if failed(m) { "failed" } else { "built" };
    format!("{word}: {} | {}", counted(m.steps.len(), "step", "steps"), format_time(total_ms(m)))
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = vec![normal_head(m)];
    out.extend(m.banner.iter().map(|b| format!("#0 {b}")));
    for s in &m.steps {
        out.push(format!("#{} {}{}", s.num, s.header, status_suffix(&s.status)));
        for b in &s.body {
            match b {
                Body::Progress(t) => out.push(format!("  {t}")),
                Body::Output(stamp, t) if t.is_empty() => out.push(format!("  {stamp}")),
                Body::Output(stamp, t) => out.push(format!("  {stamp} {t}")),
            }
        }
        if let Status::Error(msg) = &s.status {
            out.push(format!("  ERROR: {msg}"));
        }
    }
    out.extend(m.tail.iter().cloned());
    out
}

/// `Dockerfile:3`, from the excerpt bundled with the error.
fn location_of(tail: &[String]) -> Option<String> {
    tail.iter().find_map(|l| {
        let n = l.strip_prefix("Dockerfile:")?;
        is_digits(n).then(|| format!("Dockerfile:{n}"))
    })
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    if !failed(m) {
        return vec![format!("ok: built | {}", format_time(total_ms(m)))];
    }
    let mut out = vec![format!("fail: built | {}", format_time(total_ms(m)))];
    let location = location_of(&m.tail);
    let mut shown = BTreeSet::new();
    for s in &m.steps {
        if let Status::Error(msg) = &s.status {
            let loc = location.as_ref().map(|l| format!("  {l}")).unwrap_or_default();
            out.push(format!("ERROR {}{loc}", s.header));
            out.push(format!("  {msg}"));
            if let Some(i) = s.error_line {
                shown.insert(i);
            }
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
    for b in &m.banner {
        f.insert(format!("banner:{b}"));
    }
    for s in &m.steps {
        f.insert(format!("step:{}|{}|{:?}", s.num, s.header, s.status));
        for b in &s.body {
            match b {
                Body::Progress(t) => f.insert(format!("progress:{}|{t}", s.num)),
                Body::Output(stamp, t) => f.insert(format!("output:{}|{stamp}|{t}", s.num)),
            };
        }
    }
    for t in &m.tail {
        f.insert(format!("tail:{t}"));
    }
    f
}

/// Rebuild the model from this family's Normal rendering.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut in_tail = false;
    let mut current: Option<usize> = None;
    for line in lines.iter().skip(1) {
        if in_tail {
            m.tail.push(line.clone());
            continue;
        }
        if let Some((num, text)) = step_line(line) {
            if num == 0 {
                m.banner.push(text.to_string());
                continue;
            }
            // A header carries its end status after two spaces.
            let (header, status) = split_status(text);
            m.steps.push(Step { num, header: header.to_string(), body: Vec::new(), status, error_line: None });
            current = Some(m.steps.len() - 1);
            continue;
        }
        if let (Some(i), Some(body)) = (current, line.strip_prefix("  ")) {
            if let Some(msg) = body.strip_prefix("ERROR: ") {
                m.steps[i].status = Status::Error(msg.to_string());
            } else if let Some((stamp, out)) = stamped(body) {
                m.steps[i].body.push(Body::Output(stamp, out));
            } else {
                m.steps[i].body.push(Body::Progress(body.to_string()));
            }
            continue;
        }
        in_tail = true;
        m.tail.push(line.clone());
    }
    Some(m)
}

fn split_status(text: &str) -> (&str, Status) {
    if let Some(h) = text.strip_suffix("  CACHED") {
        return (h, Status::Cached);
    }
    if let Some((h, d)) = text.rsplit_once("  DONE ") {
        if is_duration(d) {
            return (h, Status::Done(d.to_string()));
        }
    }
    (text, Status::Open)
}

// ── Tests of the parser itself ───────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const OK: &str = "#0 building with \"default\" instance using docker driver

#1 [internal] load build definition from Dockerfile
#1 transferring dockerfile:
#1 transferring dockerfile: 130B 0.0s done
#1 DONE 0.6s

#2 [1/2] FROM docker.io/library/rust:1-bookworm
#2 CACHED

#3 [2/2] RUN echo hello
#3 0.524 hello
#3 DONE 0.8s
";

    #[test]
    fn parses_steps_status_and_outputs() {
        let m = parse_lines(&text_lines(OK)).unwrap();
        assert_eq!(m.steps.len(), 3);
        assert_eq!(m.steps[0].status, Status::Done("0.6s".to_string()));
        assert_eq!(m.steps[0].body, vec![Body::Progress("transferring dockerfile: 130B 0.0s done".to_string())]);
        assert_eq!(m.steps[1].status, Status::Cached);
        assert_eq!(m.steps[2].body, vec![Body::Output("0.524".to_string(), "hello".to_string())]);
        assert_eq!(m.banner, vec!["building with \"default\" instance using docker driver".to_string()]);
        assert_eq!(normal_lines(&m)[0], "built: 3 steps | 1.40s");
    }

    #[test]
    fn a_failed_step_is_an_error_status_with_the_error_region() {
        let raw = text_lines("#1 [internal] load build definition from Dockerfile\n#1 DONE 0.5s\n#2 [1/2] RUN false\n#2 ERROR: process \"/bin/sh -c false\" did not complete successfully: exit code: 1\n------\n > [1/2] RUN false:\n------\nDockerfile:2\nERROR: failed to solve: boom\n");
        let m = parse_lines(&raw).unwrap();
        assert!(matches!(m.steps[1].status, Status::Error(_)));
        assert_eq!(normal_lines(&m)[0], "failed: 2 steps | 500ms");
        assert_eq!(location_of(&m.tail).as_deref(), Some("Dockerfile:2"));
    }

    #[test]
    fn a_step_line_after_the_error_region_is_not_understood() {
        let raw = text_lines("#1 RUN x\n#1 DONE 0.1s\nERROR: boom\n#2 late\n");
        assert!(parse_lines(&raw).is_none());
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_lines(&text_lines("hello\nworld\n")).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_lines(&text_lines(OK)).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn matches_docker_build_only() {
        assert!(build_command("docker build ."));
        assert!(build_command("docker buildx build -t x ."));
        assert!(!build_command("docker run x"));
        assert!(!build_command("docker buildx ls"));
    }
}
