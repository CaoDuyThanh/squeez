//! `git branch`, `git stash list` and `git tag` rewriter (`docs/command-formats.md`
//! section 2.3). Captures under `tests/golden/rewrite/git_refs/` are real git 2.25.1
//! output in a scratch repository (two feature branches, a remote-tracking branch,
//! two stashes, two tags, and the empty listings).

use crate::common;

use common::rewrite::*;
use common::testcase;
use squeez::rewrite::{for_command, render_command, Family, Level};

const FAMILY: &str = "git_refs";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the listing has a family")
}

const CASES: [(&str, &str); 6] = [
    ("branch", "git branch"),
    ("branch_all", "git branch -a"),
    ("stash_list", "git stash list"),
    ("stash_empty", "git stash list"),
    ("tag_list", "git tag"),
    ("tag_empty", "git tag"),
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
fn small_listings_are_never_made_larger_than_the_raw_output() {
    // A four-line branch list is shorter than its one-line summary, so the raw
    // lines ship (rule 3); the summary forms are unit-tested in git_refs.rs.
    for (case, cmd) in [("branch_all", "git branch -a"), ("stash_list", "git stash list"), ("tag_list", "git tag")] {
        let raw = raw_case(FAMILY, case);
        let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
        assert_eq!(ultra, raw, "{case}");
    }
}

#[test]
fn a_long_listing_is_summarised_in_ultra() {
    let branches: Vec<String> = std::iter::once("* main".to_string())
        .chain((0..30).map(|i| format!("  feature/topic-{i:02}")))
        .collect();
    let ultra = family("git branch").render("git branch", &branches, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 1);
    assert!(ultra[0].starts_with("main | 31 branches: feature/topic-00, "), "{ultra:?}");
    assert!(ultra[0].ends_with(", +10 more"), "{ultra:?}");
    let stashes: Vec<String> = (0..12).map(|i| format!("stash@{{{i}}}: On main: w{i}")).collect();
    let stash_ultra = family("git stash list").render("git stash list", &stashes, Level::Ultra).unwrap();
    assert_eq!(stash_ultra[0], "12 stashes");
    assert_eq!(stash_ultra.last().unwrap(), "+2 more");
}

#[test]
fn mutating_branch_commands_are_not_this_family() {
    assert!(for_command("git branch -d feat/x").is_none());
    assert!(for_command("git branch feat/new").is_none());
    assert!(for_command("git stash push -m wip").is_none());
}

#[test]
fn empty_listings_are_empty_in_both_levels() {
    for (case, cmd) in [("stash_empty", "git stash list"), ("tag_empty", "git tag")] {
        let raw = raw_case(FAMILY, case);
        assert!(raw.is_empty(), "{case} is empty");
        assert!(family(cmd).render(cmd, &raw, Level::Ultra).unwrap().is_empty());
    }
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["error: branch 'x' not found.".into()];
    assert!(family("git branch").render("git branch", &garbage, Level::Normal).is_none());
}

/// A `git branch -v` row, checked here on its own: a two-character marker, a name with
/// no space, spaces, then a commit id of 7 to 40 hexadecimal digits.
fn is_verbose_row(l: &str) -> bool {
    let (Some(marker), Some(body)) = (l.get(..2), l.get(2..)) else { return false };
    if !matches!(marker, "* " | "  " | "+ ") {
        return false;
    }
    let mut words = body.split_whitespace();
    let (Some(_name), Some(sha)) = (words.next(), words.next()) else { return false };
    (7..=40).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) && body.contains(' ')
}

/// The common Normal rule: trailing spaces go (`normal::clean_lines`), every other byte stays.
fn cleaned(lines: &[String]) -> Vec<String> {
    lines.iter().map(|l| l.trim_end().to_string()).collect()
}

/// Undoes the verbose layout: git pads every name to the longest name of the listing,
/// then one space. That longest name is still in the Normal text, so the padding comes
/// back exactly (widths counted in characters; no name here holds a wide character).
fn undo_verbose(normal: &[String]) -> Vec<String> {
    let split = |l: &str| -> (String, String, String) {
        let marker = l[..2].to_string();
        let body = &l[2..];
        let end = body.find(' ').expect("a name and a commit id");
        (marker, body[..end].to_string(), body[end + 1..].to_string())
    };
    let rows: Vec<(String, String, String)> = normal.iter().map(|l| split(l)).collect();
    let width = rows.iter().map(|(_, name, _)| name.chars().count()).max().unwrap_or(0);
    rows.iter().map(|(marker, name, rest)| format!("{marker}{name:<width$} {rest}")).collect()
}

/// The Normal text of the verbose layout: the padding after the name becomes one space.
fn collapsed(raw: &[String]) -> Vec<String> {
    raw.iter()
        .map(|l| {
            let body = &l[2..];
            let name_end = body.find(' ').expect("a name and a commit id");
            let rest = body[name_end..].trim_start_matches(' ');
            format!("{}{} {}", &l[..2], &body[..name_end], rest)
        })
        .map(|l| l.trim_end().to_string())
        .collect()
}

#[test]
fn every_branch_listing_undoes_to_its_original_and_only_the_padding_is_removed() {
    let mut verbose = 0;
    for case in testcase::load().into_iter().filter(|c| c.command.starts_with("git branch")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let normal: Vec<String> = case.normal.lines().map(String::from).collect();
        if raw.iter().all(|l| is_verbose_row(l)) {
            verbose += 1;
            assert_eq!(normal, collapsed(&raw), "{}: the padding after each name is one space", case.name);
            assert_eq!(undo_verbose(&normal), cleaned(&raw), "{}: the undo gets the listing back", case.name);
        } else {
            // Not the layout (plain, `-a` with an arrow row, detached HEAD): as printed.
            assert_eq!(normal, cleaned(&raw), "{}: a listing that is not the layout stays as printed", case.name);
        }
    }
    assert_eq!(verbose, 4, "the verbose listings: the sample, -v, the mixed -vv and the repository");
}

#[test]
fn the_sample_normal_is_the_block_of_entry_12() {
    let case = testcase::load().into_iter().find(|c| c.name == "git_branch_vv").expect("the sample row");
    assert_eq!(
        case.normal,
        "  feature/login 598fc1d [origin/feature/login: ahead 1] wip: session handling\n\
         \x20 hotfix/typo 9f2bd2a initial commit\n\
         \x20 local-only 9f2bd2a initial commit\n\
         * main 9f2bd2a [origin/main] initial commit\n"
    );
    assert_eq!(case.original.len(), 209, "the entry's original is 209 bytes");
}

#[test]
fn facts_are_the_same_on_the_raw_and_the_normal_listing() {
    for case in testcase::load().into_iter().filter(|c| c.command.starts_with("git branch")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let normal = render_command(&case.command, &raw, Level::Normal).unwrap_or_else(|| raw.clone());
        let f = family(&case.command);
        assert_eq!(f.facts(&normal), f.facts(&raw), "{}: Normal changed a fact", case.name);
    }
}
