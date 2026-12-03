//! Losslessness of the `git diff` layout (`rewrite.md` entry 4, T-278).
//!
//! The Normal layout prints a file as `path  +A -D`, then its extended header lines
//! and hunks. For a plain modification (the `--- a/P` and `+++ b/P` lines repeat the
//! file line's path) the two lines are dropped. `restore` undoes that without using
//! the rewriter: it rebuilds the `diff --git a/P b/P` line from the file line and puts
//! the two lines back before the first hunk of each plain modification. The proof is
//! `restore(Normal) == original`, byte for byte, on every `diff_*` row of
//! `tests/testcase.csv`, and on a real `git diff HEAD~1` of this repository.

use squeez::rewrite::{render_command, Level};

/// Lines of a file section that are not its header.
fn is_file_header(line: &str) -> bool {
    if line.starts_with(' ') || line.starts_with(['+', '-', '@', '\\']) || line.is_empty() {
        return false;
    }
    if line.ends_with("  binary") {
        return true;
    }
    match line.rsplit_once("  +") {
        Some((label, counts)) => match counts.split_once(" -") {
            Some((a, b)) => {
                !label.is_empty()
                    && !a.is_empty()
                    && !b.is_empty()
                    && a.bytes().all(|c| c.is_ascii_digit())
                    && b.bytes().all(|c| c.is_ascii_digit())
            }
            None => false,
        },
        None => false,
    }
}

/// The file line's paths: `P` for `P`, `(old, new)` for `old => new`.
fn label_paths(line: &str) -> (String, String) {
    let label = match line.strip_suffix("  binary") {
        Some(l) => l.to_string(),
        None => line.rsplit_once("  +").map(|(l, _)| l.to_string()).unwrap_or_default(),
    };
    match label.split_once(" => ") {
        Some((old, new)) => (old.to_string(), new.to_string()),
        None => (label.clone(), label),
    }
}

/// Undoes the layout: the original diff, byte for byte.
pub fn restore(normal: &[String]) -> Vec<String> {
    // Sections: the file line, then its lines, as printed in Normal.
    let mut sections: Vec<(Option<String>, Vec<String>)> = vec![(None, Vec::new())];
    for line in normal {
        if is_file_header(line) {
            sections.push((Some(line.clone()), Vec::new()));
        } else {
            sections.last_mut().unwrap().1.push(line.clone());
        }
    }
    let mut out = Vec::new();
    for (file_line, body) in sections {
        let Some(file_line) = file_line else {
            out.extend(body);
            continue;
        };
        let (old, new) = label_paths(&file_line);
        if old.starts_with('"') {
            // A quoted label is git's own text: `diff --git ` and the label, as it was.
            out.push(format!("diff --git {old}"));
        } else {
            out.push(format!("diff --git a/{old} b/{new}"));
        }
        let plain = old == new
            && !old.starts_with('"')
            && !file_line.ends_with("  binary")
            && body.iter().any(|l| l.starts_with("index "))
            && body.iter().any(|l| l.starts_with("@@"));
        let first_hunk = body.iter().position(|l| l.starts_with("@@")).unwrap_or(body.len());
        let had_pair = body[..first_hunk].iter().any(|l| l.starts_with("--- ") || l.starts_with("+++ "));
        if plain && !had_pair {
            out.extend(body[..first_hunk].iter().cloned());
            out.push(format!("--- a/{new}"));
            out.push(format!("+++ b/{new}"));
            out.extend(body[first_hunk..].iter().cloned());
        } else {
            out.extend(body);
        }
    }
    out
}

/// The check for one diff: the restored Normal is the original.
fn check_round_trip(name: &str, cmd: &str, original: &[String]) {
    // The framework's rendering: the family's, or the lossless generic one when it does
    // not read the diff (a quoted path, for example).
    let normal = render_command(cmd, original, Level::Normal).expect("git diff has a family");
    assert_eq!(restore(&normal), original, "{name}: restore(Normal) differs from the original");
}

// ── The CSV rows (tests/testcase.csv) ───────────────────────────────────────

/// Splits `text` into records of fields (RFC 4180, as the harness reads it).
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => fields.push(std::mem::take(&mut field)),
                '\n' => {
                    fields.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut fields));
                }
                _ => field.push(c),
            }
        }
    }
    rows
}

#[test]
fn every_diff_row_of_the_case_table_round_trips() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/testcase.csv")).unwrap();
    let mut checked = 0;
    for row in csv_rows(&text).iter().skip(1).filter(|r| r.len() == 6 && r[0].starts_with("diff_")) {
        let lines: Vec<String> = row[3].lines().map(str::to_string).collect();
        check_round_trip(&row[0], &row[1], &lines);
        checked += 1;
    }
    assert!(checked >= 10, "the diff_* rows are in the table: {checked}");
}

#[test]
fn a_plain_modification_round_trips_with_the_pair_restored() {
    let original: Vec<String> = [
        "diff --git a/src/filter.rs b/src/filter.rs",
        "index ec3d9ab..183b533 100644",
        "--- a/src/filter.rs",
        "+++ b/src/filter.rs",
        "@@ -3,7 +3,5 @@ use crate::commands::{",
        " context",
        "-old",
        "+new",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    check_round_trip("plain", "git diff", &original);
}

// ── Real diff of this machine ───────────────────────────────────────────────

#[test]
fn a_real_diff_of_this_repository_round_trips() {
    // `git diff HEAD~1`, as this repository has it; skipped where there is no HEAD~1.
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/");
    let out = match std::process::Command::new("git").args(["diff", "HEAD~1"]).current_dir(root).output() {
        Ok(o) if o.status.success() => o,
        _ => return,
    };
    let original: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
    if original.is_empty() {
        return;
    }
    assert!(original.len() > 200, "a large real diff: {} lines", original.len());
    check_round_trip("git diff HEAD~1", "git diff HEAD~1", &original);
}
