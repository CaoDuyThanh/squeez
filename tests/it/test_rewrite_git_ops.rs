//! `git push`, `pull`, `fetch`, `commit`, `add`, `merge` and `rebase` rewriter
//! (`docs/command-formats.md` section 2.3). Captures under `tests/golden/rewrite/git_ops/`
//! are real git 2.25.1 output in a scratch repository and a scratch remote (successes,
//! a rejected push, a merge commit, merge and rebase conflicts, a missing pathspec,
//! and an empty `git add`).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "git_ops";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the git command has a family")
}

const CASES: [(&str, &str); 13] = [
    ("push_ok", "git push origin main"),
    ("push_rejected", "git push origin main"),
    ("pull_ff", "git pull origin main"),
    ("pull_merge", "git pull --no-rebase origin main"),
    ("fetch_ok", "git fetch origin"),
    ("commit_ok", "git commit -am 'commit wording'"),
    ("commit_nothing", "git commit -m nothing"),
    ("add_missing", "git add does-not-exist.txt"),
    ("add_ok", "git add a.txt"),
    ("merge_ok", "git merge side"),
    ("merge_conflict", "git merge feat"),
    ("rebase_ok", "git rebase main"),
    ("rebase_conflict", "git rebase main"),
];

#[test]
fn every_capture_has_its_golden_and_its_oracles() {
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
fn successes_are_exactly_one_line_in_ultra() {
    for (case, cmd) in CASES {
        if matches!(case, "push_rejected" | "commit_nothing" | "add_missing" | "add_ok" | "merge_conflict" | "rebase_conflict") {
            continue;
        }
        let ultra = family(cmd).render(cmd, &raw_case(FAMILY, case), Level::Ultra).unwrap();
        assert_eq!(ultra.len(), 1, "{case}: {ultra:?}");
    }
}

#[test]
fn success_lines_match_the_spec_forms() {
    let push = family("git push origin main").render("git push origin main", &raw_case(FAMILY, "push_ok"), Level::Normal).unwrap();
    assert_eq!(push[0], "pushed main -> origin/main 783c81d..9d4198a");
    let push_u = family("git push origin main").render("git push origin main", &raw_case(FAMILY, "push_ok"), Level::Ultra).unwrap();
    assert_eq!(push_u, vec!["ok: pushed 783c81d..9d4198a".to_string()]);
    let commit = family("git commit -am 'commit wording'").render("git commit -am 'commit wording'", &raw_case(FAMILY, "commit_ok"), Level::Ultra).unwrap();
    assert!(commit[0].starts_with("ok: committed "), "{commit:?}");
}

#[test]
fn failures_keep_the_id_location_and_message_in_ultra() {
    let cases: [(&str, &str, &[&str]); 4] = [
        ("push_rejected", "git push origin main", &["! [rejected]        main -> main (fetch first)", "error: failed to push some refs to"]),
        ("merge_conflict", "git merge feat", &["CONFLICT (content): Merge conflict in a.txt", "Automatic merge failed; fix conflicts and then commit the result."]),
        ("rebase_conflict", "git rebase main", &["CONFLICT (content): Merge conflict in a.txt", "error: Failed to merge in the changes.", "Patch failed at 0001 feat change"]),
        ("add_missing", "git add does-not-exist.txt", &["fatal: pathspec 'does-not-exist.txt' did not match any files"]),
    ];
    for (case, cmd, needles) in cases {
        let raw = raw_case(FAMILY, case);
        assert_ultra_keeps_failures(family(cmd), cmd, &raw, needles);
    }
}

#[test]
fn normal_keeps_the_failure_text_verbatim() {
    for (case, cmd) in [("merge_conflict", "git merge feat"), ("rebase_conflict", "git rebase main")] {
        let raw = raw_case(FAMILY, case);
        let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
        assert_eq!(normal, raw, "{case}");
    }
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family("git push origin main").render("git push origin main", &garbage, Level::Normal).is_none());
}
