//! `docker logs`, `kubectl logs` and `journalctl` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `docker_logs` is the bench fixture (SYNTHETIC application log: no real
//! container of this name ran); `docker_logs_redis` is a real `docker logs redis
//! --tail 60` from this machine.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "logs_tail";
const CASES: &[(&str, &str)] = &[("docker_logs", "docker logs web"), ("docker_logs_redis", "docker logs redis")];
const TAIL: usize = 30;
const MATCH_CAP: usize = 40;

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("docker logs has a family")
}

fn is_problem(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    ["error", "warn", "fatal", "panic"].iter().any(|k| lower.contains(k))
}

/// `L<n>: line` for every problem line before the last thirty, up to the cap.
fn expected_matches(raw: &[String]) -> Vec<String> {
    let tail_from = raw.len().saturating_sub(TAIL);
    raw.iter()
        .enumerate()
        .filter(|(i, l)| *i < tail_from && is_problem(l))
        .take(MATCH_CAP)
        .map(|(i, l)| format!("L{}: {l}", i + 1))
        .collect()
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let f = family(cmd);
        let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, cmd, &raw);
        assert_deterministic(f, cmd, &raw);
        assert_never_larger(f, cmd, &raw);
    }
}

#[test]
fn ultra_keeps_every_problem_line_with_its_number() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let expected = expected_matches(&raw);
        let needles: Vec<&str> = expected.iter().map(String::as_str).collect();
        assert_ultra_keeps_failures(family(cmd), cmd, &raw, &needles);
    }
    let raw = raw_case(FAMILY, "docker_logs");
    assert!(!expected_matches(&raw).is_empty(), "the bench log has problem lines before its tail");
}

#[test]
fn ultra_ends_with_the_last_thirty_lines_verbatim() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
        assert_eq!(ultra[ultra.len() - TAIL..], raw[raw.len() - TAIL..], "{case}");
    }
}

#[test]
fn a_problem_line_in_the_tail_is_not_repeated_with_a_number() {
    let raw = raw_case(FAMILY, "docker_logs");
    let last = raw.iter().rposition(|l| is_problem(l)).expect("the bench log has a problem line");
    if last >= raw.len() - TAIL {
        let ultra = family("docker logs web").render("docker logs web", &raw, Level::Ultra).unwrap();
        assert_eq!(ultra.iter().filter(|l| *l == &raw[last]).count(), 1, "{ultra:?}");
    }
}

#[test]
fn garbage_is_a_log_and_is_kept_verbatim() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    let normal = family("docker logs web").render("docker logs web", &garbage, Level::Normal).unwrap();
    assert_eq!(normal, garbage);
}
