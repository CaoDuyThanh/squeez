//! `pip list`, `pip3 list`, `python -m pip list`, `uv pip list` (rewrite.md entry 7,
//! T-281).
//!
//! The table: a header (`Package Version`, then the columns of `-v`, `--outdated`
//! and the editable location), a dashes line that underlines each column, and one
//! row per package. Every cell is padded to the widest cell of its column and one
//! space separates the columns; the last cell printed on a row is not padded.
//!
//! Normal: every cell joined by one space, the last cell byte for byte. The dashes
//! line is dropped only when the rows imply it exactly (each column as wide as its
//! widest cell, one space between columns); otherwise it stays as printed. Lines
//! before the header (`WARNING: ...`) pass through. A table is read at the dashes
//! line's columns and then rebuilt from its cells and widths: when any line does not
//! rebuild byte for byte, the whole output is `None` and the generic renderer runs.
//!
//! Ultra: the generic head and tail of the Normal lines.
//!
//! `pip freeze` and `--format=json|freeze` are not this layout: not matched.

use crate::rewrite::{generic, Facts, Level, Rewriter};
use super::paths::{base_name};
use super::columns::pad_row;

pub struct PipList;

/// The parsed table. `lead` is what precedes the header; `rows` and `header` hold
/// the cells as printed; `widths` is the widest cell of each column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub lead: Vec<String>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub widths: Vec<usize>,
    pub dashes: String,
}

impl Listing {
    /// The dashes line pip prints for these widths.
    fn expected_dashes(&self) -> String {
        self.widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join(" ")
    }

    /// The dashes line goes only when the rows imply it exactly.
    fn drops_dashes(&self) -> bool {
        !self.rows.is_empty() && self.dashes == self.expected_dashes()
    }
}

impl Rewriter for PipList {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "pip_list"
    }

    fn matches(&self, cmd: &str) -> bool {
        is_pip_list(cmd)
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Listing> {
        parse_table(lines)
    }

    fn normal(&self, m: &Listing) -> Vec<String> {
        let mut out = m.lead.clone();
        out.push(m.header.join(" "));
        if !m.drops_dashes() {
            out.push(m.dashes.clone());
        }
        out.extend(m.rows.iter().map(|r| r.join(" ")));
        out
    }

    fn ultra(&self, m: &Listing) -> Vec<String> {
        generic::render(&self.normal(m), Level::Ultra)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        if !cleaned.iter().any(|l| is_header_line(l)) {
            return None;
        }
        // Every line but the dashes line: its words, the padding gone. The dashes
        // line carries the widths only, so it is not a fact.
        Some(cleaned.iter().filter(|l| !is_dashes(l)).map(|l| collapse(l)).collect())
    }
}

/// `pip list` (`pip`, `pip3`, `python -m pip`, `uv pip`) in the columns format.
fn is_pip_list(cmd: &str) -> bool {
    let mut words: Vec<&str> = cmd.split_whitespace().collect();
    // Leading `NAME=value` assignments are not part of the command.
    while words.first().is_some_and(|w| w.contains('=') && !w.starts_with('-')) {
        words.remove(0);
    }
    let base = |w: &str| base_name(w).to_string();
    let rest: &[&str] = match words.as_slice() {
        [p, l, rest @ ..] if matches!(base(p).as_str(), "pip" | "pip3") && *l == "list" => rest,
        [p, m, pm, l, rest @ ..]
            if base(p).starts_with("python") && *m == "-m" && *pm == "pip" && *l == "list" =>
        {
            rest
        }
        [u, p, l, rest @ ..] if *u == "uv" && *p == "pip" && *l == "list" => rest,
        _ => return false,
    };
    // Only the columns format is this layout: `--format=json` and `--format freeze` are not.
    !rest.iter().enumerate().any(|(i, w)| match w.strip_prefix("--format") {
        Some(v) if v.starts_with('=') => &v[1..] != "columns",
        Some("") => rest.get(i + 1) != Some(&"columns"),
        _ => false,
    })
}

/// The header: `Package` then `Version`, as the first two words of the line.
fn is_header_line(line: &str) -> bool {
    let mut words = line.split_whitespace();
    line.starts_with("Package ") && words.next() == Some("Package") && words.next() == Some("Version")
}

/// The dashes line: dashes and spaces, with at least one dash.
fn is_dashes(line: &str) -> bool {
    line.contains('-') && line.chars().all(|c| c == '-' || c == ' ')
}

/// The first byte of each run of dashes: the start of each column.
fn dash_starts(line: &str) -> Vec<usize> {
    let b = line.as_bytes();
    let mut starts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'-' {
            starts.push(i);
            while i < b.len() && b[i] == b'-' {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    starts
}

/// The cells of a line at the given column starts. A cell runs to the next start;
/// the last runs to the end of the line. Trailing cells the line does not reach are
/// absent (pip prints no cell after the last one it has). An empty cell before the
/// last one is `None`: Normal joins cells by one space, and an empty cell would show
/// as a double space, which is not this layout.
fn split_at(line: &str, starts: &[usize]) -> Option<Vec<String>> {
    let mut cells = Vec::with_capacity(starts.len());
    for (i, &from) in starts.iter().enumerate() {
        if line.len() <= from {
            break;
        }
        let to = starts.get(i + 1).copied().unwrap_or(line.len()).min(line.len());
        let cell = line.get(from..to)?.trim();
        if cell.is_empty() {
            return None;
        }
        cells.push(cell.to_string());
    }
    (!cells.is_empty()).then_some(cells)
}


/// Words separated by one space.
fn collapse(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The column names pip prints. Normal joins the header cells by one space, so a
/// name must be known to tell where it ends (`Editable project location`).
const COLUMNS: &[&str] = &["Package", "Version", "Editable project location", "Location", "Installer", "Latest", "Type"];

/// A row splits back into its cells: no value before the last cell holds a space, and
/// a row with fewer cells than the header has an unspaced last cell (its count is
/// then the number of words).
fn row_splits_back(cells: &[String], columns: usize) -> bool {
    let k = cells.len();
    let inner_ok = cells[..k - 1].iter().all(|c| !c.contains(' '));
    let last_ok = k == columns || !cells[k - 1].contains(' ');
    inner_ok && last_ok
}

fn parse_table(lines: &[String]) -> Option<Listing> {
    let at = lines.iter().position(|l| is_header_line(l))?;
    // The rows are read at the columns of the dashes line; without it there is no
    // table to rebuild, so the output is not this layout.
    let dashes = lines.get(at + 1).filter(|l| is_dashes(l))?.clone();
    let starts = dash_starts(&dashes);
    if starts.len() < 2 {
        return None;
    }
    let header = split_at(&lines[at], &starts)?;
    if header.len() != starts.len() || !header.iter().all(|h| COLUMNS.contains(&h.as_str())) {
        return None;
    }
    let body = &lines[at + 2..];
    let rows = body.iter().map(|l| split_at(l, &starts)).collect::<Option<Vec<_>>>()?;
    if !rows.iter().all(|r| row_splits_back(r, starts.len())) {
        return None;
    }

    let mut widths = vec![0usize; starts.len()];
    for cells in std::iter::once(&header).chain(rows.iter()) {
        for (i, c) in cells.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let table = Listing { lead: lines[..at].to_vec(), header, rows, widths, dashes };

    // The proof: every line rebuilds byte for byte from its cells and the widths.
    let header_ok = pad_row(&table.header, &table.widths) == lines[at];
    let rows_ok = table.rows.iter().zip(body).all(|(c, l)| pad_row(c, &table.widths) == *l);
    (header_ok && rows_ok).then_some(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn an_empty_pip_list_is_not_a_table_so_the_family_leaves_it_alone() {
        // T-301 #7: `pip list` prints nothing when no package is installed; no table, no summary.
        assert!(PipList.parse("pip list", &[]).is_none());
        assert!(PipList.matches("pip list"));
    }

    #[test]
    fn padding_is_collapsed_and_an_implied_dashes_line_goes() {
        // Widths 16 and 7 come from these rows, and the dashes line is exactly those
        // widths: it is implied, so it goes.
        let raw = v(&[
            "Package          Version",
            "---------------- -------",
            "aiohappyeyeballs 2.4.4",
            "absl-py          2.1.0",
        ]);
        let out = PipList.normal(&PipList.parse("pip list", &raw).unwrap());
        assert_eq!(out, v(&["Package Version", "aiohappyeyeballs 2.4.4", "absl-py 2.1.0"]));
    }

    #[test]
    fn the_dashes_line_goes_when_the_rows_imply_it_and_not_otherwise() {
        let implied = v(&["Package Version", "------- -------", "six     1.16.0", "a       2.0"]);
        let out = PipList.normal(&PipList.parse("uv pip list", &implied).unwrap());
        assert_eq!(out, v(&["Package Version", "six 1.16.0", "a 2.0"]));

        // The same rows with a dashes line one column too wide: not what pip prints.
        let wrong = v(&["Package Version", "------- --------", "six     1.16.0", "a       2.0"]);
        let out = PipList.normal(&PipList.parse("uv pip list", &wrong).unwrap());
        assert_eq!(out[1], "------- --------");
    }

    #[test]
    fn a_row_that_does_not_rebuild_makes_the_table_none() {
        // Two spaces inside the first cell: the rows would not rebuild exactly.
        let raw = v(&["Package Version", "------- -------", "a  b     1.0"]);
        assert!(PipList.parse("pip list", &raw).is_none());
    }

    #[test]
    fn the_matched_commands_are_the_list_in_the_columns_format_only() {
        assert!(is_pip_list("pip list"));
        assert!(is_pip_list("/home/u/.local/bin/pip3 list --outdated"));
        assert!(is_pip_list("python3 -m pip list -v"));
        assert!(is_pip_list("uv pip list --python x"));
        assert!(is_pip_list("PIP_QUIET=1 pip list --format=columns"));
        assert!(!is_pip_list("pip freeze"));
        assert!(!is_pip_list("pip list --format=freeze"));
        assert!(!is_pip_list("pip list --format json"));
        assert!(!is_pip_list("pip install six"));
    }

    #[test]
    fn a_header_only_table_keeps_its_dashes_line() {
        // Pip prints no header for zero packages; a header with a dashes line and no
        // rows keeps the line as printed (the rule needs rows to imply it).
        let raw = v(&["Package Version", "------- -------"]);
        assert_eq!(PipList.normal(&PipList.parse("pip list", &raw).unwrap()), raw);
    }

    #[test]
    fn an_empty_middle_cell_is_not_this_layout() {
        // `plain` has no editable path but has a location: the middle cell is empty.
        let raw = v(&[
            "Package Version Editable project location Location",
            "------- ------- ----------------------------- --------",
            "ed      1.0     /p/a b                        /x",
            "plain   1.0                                   /x",
        ]);
        assert!(PipList.parse("pip list -v", &raw).is_none());
    }

    #[test]
    fn empty_output_is_not_a_table() {
        // `pip list` with no packages prints nothing: no header, so no table, and the
        // generic renderer keeps the empty output.
        assert!(PipList.parse("pip list", &[]).is_none());
        assert!(PipList.facts(&[]).is_none());
    }
}
