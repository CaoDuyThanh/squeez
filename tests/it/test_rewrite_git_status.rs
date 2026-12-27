//! `git status` rewriter (`docs/command-formats.md` section 2.3). Every raw capture
//! under `tests/golden/rewrite/git_status/` is real output of git 2.25.1: the scratch
//! repository states (diverged, ahead, behind, clean, detached, merge conflict,
//! rebase in progress, rename, empty repository) and this repository's own status.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "git_status";
const CMD: &str = "git status";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("git status has a family")
}

const CASES: [&str; 10] = [
    "diverged_mixed",
    "ahead_clean",
    "behind_clean",
    "clean",
    "detached",
    "merge_conflict",
    "rebase_in_progress",
    "renamed",
    "empty_repo",
    "this_repo",
];

#[test]
fn every_capture_has_its_golden_and_its_oracles() {
    for case in CASES {
        let raw = raw_case(FAMILY, case);
        let f = family();
        let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, CMD, &raw);
        assert_deterministic(f, CMD, &raw);
        assert_never_larger(f, CMD, &raw);
    }
}

#[test]
fn clean_and_one_commit_states_are_exactly_one_line_in_ultra() {
    for case in ["ahead_clean", "behind_clean", "clean", "detached", "renamed", "empty_repo"] {
        let raw = raw_case(FAMILY, case);
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        assert_eq!(ultra.len(), 1, "{case}: {ultra:?}");
    }
    let clean = family().render(CMD, &raw_case(FAMILY, "clean"), Level::Ultra).unwrap();
    assert_eq!(clean, vec!["main clean".to_string()]);
    // The detached sha differs from one capture run to the next: read it from the raw.
    let raw = raw_case(FAMILY, "detached");
    let sha = raw[0].strip_prefix("HEAD detached at ").expect("detached capture").to_string();
    let detached = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(detached, vec![format!("HEAD@{} clean", &sha[..7])]);
    let empty = family().render(CMD, &raw_case(FAMILY, "empty_repo"), Level::Ultra).unwrap();
    assert_eq!(empty, vec!["main (no commits) clean".to_string()]);
}

#[test]
fn diverged_state_counts_are_in_the_ultra_header() {
    let raw = raw_case(FAMILY, "diverged_mixed");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "main ↑2 ↓1 | staged 2 | unstaged 1 | untracked 1");
}

#[test]
fn conflict_states_keep_the_codes_and_paths_in_ultra() {
    for case in ["merge_conflict", "rebase_in_progress"] {
        let raw = raw_case(FAMILY, case);
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        assert!(ultra.iter().any(|l| l == "UU a.txt"), "{case}: {ultra:?}");
    }
    let rebase = family().render(CMD, &raw_case(FAMILY, "rebase_in_progress"), Level::Normal).unwrap();
    assert!(rebase.iter().any(|l| l.starts_with("rebase: in progress onto ")), "rebase state kept in Normal");
}

#[test]
fn normal_drops_the_hint_lines_and_keeps_every_entry() {
    let raw = raw_case(FAMILY, "diverged_mixed");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(!normal.iter().any(|l| l.contains("(use ")), "hint lines are dropped");
    assert!(normal.contains(&"M  b.txt".to_string()));
    assert!(normal.contains(&"D  bin.dat".to_string()));
    assert!(normal.contains(&" M a.txt".to_string()));
    assert!(normal.contains(&"?? c.txt".to_string()));
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
    assert!(family().render(CMD, &garbage, Level::Ultra).is_none());
}
