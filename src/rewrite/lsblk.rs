//! `lsblk` (rewrite.md entry 21; `docs/command-formats.md` section 2.4).
//!
//! The header holds the column names, `NAME` first (`lsblk`, `lsblk -f`, `-o`, `-l`).
//! A row's NAME cell is the device tree: spaces and tree characters (`|-`, `` `- ``,
//! `├─`, `└─`, `│`, `─`) then the device name, which holds no space. The other cells are
//! placed by their position under the header words: a value overlaps the column whose
//! header word it sits under (numbers are right-aligned, text left-aligned). The last
//! column is the rest of the line, byte for byte (`MOUNTPOINT` may hold spaces, and it
//! may be empty). A row whose value is not under exactly one column, or a middle cell
//! that is empty, is not this layout: `None` (the generic pass). An empty middle cell
//! (`lsblk -f` prints one for a device with no file system) cannot be shown by the
//! one-space rule, so the listing keeps today's layout.
//!
//! Normal: the NAME cell (tree kept), then the cells joined by one space, the last cell
//! byte for byte; an empty last cell ends the row.
//!
//! Ultra: the columns `MAJ:MIN`, `RM` and `RO` go; in the `-f` table `UUID`, `FSAVAIL`
//! and `FSUSE%` go too (the file-system details a model does not act on). The loop
//! devices (`TYPE loop`, with any children) become one line `N loop devices (snap
//! images)` where the first of them was. The tree, the sizes with their printed decimal
//! separator, and the mount points stay.

use crate::rewrite::{Facts, Rewriter};
use super::paths::{is_program};
use crate::strategies::normal;

/// The column names `lsblk` prints (its default columns and the others it can show).
const KNOWN: &[&str] = &[
    "NAME", "MAJ:MIN", "RM", "SIZE", "RO", "TYPE", "MOUNTPOINT", "MOUNTPOINTS", "FSTYPE", "LABEL", "UUID", "FSAVAIL",
    "FSUSE%", "FSSIZE", "FSUSED", "FSVER", "PARTLABEL", "PARTUUID", "PARTTYPE", "PARTTYPENAME", "MODEL", "SERIAL",
    "VENDOR", "REV", "ROTA", "RAND", "TRAN", "HCTL", "STATE", "PKNAME", "KNAME", "PATH", "ALIGNMENT", "MIN-IO",
    "OPT-IO", "PHY-SEC", "LOG-SEC", "SCHED", "RQ-SIZE", "DISC-ALN", "DISC-GRAN", "DISC-MAX", "DISC-ZERO", "WSAME",
    "WWN", "RA", "ZONED", "ID-LINK", "DAX", "HOTPLUG", "SUBSYSTEMS", "DEVICE", "DEVTYPE", "GROUP", "MODE", "OWNER",
];

/// The columns the Ultra drops (rewrite.md entry 21).
const ULTRA_DROPS: [&str; 3] = ["MAJ:MIN", "RM", "RO"];
/// The file-system columns the Ultra also drops from the `lsblk -f` table.
const ULTRA_FILE_SYSTEM_DROPS: [&str; 3] = ["UUID", "FSAVAIL", "FSUSE%"];

/// One device row. `cells[k]` is the value of column `k + 1` of the header; the last
/// one is the rest of the line (`MOUNTPOINT`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The NAME cell: the tree prefix and the device name.
    pub name: String,
    /// The length of the tree prefix: 0 at the top of the tree, more below it.
    pub depth: usize,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// The lines as printed (after `clean_lines`); facts read these.
    pub lines: Vec<String>,
    /// The header's column names, `NAME` first.
    pub names: Vec<String>,
    pub rows: Vec<Row>,
}

pub struct Lsblk;

impl Rewriter for Lsblk {
    type Model = Model;

    fn name(&self) -> &'static str {
        "lsblk"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd.split_whitespace().filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "lsblk"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_lines(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        let mut out = vec![m.names.join(" ")];
        for r in &m.rows {
            let mut parts = vec![r.name.clone()];
            parts.extend(r.cells.iter().filter(|c| !c.is_empty()).cloned());
            out.push(parts.join(" "));
        }
        out
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        let file_system = m.names.iter().any(|n| n == "FSTYPE");
        let dropped = |n: &str| ULTRA_DROPS.contains(&n) || (file_system && ULTRA_FILE_SYSTEM_DROPS.contains(&n));
        let keep: Vec<usize> = (1..m.names.len()).filter(|&j| !dropped(&m.names[j])).collect();
        let mut header = vec![m.names[0].clone()];
        header.extend(keep.iter().map(|&j| m.names[j].clone()));
        let type_at = m.names.iter().position(|n| n == "TYPE");

        let mut body: Vec<String> = Vec::new();
        let mut loops = 0;
        let mut summary_at: Option<usize> = None;
        let mut under_loop: Option<usize> = None;
        for r in &m.rows {
            // The children of a loop device go with it.
            if let Some(depth) = under_loop {
                if r.depth > depth {
                    continue;
                }
                under_loop = None;
            }
            if type_at.is_some_and(|t| r.value(t) == "loop") {
                loops += 1;
                if summary_at.is_none() {
                    summary_at = Some(body.len());
                }
                under_loop = Some(r.depth);
                continue;
            }
            let mut parts = vec![r.name.clone()];
            parts.extend(keep.iter().map(|&j| r.value(j)).filter(|v| !v.is_empty()).map(String::from));
            body.push(parts.join(" "));
        }
        if let Some(at) = summary_at {
            body.insert(at, format!("{loops} loop devices (snap images)"));
        }
        let mut out = vec![header.join(" ")];
        out.extend(body);
        out
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        // The words of every line, in order: Normal changes the spaces only, so the words
        // of the raw listing and of its Normal form are the same.
        let cleaned = normal::clean_lines(lines);
        let header: Vec<&str> = cleaned.first()?.split_whitespace().collect();
        if header.first() != Some(&"NAME") || header.iter().any(|h| !KNOWN.contains(h)) {
            return None;
        }
        let mut f = Facts::new();
        for (i, l) in cleaned.iter().enumerate() {
            let words: Vec<&str> = l.split_whitespace().collect();
            f.insert(format!("lsblk|{i}|{}", words.join("\u{1f}")));
        }
        Some(f)
    }
}

impl Row {
    /// The value of the column at header index `j` (1 or more; 0 is NAME).
    fn value(&self, j: usize) -> &str {
        &self.cells[j - 1]
    }
}

/// Whether a character belongs to a tree prefix: a space or a tree character.
fn is_tree(c: char) -> bool {
    c == ' ' || matches!(c, '|' | '`' | '-' | '\u{2500}' | '\u{2502}' | '\u{251c}' | '\u{2514}')
}

/// The NAME cell of a row: the tree prefix and the device name. Returns the cell and
/// the rest of the line, from the space that ends the name.
fn split_name(line: &str) -> Option<(&str, &str)> {
    let start = line.find(|c: char| !is_tree(c))?;
    let end = line[start..].find(' ').map_or(line.len(), |i| start + i);
    Some((&line[..end], &line[end..]))
}

/// The spans, in characters, of the whitespace-separated words of `s`. Columns are
/// characters: a tree character such as `├` is one column, three bytes wide.
fn word_spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut count = 0;
    for c in s.chars() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(count),
            (true, Some(b)) => {
                out.push((b, count));
                start = None;
            }
            _ => {}
        }
        count += 1;
    }
    if let Some(b) = start {
        out.push((b, count));
    }
    out
}

/// The bytes where each character of `s` starts, and the end of `s`.
fn char_bytes(s: &str) -> Vec<usize> {
    s.char_indices().map(|(b, _)| b).chain(std::iter::once(s.len())).collect()
}

fn parse_lines(lines: &[String]) -> Option<Model> {
    let header = lines.first()?;
    let spans: Vec<(usize, usize)> = word_spans(header);
    let at = char_bytes(header);
    let names: Vec<String> = spans.iter().map(|&(s, e)| header[at[s]..at[e]].to_string()).collect();
    if names.len() < 2 || names[0] != "NAME" || names.iter().any(|n| !KNOWN.contains(&n.as_str())) {
        return None;
    }
    let mut rows = Vec::with_capacity(lines.len() - 1);
    for line in &lines[1..] {
        rows.push(parse_row(line, &spans)?);
    }
    Some(Model { lines: lines.to_vec(), names, rows })
}

/// One row, its values placed under the header words. `spans[j]` is the header word of
/// column `j` (`spans[0]` is NAME), in characters. The last column is the rest of the line.
fn parse_row(line: &str, spans: &[(usize, usize)]) -> Option<Row> {
    let (name, _) = split_name(line)?;
    let name_chars = name.chars().count();
    let at = char_bytes(line);
    let last = spans.len() - 1;
    let last_start = spans[last].0;
    // `cells[j - 1]` holds the value of column `j`, for j in 1..=last.
    let mut cells = vec![String::new(); last];
    let mut last_value: Option<usize> = None;
    for (s, e) in word_spans(line).into_iter().filter(|&(s, _)| s >= name_chars) {
        if e > last_start {
            last_value.get_or_insert(s);
            continue;
        }
        let mut hits = (1..last).filter(|&j| spans[j].0 < e && s < spans[j].1);
        let j = hits.next()?;
        if hits.next().is_some() || !cells[j - 1].is_empty() {
            return None;
        }
        cells[j - 1] = line[at[s]..at[e]].to_string();
    }
    if let Some(s) = last_value {
        cells[last - 1] = line[at[s]..].to_string();
    }
    // A middle cell that is empty cannot be shown by the one-space rule.
    if cells[..last - 1].iter().any(|c| c.is_empty()) {
        return None;
    }
    let device = name.trim_start_matches(is_tree);
    Some(Row { name: name.to_string(), depth: name_chars - device.chars().count(), cells })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const SDA: &[&str] = &[
        "NAME                  MAJ:MIN RM   SIZE RO TYPE  MOUNTPOINT",
        "sda                     8:0    0 223.6G  0 disk  ",
        "|-sda1                  8:1    0   512M  0 part  /boot/efi",
        "`-sda6                  8:6    0 221.7G  0 part  ",
        "  `-sda6_crypt        253:0    0 221.6G  0 crypt ",
        "    `-vgubuntu-swap_1 253:2    0   980M  0 lvm   [SWAP]",
    ];

    #[test]
    fn the_tree_is_kept_and_the_cells_are_one_space_apart() {
        let m = parse_lines(&v(SDA)).unwrap();
        assert_eq!(Lsblk.normal(&m)[0], "NAME MAJ:MIN RM SIZE RO TYPE MOUNTPOINT");
        assert_eq!(Lsblk.normal(&m)[1], "sda 8:0 0 223.6G 0 disk");
        assert_eq!(Lsblk.normal(&m)[2], "|-sda1 8:1 0 512M 0 part /boot/efi");
        assert_eq!(Lsblk.normal(&m)[4], "  `-sda6_crypt 253:0 0 221.6G 0 crypt");
        assert_eq!(Lsblk.normal(&m)[5], "    `-vgubuntu-swap_1 253:2 0 980M 0 lvm [SWAP]");
        assert_eq!(m.rows[3].depth, 4);
    }

    #[test]
    fn the_ultra_drops_the_numbers_and_summarises_the_loops() {
        let lines = v(&[
            "NAME                  MAJ:MIN RM   SIZE RO TYPE  MOUNTPOINT",
            "loop0                   7:0    0  55.5M  1 loop  /snap/core18/2999",
            "loop1                   7:1    0     4K  1 loop  /snap/bare/5",
            "sda                     8:0    0 223.6G  0 disk  ",
            "|-sda1                  8:1    0   512M  0 part  /boot/efi",
        ]);
        let m = parse_lines(&lines).unwrap();
        assert_eq!(
            Lsblk.ultra(&m),
            v(&[
                "NAME SIZE TYPE MOUNTPOINT",
                "2 loop devices (snap images)",
                "sda 223.6G disk",
                "|-sda1 512M part /boot/efi",
            ])
        );
    }

    #[test]
    fn a_middle_cell_that_is_empty_or_a_value_between_columns_is_not_this_layout() {
        let blank_fs = v(&[
            "NAME                 FSTYPE      LABEL UUID                                   FSAVAIL FSUSE% MOUNTPOINT",
            "sda2                                                                             0   100%",
        ]);
        assert!(parse_lines(&blank_fs).is_none());
        assert!(parse_lines(&v(&["NAME SIZE", "sda 1 2 3"])).is_none(), "a value under no column");
        assert!(parse_lines(&v(&["Filesystem Size"])).is_none());
    }

    #[test]
    fn matches_lsblk_only() {
        assert!(Rewriter::matches(&Lsblk, "lsblk"));
        assert!(Rewriter::matches(&Lsblk, "/usr/bin/lsblk -f"));
        assert!(!Rewriter::matches(&Lsblk, "lsof"));
    }
}
