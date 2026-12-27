//! `git diff` and `git show` rewriter (`docs/command-formats.md` section 2.3; rewrite.md
//! entry 14 for the commit header). Captures under `tests/golden/rewrite/git_diff/` are real
//! git 2.25.1 output in a scratch repository (multi-hunk worktree diff, a new file, a rename
//! in the index, a binary change, `git show` with and without `--stat`), this repository's own
//! `git diff --stat` and `git show HEAD`, and `large_single_file_synthetic`: the 14,758-line
//! bench fixture (synthetic: a one-file diff of one 14,397-line hunk).

use crate::common;

use common::git_layout::{assert_same_lines, expand_ids, is_id_line, restore};
use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "git_diff";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("git diff has a family")
}

const CASES: [(&str, &str); 8] = [
    ("worktree", "git diff"),
    ("cached_new_file", "git diff --cached"),
    ("cached_rename", "git diff --cached -M"),
    ("show_head", "git show HEAD"),
    ("show_stat", "git show --stat HEAD"),
    ("this_repo_stat", "git diff --stat"),
    ("this_repo_show_head", "git show HEAD"),
    ("large_single_file_synthetic", "git diff"),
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
fn the_large_single_file_diff_is_lossless_in_normal_and_under_five_percent_in_ultra() {
    // Synthetic: bench/fixtures/git_diff_large.txt, one file and one 14,397-line hunk.
    let raw = raw_case(FAMILY, "large_single_file_synthetic");
    let f = family("git diff");
    let normal = f.render("git diff", &raw, Level::Normal).unwrap();
    assert_normal_lossless(f, "git diff", &raw);
    let normal_bytes: usize = bytes(&normal);
    let raw_bytes: usize = bytes(&raw);
    assert!(normal_bytes <= raw_bytes, "Normal is never larger");
    let ultra = f.render("git diff", &raw, Level::Ultra).unwrap();
    let ultra_bytes: usize = bytes(&ultra);
    assert!(ultra_bytes * 20 < raw_bytes, "Ultra {ultra_bytes} B is not below 5% of {raw_bytes} B");
    assert_eq!(ultra.len(), 1, "one file, too many changes for its hunks: {ultra:?}");
}

#[test]
fn hunks_and_files_keep_their_order_in_normal() {
    let raw = raw_case(FAMILY, "worktree");
    let normal = family("git diff").render("git diff", &raw, Level::Normal).unwrap();
    let raw_hunks: Vec<&String> = raw.iter().filter(|l| l.starts_with("@@")).collect();
    let normal_hunks: Vec<&String> = normal.iter().filter(|l| l.starts_with("@@")).collect();
    assert_eq!(normal_hunks, raw_hunks);
    let raw_files: Vec<String> = raw.iter().filter_map(|l| l.strip_prefix("diff --git a/").and_then(|r| r.split(" b/").next()).map(str::to_string)).collect();
    let is_header = |l: &&String| (!l.starts_with([' ', '+', '-', '@', '\\'])) && (l.contains("  +") || l.ends_with("  binary"));
    let normal_files: Vec<String> = normal.iter().filter(is_header).map(|l| l.split("  ").next().unwrap().to_string()).collect();
    assert_eq!(normal_files, raw_files);
}

#[test]
fn ultra_gives_a_stat_line_per_file_and_hunks_only_for_small_files() {
    let raw = raw_case(FAMILY, "worktree");
    let ultra = family("git diff").render("git diff", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "a.txt +8 -1", "{ultra:?}");
    assert!(ultra.iter().any(|l| l.starts_with("@@ -1,3 +1,10 @@")), "small file keeps its hunk");
    assert!(ultra.iter().any(|l| l == "bin.dat binary"));
}

#[test]
fn rename_is_shown_as_old_arrow_new() {
    let raw = raw_case(FAMILY, "cached_rename");
    let normal = family("git diff --cached -M").render("git diff --cached -M", &raw, Level::Normal).unwrap();
    assert_eq!(normal[0], "b.txt => bee.txt  +1 -1");
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family("git diff").render("git diff", &garbage, Level::Normal).is_none());
}

// ── git show: the commit header (rewrite.md entry 14) ───────────────────────────

/// A Normal text has a commit part when it has the log layout's author line or its id table.
fn has_commit_layout(normal: &[String]) -> bool {
    normal.iter().any(|l| l.starts_with("author ") || is_id_line(l))
}

/// The header line of a Normal file block: `path  +A -D` or `path  binary`. A patch line
/// (`+`, `-`, space, `@`, `\`) and a message line (two spaces) are never one.
fn file_block_header(l: &str) -> Option<&str> {
    if l.starts_with(['+', '-', ' ', '@', '\\']) {
        return None;
    }
    let label = match l.strip_suffix("  binary") {
        Some(label) => label,
        None => {
            let (label, counts) = l.rsplit_once("  +")?;
            let (a, b) = counts.split_once(" -")?;
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
            if !digits(a) || !digits(b) {
                return None;
            }
            label
        }
    };
    (!label.is_empty()).then_some(label)
}

/// The file blocks of a Normal text back to `git diff`'s lines: the `diff --git` line is
/// rebuilt from the label (`old => new` for a rename), and a plain modification with hunks
/// gets its `---`/`+++` pair back before the first hunk (Normal leaves that pair out).
fn restore_files(lines: &[String]) -> Vec<String> {
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| file_block_header(&lines[i]).is_some()).collect();
    let mut out = Vec::new();
    for (n, &i) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(lines.len());
        let label = file_block_header(&lines[i]).expect("a file block");
        let (old, new) = label.split_once(" => ").unwrap_or((label, label));
        let body = &lines[i + 1..end];
        out.push(format!("diff --git a/{old} b/{new}"));
        let pair_left_out = !lines[i].ends_with("  binary")
            && old == new
            && body.iter().any(|l| l.starts_with("index "))
            && body.iter().any(|l| l.starts_with("@@"))
            && !body.iter().take_while(|l| !l.starts_with("@@")).any(|l| l.starts_with("--- "));
        match body.iter().position(|l| l.starts_with("@@")).filter(|_| pair_left_out) {
            Some(at) => {
                out.extend(body[..at].iter().cloned());
                out.push(format!("--- a/{old}"));
                out.push(format!("+++ b/{old}"));
                out.extend(body[at..].iter().cloned());
            }
            None => out.extend(body.iter().cloned()),
        }
    }
    out
}

/// Undoes a `git show` Normal text: the tag's lines (kept as they are), the commit part by
/// `restore` (after `expand_ids`), one blank line, then the file blocks.
fn restore_show(normal: &[String]) -> Vec<String> {
    let k = normal.iter().position(|l| file_block_header(l).is_some()).unwrap_or(normal.len());
    let head_end = if k > 0 && k < normal.len() && normal[k - 1].is_empty() { k - 1 } else { k };
    let head = &normal[..head_end];
    let commit_at = head.iter().position(|l| l.starts_with("author ") || is_id_line(l)).unwrap_or(head.len());
    let mut out: Vec<String> = head[..commit_at].to_vec();
    if commit_at < head.len() {
        out.extend(restore(&expand_ids(&head[commit_at..])));
    }
    if !head.is_empty() && k < normal.len() {
        out.push(String::new());
    }
    out.extend(restore_files(&normal[k..]));
    out
}

/// `(new path, added, removed)` of each file of a raw patch, counted as `git diff` counts
/// them (the `---`/`+++` lines before the first hunk are not changes).
fn raw_files(raw: &[String]) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    let mut in_hunk = false;
    for l in raw {
        if let Some(rest) = l.strip_prefix("diff --git a/") {
            out.push((rest.split_once(" b/").map_or("", |(_, new)| new).to_string(), 0, 0));
            in_hunk = false;
        } else if l.starts_with("@@") {
            in_hunk = true;
        } else if let (true, Some(file)) = (in_hunk, out.last_mut()) {
            if l.starts_with('+') {
                file.1 += 1;
            } else if l.starts_with('-') {
                file.2 += 1;
            }
        }
    }
    out
}

#[test]
fn undoing_the_normal_layout_gives_back_every_git_show_row_and_the_real_capture() {
    let mut cases: Vec<(String, String, Vec<String>)> = load()
        .into_iter()
        .filter(|c| c.command.starts_with("git show"))
        .map(|c| (c.name, c.command, c.original.lines().map(String::from).collect()))
        .collect();
    cases.push(("this_repo_show_head".into(), "git show HEAD".into(), raw_case(FAMILY, "this_repo_show_head")));
    let (mut checked, mut generic) = (0, Vec::new());
    for (name, cmd, raw) in &cases {
        let normal = family(cmd).render(cmd, raw, Level::Normal).unwrap_or_default();
        if !has_commit_layout(&normal) {
            generic.push(name.clone());
            continue;
        }
        assert_same_lines(name, &restore_show(&normal), raw);
        checked += 1;
    }
    // Entry 14 leaves two outputs on the generic pass as they were: a merge's combined diff
    // (`diff --cc`, not parsed) and two commits with patches (one commit header per output).
    generic.sort();
    assert_eq!(generic, ["gitshow_merge_conflict", "gitshow_two_commits"], "the rows on the generic pass");
    assert!(checked >= 10, "only {checked} git show rows checked");
}

#[test]
fn normal_has_the_log_header_and_ultra_is_the_hash_subject_and_one_line_per_file() {
    // The entry's own sample (rewrite.md entry 14): Ultra is 49 bytes with the final newline
    // (the entry counts 48, which is the same two lines without it).
    let sample = load().into_iter().find(|c| c.name == "gitshow_sample").expect("the entry's sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let f = family("git show HEAD");
    let normal = f.render("git show HEAD", &raw, Level::Normal).unwrap();
    assert_eq!(normal[0], "author Thanh Cao <thanh@example.com> | tz +0700");
    assert_eq!(normal[1], "836fae05ab6c73aae902647529ce3b6bd45e0e90 2026-11-23 10:33:00");
    assert_eq!(normal[2], "  fix: change number 3");
    let ultra = f.render("git show HEAD", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, ["836fae0 fix: change number 3", "f3 +1 -0 (new file)"]);
}

#[test]
fn ultra_of_a_real_commit_keeps_its_hash_subject_and_every_file_count_and_cuts_the_hunks() {
    let raw = raw_case(FAMILY, "this_repo_show_head");
    let f = family("git show HEAD");
    let ultra = f.render("git show HEAD", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "ca6fb39 fix(retrieve): absolute CLI path in the teach line; teach line whenever squeez is on");
    assert!(!ultra.iter().any(|l| l.starts_with("@@")), "hunks are cut in Ultra");
    let files = raw_files(&raw);
    assert!(files.len() >= 5, "the real commit has files: {files:?}");
    for (new, plus, minus) in files {
        let want = format!("{new} +{plus} -{minus}");
        assert!(ultra.iter().any(|l| l.starts_with(&want)), "{want} is not in {ultra:?}");
    }
}

#[test]
fn the_tag_header_is_kept_verbatim_in_normal() {
    let tag = load().into_iter().find(|c| c.name == "gitshow_tag").expect("the tag row");
    let raw: Vec<String> = tag.original.lines().map(String::from).collect();
    let normal = family(&tag.command).render(&tag.command, &raw, Level::Normal).unwrap();
    assert_eq!(normal[..6], raw[..6], "tag, tagger, date, blank, message, blank");
}

/// T-300 #6: a mode change is shown in Ultra as `path mode OLD->NEW`, not as `+0 -0`, which
/// reads as no change. A change with content keeps its counts after the mode.
#[test]
fn ultra_shows_a_mode_change_and_does_not_read_it_as_no_change() {
    for name in ["diff_mode_change_only", "diff_multi_file_mix"] {
        let case = load().into_iter().find(|c| c.name == name).expect("the row");
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let ultra = family(&case.command).render(&case.command, &raw, Level::Ultra).expect("parsable");
        let joined = ultra.join("\n");
        assert!(!joined.contains("+0 -0") || joined.contains(" mode "), "{name}: {ultra:?}");
        assert!(joined.contains("mode.txt mode 100644->100755"), "{name}: the mode change is kept: {ultra:?}");
    }
}

/// T-300 #5: `git log -p` is read as `git show` for each commit: its Ultra keeps the commit
/// row and each file as `path +N -N`, and never cuts a diff (no `---`/`+++`/`@@`/`-beta` lines).
#[test]
fn a_patch_log_ultra_is_the_commit_and_the_per_file_counts() {
    let case = load().into_iter().find(|c| c.name == "gitlog_patch").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let ultra = family(&case.command).render(&case.command, &raw, Level::Ultra).expect("parsable");
    assert!(ultra.iter().any(|l| l == "docs/notes.txt +1 -0"), "{ultra:?}");
    assert!(ultra.iter().all(|l| !l.starts_with("---") && !l.starts_with("+++") && !l.starts_with("@@") && l != "..."), "a cut diff: {ultra:?}");
    // The Normal of a patch log stays the generic lossless pass (its raw commit header).
    let normal = family(&case.command).render(&case.command, &raw, Level::Normal).expect("parsable");
    assert!(normal[0].starts_with("commit "), "{normal:?}");
}
