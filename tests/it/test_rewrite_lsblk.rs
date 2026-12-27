//! `lsblk` (rewrite.md entry 21; `docs/command-formats.md` section 2.4). The capture
//! `tests/golden/rewrite/lsblk/lsblk_real` is this machine's full `lsblk` in a UTF-8
//! locale (tree characters `├─`, `└─`). The entry's sample and the edge rows are rows of
//! `tests/testcase.csv` (`lsblk_*`).
//!
//! What Normal loses, stated precisely: the spaces that align the cells (the padding
//! between the NAME cell and the values, and between the values). Nothing else: the tree
//! prefix, every value and every mount point come back byte for byte, and the Normal
//! line is the original line with that padding removed.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::lsblk::Lsblk;
use squeez::rewrite::{for_command, Family, Level, Rewriter};

const FAMILY: &str = "lsblk";
const CMD: &str = "lsblk";

/// The characters of a tree prefix: spaces and the tree characters.
const TREE: &[char] = &['|', '`', '-', '\u{2500}', '\u{2502}', '\u{251c}', '\u{2514}', ' '];

fn family() -> &'static dyn Family {
    for_command(CMD).expect("lsblk has a family")
}

/// The NAME cell of a line and the rest of it. An independent scan: the tree prefix is
/// the leading spaces and tree characters, the device name ends at the next space.
fn name_cell(line: &str) -> (&str, &str) {
    let start = line.find(|c: char| !TREE.contains(&c)).expect("a device name");
    let end = line[start..].find(' ').map_or(line.len(), |i| start + i);
    (&line[..end], &line[end..])
}

/// The cells of an original line with `cols` columns (NAME included): the NAME cell,
/// the values between NAME and the last column, and the last column (the rest of the
/// line, with its padding gone).
fn cells_of_original(line: &str, cols: usize) -> (String, Vec<String>, String) {
    let (name, rest) = name_cell(line);
    let mut values = Vec::new();
    let mut s = rest.trim_start();
    for _ in 0..cols - 2 {
        let end = s.find(char::is_whitespace).unwrap_or(s.len());
        values.push(s[..end].to_string());
        s = s[end..].trim_start();
    }
    (name.to_string(), values, s.trim_end().to_string())
}

/// The cells of a Normal line with `cols` columns: the NAME cell, the values one space
/// apart, then the last cell (empty when the line ends after the values).
fn cells_of_normal(line: &str, cols: usize) -> (String, Vec<String>, String) {
    let (name, rest) = name_cell(line);
    let mut parts = rest.trim_start_matches(' ').splitn(cols - 1, ' ');
    let values: Vec<String> = (0..cols - 2).map(|_| parts.next().unwrap_or("").to_string()).collect();
    let last = parts.next().unwrap_or("").to_string();
    (name.to_string(), values, last)
}

/// The undo proof: each Normal line has the cells of its original line, and it is the
/// original line with the padding removed (one space between the cells).
fn assert_undoes(name: &str, original: &[String], normal: &[String]) {
    assert_eq!(normal.len(), original.len(), "{name}: the line count changed");
    let cols = original[0].split_whitespace().count();
    let header: Vec<&str> = original[0].split_whitespace().collect();
    assert_eq!(normal[0], header.join(" "), "{name}: the header");
    for (i, (o, n)) in original.iter().zip(normal).enumerate().skip(1) {
        let want = cells_of_original(o, cols);
        assert_eq!(cells_of_normal(n, cols), want, "{name} line {i}: the cells come back");
        let mut parts = vec![want.0.clone()];
        parts.extend(want.1.iter().cloned());
        if !want.2.is_empty() {
            parts.push(want.2.clone());
        }
        assert_eq!(n, &parts.join(" "), "{name} line {i}: the original with the padding removed");
    }
}

#[test]
fn golden_and_oracles_on_the_real_capture() {
    let raw = raw_case(FAMILY, "lsblk_real");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "lsblk_real", &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn the_layout_undoes_to_the_cells_on_the_sample_and_every_lsblk_edge_row() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.command.starts_with("lsblk")) {
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let normal: Vec<String> = case.normal.lines().map(String::from).collect();
        if Rewriter::parse(&Lsblk, &case.command, &original).is_some() {
            assert_undoes(&case.name, &original, &normal);
            checked += 1;
        } else {
            // Not the layout (a blank middle cell, too few cells, the `-f` table): as printed.
            let cleaned: Vec<String> = original.iter().map(|l| l.trim_end().to_string()).collect();
            assert_eq!(normal, cleaned, "{}: the listing stays as it is", case.name);
        }
    }
    assert!(checked >= 8, "only {checked} lsblk rows checked");
}

#[test]
fn the_layout_undoes_to_the_cells_on_the_real_capture() {
    let raw = raw_case(FAMILY, "lsblk_real");
    let normal = family().render(CMD, &raw, Level::Normal).expect("parsable");
    assert_undoes("lsblk_real", &raw, &normal);
}

/// The Ultra of entry 21 on the default columns, derived here from the original cells on
/// their own: the header without MAJ:MIN, RM and RO; the loop devices (with their
/// children) as one line where the first loop was; every other device as its NAME cell,
/// SIZE, TYPE and mount point (the empty mount point left out).
fn expected_ultra(raw: &[String]) -> Vec<String> {
    let header: Vec<&str> = raw[0].split_whitespace().collect();
    let cols = header.len();
    let keep: Vec<usize> = (1..cols).filter(|&j| !["MAJ:MIN", "RM", "RO"].contains(&header[j])).collect();
    let mut out = vec![std::iter::once(header[0])
        .chain(keep.iter().map(|&j| header[j]))
        .collect::<Vec<_>>()
        .join(" ")];
    let type_at = header.iter().position(|h| *h == "TYPE").expect("a TYPE column");
    let mut rows: Vec<String> = Vec::new();
    let mut loops = 0;
    let mut loop_at: Option<usize> = None;
    let mut under_loop: Option<usize> = None;
    for line in &raw[1..] {
        let (name, _) = name_cell(line);
        let depth = name.len() - name.trim_start_matches(|c: char| TREE.contains(&c)).len();
        if let Some(d) = under_loop {
            if depth > d {
                continue;
            }
            under_loop = None;
        }
        let (n, values, last) = cells_of_original(line, cols);
        let value = |j: usize| if j == cols - 1 { last.clone() } else { values[j - 1].clone() };
        if value(type_at) == "loop" {
            loops += 1;
            loop_at.get_or_insert(rows.len());
            under_loop = Some(depth);
            continue;
        }
        let mut parts = vec![n];
        parts.extend(keep.iter().map(|&j| value(j)).filter(|v| !v.is_empty()));
        rows.push(parts.join(" "));
    }
    if let Some(at) = loop_at {
        rows.insert(at, format!("{loops} loop devices (snap images)"));
    }
    out.extend(rows);
    out
}

#[test]
fn the_ultra_keeps_the_entry_facts_on_the_sample_and_the_real_capture() {
    let sample = load().into_iter().find(|c| c.name == "lsblk_sample").expect("the sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let ultra = family().render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, expected_ultra(&raw));
    let entry: Vec<String> = sample.ultra.lines().map(String::from).collect();
    assert_eq!(ultra, entry, "the entry's Ultra");

    let raw = raw_case(FAMILY, "lsblk_real");
    let ultra = family().render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, expected_ultra(&raw));
    assert_eq!(ultra[1], "24 loop devices (snap images)", "the 24 loop devices of this machine");
}

#[test]
fn a_blank_middle_cell_is_not_this_layout_and_matches_lsblk_only() {
    let blank = vec![
        "NAME                 FSTYPE      LABEL UUID                                   FSAVAIL FSUSE% MOUNTPOINT".to_string(),
        "sda2                                                                             0   100%".to_string(),
    ];
    assert!(Rewriter::parse(&Lsblk, "lsblk -f", &blank).is_none());
    assert!(Rewriter::matches(&Lsblk, "lsblk -o NAME,SIZE"));
    assert!(!Rewriter::matches(&Lsblk, "lsof"));
}
