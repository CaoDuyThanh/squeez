//! `git blame` (rewrite.md entry 19, T-294): the grouped Normal and the per-author Ultra.
//!
//! The `blame_*` rows of `tests/testcase.csv` (the sample, the boundary, uncommitted,
//! unicode-author, one-commit, tab, empty and long-line rows, and the forms that keep today's
//! path) are checked by the table test. Here: the real `git blame src/filter.rs` of this
//! machine (golden `blame_real`), the sample and the rows where the layout applies.
//!
//! What Normal loses, stated precisely: the padding of the author column (the test recomputes
//! it from the widest name, counted in characters) and the padding of the line numbers (they
//! are right-aligned to the widest number). Nothing else: the hash, the date, the zone and the
//! code come back byte for byte. Ultra keeps the line count, each author's line count and the
//! first and last day of that author's lines.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::git_blame::GitBlame;
use squeez::rewrite::{for_command, Family, Level, Rewriter};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "git_blame";
const CMD: &str = "git blame src/filter.rs";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("git blame has a family")
}

/// `YYYY-MM-DD` at the start of `s`.
fn is_date_at(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|&i| b[i].is_ascii_digit())
}

/// The original lines of a Normal listing, rebuilt: each header goes on its lines, the author
/// is padded to the widest name (in characters) and the number is right-aligned to the widest
/// number, as `git blame` prints them. Trailing spaces are removed, as the shared clean does.
fn undo(normal: &[String]) -> Vec<String> {
    struct Row {
        hash: String,
        author: String,
        date: String,
        time: String,
        zone: String,
        number: usize,
        code: String,
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut header: Option<(String, String, String, String, String)> = None;
    for line in normal {
        if let Some(body) = line.strip_prefix("  ") {
            let (hash, author, date, time, zone) = header.clone().expect("a header comes first");
            let paren = body.find(')').expect("a number and a parenthesis");
            let number = body[..paren].parse().expect("a line number");
            let code = body[paren + 1..].strip_prefix(' ').unwrap_or("");
            rows.push(Row { hash, author, date, time, zone, number, code: code.to_string() });
        } else {
            let mut words = line.rsplitn(4, ' ');
            let (zone, time, date, front) = (words.next().unwrap(), words.next().unwrap(), words.next().unwrap(), words.next().unwrap());
            let (hash, author) = front.split_once(' ').expect("hash and author");
            header = Some((hash.to_string(), author.to_string(), date.to_string(), time.to_string(), zone.to_string()));
        }
    }
    let author_width = rows.iter().map(|r| r.author.chars().count()).max().unwrap_or(0);
    let number_width = rows.iter().map(|r| r.number.to_string().len()).max().unwrap_or(0);
    rows.iter()
        .map(|r| {
            format!(
                "{} ({:<aw$} {} {} {} {:>nw$}) {}",
                r.hash,
                r.author,
                r.date,
                r.time,
                r.zone,
                r.number,
                r.code,
                aw = author_width,
                nw = number_width
            )
            .trim_end()
            .to_string()
        })
        .collect()
}

/// The Ultra summary, read from the raw lines: the line count, then per author (most lines
/// first, equal counts in the order of their first line) the count and the first and last day.
fn expected_ultra(raw: &[String]) -> String {
    let mut authors: Vec<(String, usize, String, String)> = Vec::new();
    for line in clean_lines(raw) {
        let rest = line.split_once(" (").expect("a blame line").1;
        let at = rest.char_indices().map(|(i, _)| i).find(|&i| is_date_at(&rest[i..])).expect("a date");
        let name = rest[..at].trim_end().to_string();
        let date = rest[at..at + 10].to_string();
        match authors.iter_mut().find(|a| a.0 == name) {
            Some(a) => {
                a.1 += 1;
                if date < a.2 {
                    a.2 = date.clone();
                }
                if date > a.3 {
                    a.3 = date;
                }
            }
            None => authors.push((name, 1, date.clone(), date)),
        }
    }
    authors.sort_by_key(|a| std::cmp::Reverse(a.1));
    let by: Vec<String> = authors.iter().map(|a| format!("{} {} ({}..{})", a.0, a.1, a.2, a.3)).collect();
    format!("{} lines | by author: {}", clean_lines(raw).len(), by.join("; "))
}

#[test]
fn golden_and_oracles_on_the_real_blame() {
    let raw = raw_case(FAMILY, "blame_real");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "blame_real", &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn the_normal_undoes_to_the_original_on_every_blame_row_and_the_real_blame() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.name.starts_with("blame_")) {
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let cleaned = clean_lines(&original);
        if !Rewriter::matches(&GitBlame, &case.command) {
            // `-f`, `-e`, `-s`, `--porcelain`: today's path, not this layout.
            assert!(for_command(&case.command).is_none(), "{}", case.name);
            continue;
        }
        let normal = family().render(&case.command, &original, Level::Normal).expect("parsable");
        if normal == cleaned {
            // Not shorter than the raw listing: the raw lines are shipped (never larger).
            continue;
        }
        assert_eq!(undo(&normal), cleaned, "{}: the Normal does not undo to the original", case.name);
        checked += 1;
    }
    assert!(checked >= 7, "only {checked} blame rows checked");
    let raw = raw_case(FAMILY, "blame_real");
    let normal = family().render(CMD, &raw, Level::Normal).expect("parsable");
    assert_eq!(undo(&normal), clean_lines(&raw), "the real blame does not undo to the original");
}

#[test]
fn the_ultra_keeps_the_line_count_the_authors_and_their_days_on_the_sample_and_the_real_blame() {
    let sample = load().into_iter().find(|c| c.name == "blame_sample").expect("the sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let ultra = family().render(&sample.command, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, vec![expected_ultra(&raw)]);
    assert!(
        ultra[0].starts_with("8 lines | by author: claudioemmanuel 5 (2026-03-23..2026-04-07); Not Committed Yet 2 ("),
        "{}",
        ultra[0]
    );
    assert!(ultra[0].ends_with("); Dominik Cichon 1 (2026-04-18..2026-04-18)"), "{}", ultra[0]);

    let raw = raw_case(FAMILY, "blame_real");
    let ultra = family().render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, vec![expected_ultra(&raw)]);
}

#[test]
fn a_new_header_comes_when_the_commit_author_date_or_zone_changes() {
    let case = load().into_iter().find(|c| c.name == "blame_sample").expect("the sample row");
    let original: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family().render(&case.command, &original, Level::Normal).expect("parsable");
    let headers: Vec<&String> = normal.iter().filter(|l| !l.starts_with("  ")).collect();
    // Seven runs of one tuple: 1-2, 3, 4, 5, 6, 7, 8.
    assert_eq!(headers.len(), 7, "{normal:?}");
    assert!(headers.windows(2).all(|w| w[0] != w[1]), "two headers in a row are the same tuple");
}

#[test]
fn only_the_default_blame_is_this_layout() {
    for cmd in ["git blame src/filter.rs", "git blame -L 1,8 src/filter.rs", "git blame -w src/filter.rs"] {
        assert!(Rewriter::matches(&GitBlame, cmd), "{cmd}");
    }
    for cmd in ["git blame -f x", "git blame -e x", "git blame -s x", "git blame --porcelain x", "git blame --date=short x", "git status"] {
        assert!(!Rewriter::matches(&GitBlame, cmd), "{cmd}");
    }
}
