//! `du` and `df` (`docs/command-formats.md` section 2.4).
//!
//! `du` prints `size<TAB>path` (`du -h`: a size with a unit). `df` prints a table:
//! `Filesystem Size Used Avail Use% Mounted on`. A line of another shape is not
//! understood: `None`.
//!
//! Normal: `du` as `size path` (the tab becomes one space, every entry kept, order
//! kept). `df` (rewrite.md entry 10): every row and the header, the leading cells
//! joined by one space, the last cell (`Mounted on`, which may hold spaces) copied
//! byte for byte. The columns are the header's names: a name is a word, except
//! `Mounted on`, which is one name. A row with fewer cells than the header is not
//! this layout: the generic pass.
//!
//! Ultra: `du`: `N entries`, then the 15 largest as `size path`. `df` where the
//! header has `Mounted on` and six cells of size and percent kinds (`df -h`, `-i`,
//! `-P`): `N filesystems`, then the 15 largest by size as `mount size used use%`.
//! Any other `df` table: the generic Ultra it had before (`generic::render`), which
//! Normal bounds.

use super::columns::counted;
use super::paths::{base_name};
use crate::rewrite::columns::{decimal, split_fields};
use crate::rewrite::{Facts, Level, Rewriter};
use crate::strategies::normal;

const ULTRA_ROWS: usize = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// `(size, path)` per line, and the lines as printed.
    Du { lines: Vec<String>, rows: Vec<(String, String)> },
    /// The Normal lines of a `df` table, the lines as printed, and for a table with the summary
    /// columns (`layout`) its rows as `(size, label size [used] percent)`.
    Df { normal: Vec<String>, lines: Vec<String>, rows: Option<Vec<(String, String)>> },
}

pub struct DuDf;

/// `12K`, `1.2M`, `19G`, or a plain byte count, in bytes.
fn bytes_of(size: &str) -> Option<f64> {
    let (number, unit) = match size.chars().last() {
        Some(c) if c.is_ascii_alphabetic() => (&size[..size.len() - 1], Some(c)),
        _ => (size, None),
    };
    let value = decimal(number)?;
    let scale = match unit {
        None => 1.0,
        Some('K') => 1024.0,
        Some('M') => 1024.0 * 1024.0,
        Some('G') => 1024.0_f64.powi(3),
        Some('T') => 1024.0_f64.powi(4),
        Some('P') => 1024.0_f64.powi(5),
        _ => return None,
    };
    Some(value * scale)
}

fn is_size(s: &str) -> bool {
    bytes_of(s).is_some()
}

/// The column names of a `df` header: its words, with `Mounted on` as one name.
fn header_names(header: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = header.split_whitespace().peekable();
    while let Some(w) = words.next() {
        if w == "Mounted" && words.peek() == Some(&"on") {
            words.next();
            out.push("Mounted on".to_string());
        } else {
            out.push(w.to_string());
        }
    }
    out
}

/// The columns the summary reads, by name (T-300 #8): the label (`Mounted on`, or `Filesystem`
/// for `--output`), the size (`Size`, `1K-blocks` or `Inodes`), the used count (`Used`/`IUsed`,
/// optional), and the percent (`Use%`/`IUse%`). `None` when the table has no such columns.
struct Layout {
    label: usize,
    size: usize,
    used: Option<usize>,
    pct: usize,
}

fn layout(names: &[String]) -> Option<Layout> {
    let find = |set: &[&str]| names.iter().position(|n| set.contains(&n.as_str()));
    Some(Layout {
        label: find(&["Mounted on"]).or_else(|| find(&["Filesystem"]))?,
        size: find(&["Size", "1K-blocks", "1024-blocks", "Inodes"])?,
        used: find(&["Used", "IUsed"]),
        pct: find(&["Use%", "IUse%", "Capacity"])?,
    })
}

/// One summary row per line: `label size [used] percent`, with the size kept for the ranking.
/// A row whose size, used or percent cell is not that kind is not the table: `None`. A percent
/// cell may be `-` (a file system with no inode limit, `df -i`).
fn summary_rows(lines: &[String], columns: usize, lay: &Layout) -> Option<Vec<(String, String)>> {
    let mut rows = Vec::with_capacity(lines.len());
    for l in lines {
        let (fields, last) = split_fields(l, columns - 1)?;
        let cell = |i: usize| if i == columns - 1 { last } else { fields[i] };
        let size = cell(lay.size);
        let pct = cell(lay.pct);
        if bytes_of(size).is_none() || !(pct.ends_with('%') || pct == "-") {
            return None;
        }
        let mut parts = vec![cell(lay.label), size];
        if let Some(u) = lay.used {
            bytes_of(cell(u))?;
            parts.push(cell(u));
        }
        parts.push(pct);
        rows.push((size.to_string(), parts.join(" ")));
    }
    Some(rows)
}

impl Rewriter for DuDf {
    type Model = Output;

    fn name(&self) -> &'static str {
        "du_df"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => {
                let base = base_name(w);
                base == "du" || base == "df"
            }
            None => false,
        }
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Output> {
        let is_du = cmd.split_whitespace().find(|w| !w.contains('=')).is_some_and(|w| w.ends_with("du"));
        if is_du {
            let mut rows = Vec::with_capacity(lines.len());
            for l in lines {
                let (size, path) = l.split_once('\t')?;
                if !is_size(size) || path.is_empty() {
                    return None;
                }
                rows.push((size.to_string(), path.to_string()));
            }
            Some(Output::Du { lines: lines.to_vec(), rows })
        } else {
            let header = lines.first()?;
            if !header.starts_with("Filesystem") {
                return None;
            }
            let names = header_names(header);
            let columns = names.len();
            if columns < 2 {
                return None;
            }
            // Every line, the header included, splits into `columns - 1` leading cells
            // and the last cell; a line that does not is not this layout.
            let mut normal = Vec::with_capacity(lines.len());
            for l in lines {
                let (fields, last) = split_fields(l, columns - 1)?;
                normal.push(format!("{} {last}", fields.join(" ")));
            }
            // The summary rows: where the header has the summary columns (`df -h`, `-i`, `-T`,
            // `--output`); any other table has the generic Ultra.
            let rows = layout(&names).and_then(|lay| summary_rows(&lines[1..], columns, &lay));
            Some(Output::Df { normal, lines: lines.to_vec(), rows })
        }
    }

    fn normal(&self, o: &Output) -> Vec<String> {
        match o {
            Output::Du { rows, .. } => rows.iter().map(|(s, p)| format!("{s} {p}")).collect(),
            Output::Df { normal, .. } => normal.clone(),
        }
    }

    fn ultra(&self, o: &Output) -> Vec<String> {
        match o {
            Output::Du { rows, .. } => {
                let mut ranked: Vec<&(String, String)> = rows.iter().collect();
                ranked.sort_by(|a, b| {
                    bytes_of(&b.0).unwrap_or(0.0).partial_cmp(&bytes_of(&a.0).unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal)
                });
                let mut out = vec![counted(rows.len(), "entry", "entries")];
                out.extend(ranked.iter().take(ULTRA_ROWS).map(|(s, p)| format!("{s} {p}")));
                out
            }
            Output::Df { rows: None, lines, .. } => crate::rewrite::generic::render(lines, Level::Ultra),
            Output::Df { rows: Some(rows), .. } => {
                let mut ranked: Vec<&(String, String)> = rows.iter().collect();
                ranked.sort_by(|a, b| {
                    bytes_of(&b.0).unwrap_or(0.0).partial_cmp(&bytes_of(&a.0).unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal)
                });
                let mut out = vec![counted(rows.len(), "filesystem", "filesystems")];
                out.extend(ranked.iter().take(ULTRA_ROWS).map(|r| r.1.clone()));
                out
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        // Normal's `size path` lines and the raw `size<TAB>path` read the same.
        let first_is_df = cleaned.first().is_some_and(|l| l.starts_with("Filesystem"));
        let mut f = Facts::new();
        if first_is_df {
            // A df line's facts are its words in order: the layout only changes the
            // spaces between them, and the last cell keeps its own words.
            for (i, l) in cleaned.iter().enumerate() {
                let words: Vec<&str> = l.split_whitespace().collect();
                f.insert(format!("df|{i}|{}", words.join("\u{1f}")));
            }
        } else {
            for l in &cleaned {
                // The tab first: a raw path may hold a space, the size never does.
                let (size, path) = l.split_once('\t').or_else(|| l.split_once(' '))?;
                if !is_size(size) {
                    return None;
                }
                f.insert(format!("du|{size}|{path}"));
            }
        }
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    #[test]
    fn a_header_only_df_table_is_its_header_in_normal_and_no_filesystem_in_ultra() {
        // T-301 #7: `df` prints the header alone when there is no filesystem to list.
        let raw = v(&["Filesystem      Size  Used Avail Use% Mounted on"]);
        let m = DuDf.parse("df -h", &raw).expect("a header is a df table");
        assert_eq!(DuDf.normal(&m), v(&["Filesystem Size Used Avail Use% Mounted on"]));
        assert_eq!(DuDf.ultra(&m), v(&["0 filesystems"]));
    }

    #[test]
    fn du_keeps_every_entry_in_order_with_one_space() {
        let raw = v(&["4.0K\t./src", "1.2M\t./target/debug", "12K\t./docs"]);
        let o = DuDf.parse("du -h", &raw).unwrap();
        assert_eq!(DuDf.normal(&o), v(&["4.0K ./src", "1.2M ./target/debug", "12K ./docs"]));
        assert_eq!(DuDf.ultra(&o), v(&["3 entries", "1.2M ./target/debug", "12K ./docs", "4.0K ./src"]));
    }

    #[test]
    fn df_is_the_column_rule_and_the_ultra_ranks_by_size() {
        let raw = v(&[
            "Filesystem      Size  Used Avail Use% Mounted on",
            "/dev/sda1       100G   40G   60G  40% /",
            "tmpfs           2.0G  1.0M  2.0G   1% /dev/shm",
        ]);
        let o = DuDf.parse("df -h", &raw).unwrap();
        assert_eq!(DuDf.normal(&o)[1], "/dev/sda1 100G 40G 60G 40% /");
        assert_eq!(DuDf.ultra(&o), v(&["2 filesystems", "/ 100G 40G 40%", "/dev/shm 2.0G 1.0M 1%"]));
    }

    #[test]
    fn a_line_of_another_shape_is_not_parsed() {
        assert!(DuDf.parse("du -h", &v(&["just text"])).is_none());
        assert!(DuDf.parse("df -h", &v(&["hello"])).is_none());
    }

    #[test]
    fn matches_du_and_df_only() {
        assert!(DuDf.matches("du -sh *"));
        assert!(DuDf.matches("df -h"));
        assert!(!DuDf.matches("dust"));
        assert!(for_command("du -h").unwrap().render("du -h", &v(&["1K\tx"]), Level::Ultra).is_some());
    }
}
