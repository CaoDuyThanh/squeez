//! Losslessness of the `pip list` layout (`rewrite.md` entry 7, T-281).
//!
//! Normal joins each row's cells by one space and drops the dashes line when the
//! rows imply it exactly (each column as wide as its widest cell, one space between
//! columns). `restore` undoes that without the rewriter: it splits each row into its
//! cells, rebuilds the padding from the widths, and puts the dashes line back where
//! the rows imply it. The proof is `restore(Normal) == the input` (after the shared
//! clean), on every `pip_*` row of `tests/testcase.csv`, on the entry's sample, and on
//! a real `pip list` of this machine.

use squeez::rewrite::{render_command, Level};
use squeez::strategies::normal::clean_lines;

/// The column names pip prints. Normal joins the header cells by one space, so the
/// undo finds each name from this list.
const COLUMNS: &[&str] = &[
    "Editable project location",
    "Package",
    "Version",
    "Location",
    "Installer",
    "Latest",
    "Type",
];

fn is_dashes(line: &str) -> bool {
    line.contains('-') && line.chars().all(|c| c == '-' || c == ' ')
}

/// The Normal header: `Package Version`, one space between the names.
fn is_header(line: &str) -> bool {
    line.starts_with("Package Version")
}

/// Words separated by one space.
fn collapse(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The header's names, read from the known list, longest name first.
fn header_names(line: &str) -> Vec<&'static str> {
    let mut names = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let name = COLUMNS
            .iter()
            .copied()
            .filter(|n| rest == *n || (rest.starts_with(*n) && rest[n.len()..].starts_with(' ')))
            .max_by_key(|n| n.len())
            .unwrap_or_else(|| panic!("not a known pip column in {line:?}"));
        names.push(name);
        rest = rest[name.len()..].trim_start_matches(' ');
    }
    names
}

/// A Normal row's cells: its words, but the last cell takes the rest when there are
/// more words than columns (a path with spaces in the last column).
fn cells_of(line: &str, columns: usize) -> Vec<String> {
    let words: Vec<&str> = line.split(' ').collect();
    if words.len() <= columns {
        return words.iter().map(|w| w.to_string()).collect();
    }
    let mut cells: Vec<String> = words[..columns - 1].iter().map(|w| w.to_string()).collect();
    cells.push(words[columns - 1..].join(" "));
    cells
}

/// The line pip prints for these cells: every cell but the last padded to its column's
/// width and followed by one space; the last cell as it is.
fn pad(cells: &[String], widths: &[usize]) -> String {
    let last = cells.len() - 1;
    let mut out = String::new();
    for (i, c) in cells.iter().enumerate() {
        if i < last {
            out.push_str(&format!("{c:<w$} ", w = widths[i]));
        } else {
            out.push_str(c);
        }
    }
    out
}

/// The inverse of the Normal layout. Lines before the header pass through.
pub fn restore(normal: &[String]) -> Vec<String> {
    let Some(at) = normal.iter().position(|l| is_header(l)) else {
        return normal.to_vec();
    };
    let names = header_names(&normal[at]);
    let columns = names.len();
    let body = &normal[at + 1..];
    let (kept_dashes, rows) = match body.first() {
        Some(l) if is_dashes(l) => (Some(l.clone()), &body[1..]),
        _ => (None, body),
    };
    let rows: Vec<Vec<String>> = rows.iter().map(|l| cells_of(l, columns)).collect();
    let header: Vec<String> = names.iter().map(|s| s.to_string()).collect();

    let mut widths = vec![0usize; columns];
    for cells in std::iter::once(&header).chain(rows.iter()) {
        for (i, c) in cells.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let mut out: Vec<String> = normal[..at].to_vec();
    out.push(pad(&header, &widths));
    match kept_dashes {
        Some(d) => out.push(d),
        None if !rows.is_empty() => {
            out.push(widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join(" "))
        }
        None => {}
    }
    out.extend(rows.iter().map(|cells| pad(cells, &widths)));
    out
}

/// The dashes line pip would print for the raw table, from the raw text alone: the
/// columns are the runs of dashes, and each cell is the text in its column.
fn implied_dashes(raw: &[String]) -> Option<(usize, String, String)> {
    let at = raw.iter().position(|l| l.starts_with("Package") && l.contains("Version"))?;
    let actual = raw.get(at + 1).filter(|l| is_dashes(l))?.clone();
    let mut starts = Vec::new();
    let mut in_run = false;
    for (i, b) in actual.bytes().enumerate() {
        if b == b'-' && !in_run {
            starts.push(i);
        }
        in_run = b == b'-';
    }
    let cut = |line: &str| -> Vec<String> {
        starts
            .iter()
            .enumerate()
            .filter(|(_, &s)| line.len() > s)
            .map(|(i, &s)| {
                let end = starts.get(i + 1).copied().unwrap_or(line.len()).min(line.len());
                line[s..end].trim().to_string()
            })
            .collect()
    };
    let table: Vec<Vec<String>> = std::iter::once(cut(&raw[at]))
        .chain(raw[at + 2..].iter().map(|l| cut(l)))
        .collect();
    let mut widths = vec![0usize; starts.len()];
    for cells in &table {
        for (i, c) in cells.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let expected = widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join(" ");
    Some((at, actual, expected))
}

/// The case table's rows: (name, command, original), for the pip and uv rows.
fn pip_rows() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/testcase.csv")).unwrap();
    csv_rows(&text)
        .into_iter()
        .skip(1)
        .filter(|r| r.len() == 6 && (r[0].starts_with("pip_") || r[0].starts_with("pip")))
        .map(|r| (r[0].clone(), r[1].clone(), r[3].clone()))
        .collect()
}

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
fn every_pip_row_of_the_case_table_round_trips() {
    let rows = pip_rows();
    assert!(rows.len() >= 10, "the pip rows are in the table: {}", rows.len());
    let mut changed = 0;
    for (name, cmd, original) in rows {
        let lines: Vec<String> = original.lines().map(str::to_string).collect();
        let clean = clean_lines(&lines);
        let normal = render_command(&cmd, &lines, Level::Normal).unwrap_or_else(|| clean.clone());
        if normal == clean {
            continue; // verbatim: the family refused the output, so there is nothing to undo
        }
        changed += 1;
        assert_eq!(restore(&normal), clean, "{name} via `{cmd}`: restore(Normal) differs");
    }
    assert!(changed >= 6, "the rows the layout changes are checked: {changed}");
}

#[test]
fn the_dashes_line_goes_exactly_when_the_rows_imply_it() {
    // I1: the dashes line is dropped only when it is what pip prints for these rows.
    for (name, cmd, original) in pip_rows() {
        let raw: Vec<String> = original.lines().map(str::to_string).collect();
        let clean = clean_lines(&raw);
        let normal = render_command(&cmd, &raw, Level::Normal).unwrap_or_else(|| clean.clone());
        let Some((at, actual, expected)) = implied_dashes(&clean) else { continue };
        if normal == clean {
            continue; // not this layout: the family refused the output, nothing to judge
        }
        // Only a table the family accepted has its header collapsed.
        let accepted = normal.get(at).is_some_and(|h| *h == collapse(&clean[at]));
        if !accepted {
            continue;
        }
        let rows_follow = clean.len() > at + 2;
        let dropped = normal[at + 1] != actual;
        assert_eq!(
            dropped,
            rows_follow && actual == expected,
            "{name} via `{cmd}`: the dashes line {}",
            if dropped { "was dropped but the rows do not imply it" } else { "was kept but the rows imply it" }
        );
    }
}

#[test]
fn normal_is_the_input_with_the_dashes_removed_and_the_spaces_collapsed() {
    // I3: for every table the family accepted, Normal is the cleaned input with the
    // implied dashes line removed and each table line collapsed; lines before the
    // header pass through unchanged.
    for (name, cmd, original) in pip_rows() {
        let raw: Vec<String> = original.lines().map(str::to_string).collect();
        let clean = clean_lines(&raw);
        let Some((at, actual, expected)) = implied_dashes(&clean) else { continue };
        let Some(normal) = render_command(&cmd, &raw, Level::Normal) else { continue };
        if normal == clean {
            continue;
        }
        let mut want: Vec<String> = clean[..at].to_vec();
        want.push(collapse(&clean[at]));
        let rows_follow = clean.len() > at + 2;
        if actual != expected || !rows_follow {
            want.push(actual.clone());
        }
        want.extend(clean[at + 2..].iter().map(|l| collapse(l)));
        assert_eq!(normal, want, "{name} via `{cmd}`");
    }
}

#[test]
fn the_entry_sample_round_trips() {
    // The sample block of rewrite.md entry 7, byte for byte (the 8-line excerpt).
    let sample: Vec<String> = [
        "Package                       Version              Editable project location",
        "----------------------------- -------------------- ------------------------------------",
        "absl-py                       2.1.0",
        "actionlib                     1.14.0",
        "addict                        2.4.0",
        "aiobotocore                   2.21.1",
        "aiofiles                      22.1.0",
        "aiohappyeyeballs              2.4.4",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let normal = render_command("pip list", &sample, Level::Normal).unwrap();
    assert_eq!(restore(&normal), sample);
}

#[test]
fn a_real_pip_list_of_this_machine_round_trips() {
    // A real `pip list` (hundreds of rows on a typical machine). Skipped where pip is
    // not available to the test.
    let Ok(out) = std::process::Command::new("python3").args(["-m", "pip", "list"]).output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
    if raw.len() < 3 {
        return;
    }
    let clean = clean_lines(&raw);
    let normal = render_command("python3 -m pip list", &raw, Level::Normal).unwrap();
    assert_eq!(restore(&normal), clean, "a real pip list: {} lines", raw.len());
    let (at, actual, expected) = implied_dashes(&clean).expect("a real pip list has a dashes line");
    assert_eq!(actual, expected, "pip's own dashes line is what the rows imply");
    assert!(!normal.iter().any(|l| is_dashes(l)), "the implied dashes line is dropped");
    assert_eq!(normal[at], collapse(&clean[at]));
}
