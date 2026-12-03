//! `dpkg -l` and `dpkg-query -l` (rewrite.md entry 24, `docs/command-formats.md` section 2.4).
//!
//! The listing: three legend lines (fixed text), the header `||/ Name Version Architecture
//! Description`, a dashed line whose runs are the column widths, then one row per package:
//! the state code (desired, status and error flag: three characters, trailing blanks
//! trimmed), the name, the version, the architecture and the description (the last cell).
//! Every column is as wide as its widest cell, but never narrower than `MIN_WIDTHS`
//! (measured on dpkg's output here; `COLUMNS` does not change the listing).
//!
//! Normal: the legend and the dashed line go (their text and widths follow from the cells),
//! the header becomes `# status name version architecture description`, one space
//! between the cells, the description kept byte for byte. Only when every row has its
//! code and four more cells, and rebuilds exactly from them and the widths of the dashed
//! line; otherwise the listing stays as printed (generic).
//!
//! Ultra: `N packages | ii 5, un 4` (every state with its count, in first-appearance
//! order), then `name version` of the first 40 installed packages (`ii`), then
//! `+N more installed packages` when there are more (a machine has thousands). A package in
//! any other state than `ii`, `un` or `rc` is a problem: it is listed as `name version (state)`
//! and never capped. Packages in `un` and `rc` are only counted.

use crate::rewrite::columns::{counted, more_counted, pad_row, split_fields_allow_empty, ULTRA_LIST_CAP};
use crate::rewrite::{Facts, Rewriter};
use super::paths::base_name;

/// The three legend lines, as dpkg prints them.
const LEGEND: [&str; 3] = [
    "Desired=Unknown/Install/Remove/Purge/Hold",
    "| Status=Not/Inst/Conf-files/Unpacked/halF-conf/Half-inst/trig-aWait/Trig-pend",
    "|/ Err?=(none)/Reinst-required (Status,Err: uppercase=bad)",
];
/// The first line of the Normal layout.
const NORMAL_HEADER: &str = "# status name version architecture description";
/// The header's column names: the state code's, then name, version, architecture, description.
const HEADER: [&str; 5] = ["||/", "Name", "Version", "Architecture", "Description"];
/// The narrowest width of the name, version, architecture and description columns (the
/// dashed line): dpkg's minimum widths on this machine. A wider cell widens its column.
const MIN_WIDTHS: [usize; 4] = [14, 12, 12, 33];
/// The states that are only counted in Ultra: not installed (`un`), removed with its
/// configuration kept (`rc`).
const COUNTED_STATES: [&str; 2] = ["un", "rc"];
pub struct Dpkg;

/// One package row: the state code (`ii`, `un`, `iU`), name, version, architecture, description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub code: String,
    pub name: String,
    pub version: String,
    pub arch: String,
    pub desc: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub rows: Vec<Row>,
}

impl Rewriter for Dpkg {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "dpkg"
    }

    /// `dpkg -l` and `dpkg-query -l` (`--list` too), with package-name patterns after it.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().filter(|w| !w.contains('=')).collect();
        match words.as_slice() {
            [p, flag, ..] => matches!(base_name(p), "dpkg" | "dpkg-query") && matches!(*flag, "-l" | "--list"),
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Listing> {
        parse_table(lines)
    }

    fn normal(&self, m: &Listing) -> Vec<String> {
        let mut out = vec![NORMAL_HEADER.to_string()];
        out.extend(m.rows.iter().map(|r| [r.code.as_str(), r.name.as_str(), r.version.as_str(), r.arch.as_str(), r.desc.as_str()].join(" ")));
        out
    }

    fn ultra(&self, m: &Listing) -> Vec<String> {
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for r in &m.rows {
            match counts.iter_mut().find(|(c, _)| *c == r.code) {
                Some(e) => e.1 += 1,
                None => counts.push((r.code.as_str(), 1)),
            }
        }
        let states: Vec<String> = counts.iter().map(|(c, n)| format!("{c} {n}")).collect();
        let mut out = vec![format!("{} | {}", counted(m.rows.len(), "package", "packages"), states.join(", "))];
        let installed = m.rows.iter().filter(|r| r.code == "ii").count();
        let mut seen = 0;
        for r in &m.rows {
            match r.code.as_str() {
                "ii" => {
                    seen += 1;
                    if seen == ULTRA_LIST_CAP + 1 {
                        out.push(more_counted(installed - ULTRA_LIST_CAP, "more installed package", "more installed packages"));
                    }
                    if seen <= ULTRA_LIST_CAP {
                        out.push(format!("{} {}", r.name, r.version));
                    }
                }
                code if COUNTED_STATES.contains(&code) => {}
                _ => out.push(format!("{} {} ({})", r.name, r.version, r.code)),
            }
        }
        out
    }

    /// The facts are the rows: state, name, version, architecture and description. Read
    /// from the listing or from its Normal layout.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let rows = if cleaned.first().is_some_and(|l| l == LEGEND[0]) {
            parse_table(&cleaned)?.rows
        } else if cleaned.first().is_some_and(|l| l == NORMAL_HEADER) {
            cleaned[1..].iter().map(|l| parse_row(l)).collect::<Option<Vec<_>>>()?
        } else {
            return None;
        };
        Some(rows.iter().map(|r| format!("row|{}|{}|{}|{}|{}", r.code, r.name, r.version, r.arch, r.desc)).collect())
    }
}

/// A row from its cells: the state code (up to three characters, no blanks), then name,
/// version, architecture, and the description, which is the rest of the line (empty for a
/// package with an empty description, as dpkg prints one).
fn parse_row(line: &str) -> Option<Row> {
    let (cells, desc) = split_fields_allow_empty(line, 4)?;
    let code = cells[0];
    if code.is_empty() || code.len() > 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(Row {
        code: code.to_string(),
        name: cells[1].to_string(),
        version: cells[2].to_string(),
        arch: cells[3].to_string(),
        desc: desc.to_string(),
    })
}

/// The dashed line's widths of the name, version, architecture and description columns.
fn widths(rows: &[Row]) -> [usize; 4] {
    let widest = |f: fn(&Row) -> &str, header: &str, min: usize| {
        rows.iter().map(|r| f(r).chars().count()).chain([header.len()]).max().unwrap_or(0).max(min)
    };
    [
        widest(|r| &r.name, HEADER[1], MIN_WIDTHS[0]),
        widest(|r| &r.version, HEADER[2], MIN_WIDTHS[1]),
        widest(|r| &r.arch, HEADER[3], MIN_WIDTHS[2]),
        widest(|r| &r.desc, HEADER[4], MIN_WIDTHS[3]),
    ]
}

/// The row as dpkg prints it for these widths: the state code in three characters, then the
/// name, version and architecture padded, the description last.
fn row_line(r: &Row, w: &[usize; 4]) -> String {
    let cells = [r.code.clone(), r.name.clone(), r.version.clone(), r.arch.clone(), r.desc.clone()];
    pad_row(&cells, &[3, w[0], w[1], w[2]])
}

/// The whole listing from its rows, or `None` when the lines are not exactly dpkg's: the legend,
/// the header and the dashed line for the rows' widths, and every row rebuilt from its cells.
/// A listing without rows (no package matched) is not this layout.
fn parse_table(lines: &[String]) -> Option<Listing> {
    if lines.len() < 6 || lines[..3].iter().zip(LEGEND).any(|(l, want)| l != want) {
        return None;
    }
    let rows: Vec<Row> = lines[5..].iter().map(|l| parse_row(l)).collect::<Option<_>>()?;
    let w = widths(&rows);
    let header = pad_row(&HEADER.map(String::from), &[3, w[0], w[1], w[2]]);
    let dashes = format!("+++-{}-{}-{}-{}", "=".repeat(w[0]), "=".repeat(w[1]), "=".repeat(w[2]), "=".repeat(w[3]));
    if lines[3] != header || lines[4] != dashes {
        return None;
    }
    // Trailing blanks aside: the padding of an empty description ends the line (the input is cleaned of them).
    if rows.iter().zip(&lines[5..]).any(|(r, l)| row_line(r, &w).trim_end() != l.trim_end()) {
        return None;
    }
    Some(Listing { rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::v;

    const SAMPLE: &[&str] = &[
        "Desired=Unknown/Install/Remove/Purge/Hold",
        "| Status=Not/Inst/Conf-files/Unpacked/halF-conf/Half-inst/trig-aWait/Trig-pend",
        "|/ Err?=(none)/Reinst-required (Status,Err: uppercase=bad)",
        "||/ Name           Version      Architecture Description",
        "+++-==============-============-============-=================================",
        "un  libssl-doc     <none>       <none>       (no description available)",
    ];

    #[test]
    fn the_listing_is_read_and_its_normal_layout_drops_the_legend_and_the_dashes() {
        let m = parse_table(&v(SAMPLE)).expect("a dpkg listing");
        assert_eq!(Dpkg.normal(&m), v(&[NORMAL_HEADER, "un libssl-doc <none> <none> (no description available)"]));
    }

    #[test]
    fn ultra_counts_the_states_and_lists_the_installed_and_the_problem_packages() {
        let m = Listing {
            rows: vec![
                Row { code: "ii".into(), name: "a".into(), version: "1".into(), arch: "amd64".into(), desc: "x".into() },
                Row { code: "un".into(), name: "b".into(), version: "<none>".into(), arch: "<none>".into(), desc: "y".into() },
                Row { code: "iU".into(), name: "c".into(), version: "2".into(), arch: "amd64".into(), desc: "z".into() },
            ],
        };
        assert_eq!(Dpkg.ultra(&m), v(&["3 packages | ii 1, un 1, iU 1", "a 1", "c 2 (iU)"]));
    }

    #[test]
    fn ultra_caps_the_installed_packages_at_forty_and_never_caps_a_problem_package() {
        let row = |code: &str, name: String| Row { code: code.into(), name, version: "1".into(), arch: "amd64".into(), desc: "x".into() };
        let mut rows: Vec<Row> = (1..=42).map(|i| row("ii", format!("p{i:02}"))).collect();
        rows.push(row("iU", "z".into()));
        let out = Dpkg.ultra(&Listing { rows });
        assert_eq!(out[0], "43 packages | ii 42, iU 1");
        assert_eq!(out[40], "p40 1", "the fortieth installed package is the last listed");
        assert_eq!(out[41], "+2 more installed packages", "the marker is where the cut falls");
        assert_eq!(out[42], "z 1 (iU)", "a problem package after the cut is still listed");
        assert_eq!(out.len(), 43);
    }

    #[test]
    fn a_row_with_fewer_cells_or_no_rows_is_not_this_layout() {
        let short = v(&[SAMPLE[0], SAMPLE[1], SAMPLE[2], SAMPLE[3], SAMPLE[4], "un  libssl-doc"]);
        assert!(parse_table(&short).is_none());
        assert!(parse_table(&v(&SAMPLE[..5])).is_none(), "a header without rows");
    }

    #[test]
    fn a_dashed_line_that_does_not_match_the_cells_is_not_this_layout() {
        let mut lines = v(SAMPLE);
        lines[4] = "+++-==============-============-============-============================".to_string();
        assert!(parse_table(&lines).is_none());
    }

    #[test]
    fn matches_dpkg_list_only() {
        assert!(Dpkg.matches("dpkg -l 'libssl*'"));
        assert!(Dpkg.matches("dpkg-query -l zlib1g"));
        assert!(Dpkg.matches("/usr/bin/dpkg --list"));
        assert!(!Dpkg.matches("dpkg -s zlib1g"));
        assert!(!Dpkg.matches("dpkg -L zlib1g"));
    }

}
