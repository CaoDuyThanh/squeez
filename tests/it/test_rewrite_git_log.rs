//! `git log` rewriter (`docs/command-formats.md` section 2.3). Captures under
//! `tests/golden/rewrite/git_log/` are real git 2.25.1 output: a scratch repository
//! with a commit that has a body, default, `--stat`, `--oneline`, a custom
//! `--format`, `-n 2`, and this repository's own `git log -n 20 --stat`.

use crate::common;

use common::git_layout::*;
use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "git_log";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("git log has a family")
}

const CASES: [(&str, &str); 6] = [
    ("default", "git log"),
    ("stat", "git log --stat"),
    ("oneline", "git log --oneline"),
    ("format_custom", "git log --format='%h %s'"),
    ("n2", "git log -n 2"),
    ("this_repo_stat", "git log -n 20 --stat"),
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
fn the_commit_order_is_preserved_in_normal() {
    // The hash line of each commit is `<full sha> <date> <time>` in Normal (rewrite.md entry 8).
    let raw = raw_case(FAMILY, "this_repo_stat");
    let shas = |lines: &[String]| -> Vec<String> {
        lines.iter().filter_map(|l| l.strip_prefix("commit ").map(|s| s[..40].to_string())).collect()
    };
    let normal = family("git log -n 20 --stat").render("git log -n 20 --stat", &raw, Level::Normal).unwrap();
    let headers: Vec<String> = normal
        .iter()
        .filter(|l| l.len() > 41 && l.as_bytes()[40] == b' ' && l.as_bytes()[..40].iter().all(|b| b.is_ascii_hexdigit()))
        .map(|l| l[..40].to_string())
        .collect();
    assert_eq!(headers, shas(&raw));
}

// ── Lossless layout (rewrite.md entry 8, option B): the undo proof ──────────────

/// Rows that are not the option B layout: the generic pass (a date in another
/// format, `-p` diff lines, `--oneline`, `--graph`, a custom `--format`, `--format=fuller`).
const GENERIC_ROWS: &[&str] = &[
    "gitlog_date_iso",
    "gitlog_date_relative",
    "gitlog_patch",
    "gitlog_oneline",
    "gitlog_graph",
    "gitlog_format_custom",
    "gitlog_fuller",
    // Entry 13: `--oneline`, `--graph` and `--format` are not this layout, as before.
    "gitlog13_oneline",
    "gitlog13_graph",
    "gitlog13_format_custom",
    // T-301 #8: a patch log of two commits is read by the git show family; its Normal is the
    // generic pass (the Ultra is the per-commit rows, checked in test_rewrite_git_diff).
    "gitlog_patch_two_commits",
];

#[test]
fn weekday_of_matches_the_known_days() {
    assert_eq!(weekday_of(2026, 11, 23), "Mon");
    assert_eq!(weekday_of(2026, 1, 1), "Thu");
    assert_eq!(weekday_of(2000, 2, 29), "Tue");
    assert_eq!(weekday_of(2024, 3, 3), "Sun");
}

#[test]
fn undoing_the_layout_gives_back_the_sample_and_every_layout_edge_row() {
    let (mut checked, mut generic) = (0, Vec::new());
    // The `gitlog13_*` rows (entry 13) are checked too: the layout with ids is expanded first.
    for case in load().into_iter().filter(|c| c.name.starts_with("gitlog")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let f = family(&case.command);
        // A row the family does not parse has no layout: the generic pass.
        let normal = f.render(&case.command, &raw, Level::Normal).unwrap_or_default();
        let has_layout = normal.first().is_some_and(|l| l.starts_with("author ") || is_id_line(l));
        if !has_layout {
            generic.push(case.name.clone());
            continue;
        }
        assert_same_lines(&case.name, &restore(&expand_ids(&normal)), &raw);
        checked += 1;
    }
    assert!(checked >= 12, "only {checked} layout rows checked");
    generic.sort();
    let mut expected: Vec<String> = GENERIC_ROWS.iter().map(|s| s.to_string()).collect();
    expected.sort();
    assert_eq!(generic, expected, "the rows on the generic pass");
}

#[test]
fn undoing_the_layout_gives_back_a_real_log_of_200_commits_of_this_repo() {
    let raw = raw_case(FAMILY, "this_repo_200");
    let normal = family("git log -n 200").render("git log -n 200", &raw, Level::Normal).expect("parsable");
    assert!(normal[0].starts_with("author ") || is_id_line(&normal[0]), "the layout applies to the real log");
    assert_same_lines("this_repo_200", &restore(&expand_ids(&normal)), &raw);
}

#[test]
fn the_default_case_is_a_header_and_one_row_per_commit_in_ultra_and_a_long_history_is_capped() {
    let raw = raw_case(FAMILY, "default");
    // Entry 13: the Ultra header (the commit count, the dates, the authors), then one row per
    // commit. Bodies are not in Ultra. This case has three commits by one author.
    let ultra = family("git log").render("git log", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 4, "{ultra:?}");
    assert_eq!(ultra[0], "3 commits 2026-11-27..2026-11-27 | Dev Ker 3", "{ultra:?}");
    assert!(ultra[1].starts_with("81f0d7e "), "{ultra:?}");
    assert!(!ultra.iter().any(|l| l.contains("Longer body line one.")), "bodies of later commits are not in Ultra");

    let many: Vec<String> = (0..25).map(|i| format!("{:07x}{:033}  subject {i}", i, 0)).collect();
    let capped = family("git log --oneline").render("git log --oneline", &many, Level::Ultra).unwrap();
    assert_eq!(capped.len(), 21);
    assert_eq!(capped.last().unwrap(), "+5 older");
}

/// T-302: the Ultra of a medium log keeps the header over every commit and
/// the newest 20 rows, then the count of the rest. The 30-commit fixture is `gitlog_ultra_cap`;
/// its Ultra is the proposed block of the entry, 709 bytes.
#[test]
fn a_thirty_commit_log_counts_all_commits_and_lists_the_newest_twenty() {
    let raw: Vec<String> = load()
        .into_iter()
        .find(|c| c.name == "gitlog_ultra_cap")
        .expect("the fixture row")
        .original
        .lines()
        .map(String::from)
        .collect();
    let ultra = family("git log").render("git log", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "30 commits 2026-11-01..2026-11-28 | Mai Tran 10, Thanh Cao 20", "{ultra:?}");
    assert_eq!(ultra.len(), 22, "the header, twenty rows and the count: {ultra:?}");
    assert_eq!(ultra[1], "fe6e50b release: v0.2.0");
    assert_eq!(ultra[20], "c631419 perf(io): avoid a copy");
    assert_eq!(ultra[21], "+10 older commits");
    assert_eq!(bytes(&ultra), 709);
}

/// T-302: a single commit beyond the cap is `+1 older commit` (the singular, through `counted`).
#[test]
fn one_commit_beyond_the_cap_is_the_singular_count() {
    let raw: Vec<String> = load()
        .into_iter()
        .find(|c| c.name == "gitlog_cap_21")
        .expect("the 21-commit row")
        .original
        .lines()
        .map(String::from)
        .collect();
    let ultra = family("git log").render("git log", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 22, "{ultra:?}");
    assert_eq!(ultra[21], "+1 older commit");
}

// ── Layout with ids (rewrite.md entry 13) ──────────────────────────────────────

/// The Ultra layout (entry 13) computed from the raw medium output, without the family: the
/// header (the commit count, the oldest and newest day, the authors by name with their counts
/// in first-appearance order), then one row per commit of the newest 20 (T-302) and `+N older
/// commit(s)` for the rest: the 7-character id, ` M` for a merge,
/// the decoration in parentheses, and the subject.
fn expected_ultra(raw: &[String]) -> Vec<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    struct Row {
        sha: String,
        deco: Option<String>,
        merge: bool,
        author: String,
        date: String,
        subject: String,
    }
    let mut rows: Vec<Row> = Vec::new();
    for line in raw {
        if let Some(rest) = line.strip_prefix("commit ") {
            let (sha, deco) = match rest.split_once(" (") {
                Some((s, d)) => (s.to_string(), Some(d.trim_end_matches(')').to_string())),
                None => (rest.to_string(), None),
            };
            rows.push(Row { sha, deco, merge: false, author: String::new(), date: String::new(), subject: String::new() });
        } else if let Some(r) = rows.last_mut() {
            if let Some(who) = line.strip_prefix("Author: ") {
                r.author = who.rsplit_once(" <").expect("name <mail>").0.to_string();
            } else if let Some(when) = line.strip_prefix("Date:   ") {
                let p: Vec<&str> = when.split_whitespace().collect();
                let m = MONTHS.iter().position(|x| *x == p[1]).expect("month") + 1;
                r.date = format!("{}-{m:02}-{:02}", p[4], p[2].parse::<u32>().expect("day"));
            } else if line.starts_with("Merge: ") {
                r.merge = true;
            } else if r.subject.is_empty() {
                if let Some(text) = line.strip_prefix("    ") {
                    r.subject = text.to_string();
                }
            }
        }
    }
    let mut authors: Vec<(String, usize)> = Vec::new();
    for r in &rows {
        match authors.iter_mut().find(|(a, _)| *a == r.author) {
            Some((_, k)) => *k += 1,
            None => authors.push((r.author.clone(), 1)),
        }
    }
    let oldest = rows.iter().map(|r| r.date.clone()).min().unwrap_or_default();
    let newest = rows.iter().map(|r| r.date.clone()).max().unwrap_or_default();
    let who: Vec<String> = authors.iter().map(|(a, k)| format!("{a} {k}")).collect();
    let plural = if rows.len() == 1 { "" } else { "s" };
    let mut out = vec![format!("{} commit{plural} {oldest}..{newest} | {}", rows.len(), who.join(", "))];
    // T-302: the rows are the newest 20 commits; the rest is counted.
    for r in rows.iter().take(20) {
        let mut line = r.sha[..7].to_string();
        if r.merge {
            line.push_str(" M");
        }
        if let Some(d) = &r.deco {
            line.push_str(&format!(" ({d})"));
        }
        line.push(' ');
        line.push_str(&r.subject);
        out.push(line);
    }
    if rows.len() > 20 {
        let more = rows.len() - 20;
        out.push(format!("+{more} older commit{}", if more == 1 { "" } else { "s" }));
    }
    out
}

/// The rows of the case table that are the medium layout (not the generic pass).
fn medium_rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("gitlog") && !GENERIC_ROWS.contains(&c.name.as_str()))
        .map(|c| (c.name, c.command, c.original.lines().map(String::from).collect()))
        .filter(|(_, _, raw): &(String, String, Vec<String>)| raw.first().is_some_and(|l| l.starts_with("commit ")))
        .collect()
}

#[test]
fn ultra_is_the_commit_count_and_one_row_per_commit_on_every_medium_row() {
    // C4: Ultra keeps the counts, the names, the ids of the commits, the merge marks, the
    // decorations and the subjects, and nothing else; it is never larger than Normal.
    let rows = medium_rows();
    assert!(rows.len() >= 14, "the medium rows are checked: {}", rows.len());
    for (name, cmd, raw) in rows {
        let f = family(&cmd);
        let normal = f.render(&cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(&cmd, &raw, Level::Ultra).expect("parsable");
        assert_eq!(ultra, expected_ultra(&raw), "{name} via `{cmd}`: the Ultra layout");
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is larger than Normal");
    }
}

#[test]
fn the_sample_has_its_two_pairs_with_ids_and_its_ultra_lines() {
    // The sample (gitlog_multi_author, recaptured by T-299 from the fixture builder: 8 commits, three authors):
    // the ids in first-appearance order, and the Ultra header.
    let raw: Vec<String> = load()
        .into_iter()
        .find(|c| c.name == "gitlog_multi_author")
        .expect("the sample row")
        .original
        .lines()
        .map(String::from)
        .collect();
    let normal = family("git log").render("git log", &raw, Level::Normal).unwrap();
    assert_eq!(normal[0], "a1 Zoë Ångström <zoe@example.test> | tz +0100");
    assert_eq!(normal[1], "a2 Ben Carter <ben@example.test> | tz -0500");
    assert_eq!(normal[2], "a3 Dana Ruiz <dana@example.test> | tz +0000");
    assert!(normal[3].ends_with(" a1") && normal.iter().any(|l| l.ends_with(" a2")), "{normal:?}");
    let ultra = family("git log").render("git log", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "8 commits 2025-12-31..2026-01-01 | Zoë Ångström 3, Ben Carter 3, Dana Ruiz 2");
    assert_eq!(ultra.len(), 9);
}

#[test]
fn the_layout_with_ids_is_undone_on_every_gitlog13_row() {
    // C3/G3: expand the ids to `author | tz` lines, then the T-282 undo gives the original back.
    let mut checked = 0;
    for (name, cmd, raw) in medium_rows().into_iter().filter(|(n, _, _)| n.starts_with("gitlog13_") || n == "gitlog_multi_author") {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parsable");
        if normal.first().is_some_and(|l| is_id_line(l)) {
            assert_same_lines(&name, &restore(&expand_ids(&normal)), &raw);
            checked += 1;
        }
    }
    assert!(checked >= 5, "the rows with ids are checked: {checked}");
}

#[test]
fn undoing_the_layout_gives_back_a_live_git_log_of_200_commits_of_this_repo() {
    // The live `git log -n 200` of this repository. Skipped where git cannot run here.
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/");
    let Ok(out) = std::process::Command::new("git").args(["log", "-n", "200"]).current_dir(root).output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    if raw.len() < 3 {
        return;
    }
    let normal = family("git log -n 200").render("git log -n 200", &raw, Level::Normal).expect("parsable");
    assert_same_lines("live git log -n 200", &restore(&expand_ids(&normal)), &raw);
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family("git log").render("git log", &garbage, Level::Normal).is_none());
}
