//! Losslessness of the TAB layout of docker and kubectl tables (T-285, rewrite.md
//! entry 11, option B).
//!
//! Normal puts one TAB between the cells of a table, cut at the header's positions. The
//! positions are not written out, so `restore` recomputes them from the cells: a column
//! starts `max(min_width, widest cell + 3)` after the one before (docker's tabwriter:
//! minwidth 10, padding 3; kubectl: no minimum, padding 3). The proof is
//! `restore(Normal) == the input` with trailing spaces removed, for every table the
//! layout applies to. A table whose input already has a TAB is kept as it is (K1), so
//! its Normal is the input itself. Checked on the case table (`dockertab_*` rows), on the
//! real `docker ps`, `docker ps -a`, `docker images` and `docker ps --no-trunc` of this
//! machine (skipped where docker cannot be run). The positions are display columns (a CJK
//! character takes two), as docker aligns by display width (T-301 #10).

use squeez::rewrite::columns::row_width;
use squeez::rewrite::{render_command, Level};
use squeez::strategies::normal::clean_lines;

/// The inverse of the layout: cells split on TAB, each placed at its recomputed position,
/// every row's last cell after the padding. Lines without a TAB come back as they are.
fn restore(normal: &[String], min_width: usize) -> Vec<String> {
    if !normal.iter().any(|l| l.contains('\t')) {
        return normal.to_vec();
    }
    let rows: Vec<Vec<&str>> = normal.iter().map(|l| l.split('\t').collect()).collect();
    let columns = rows[0].len();
    assert!(rows.iter().all(|r| r.len() == columns), "every row has the header's TAB count");
    let mut widths = vec![0usize; columns];
    for row in &rows {
        for (i, cell) in row[..columns - 1].iter().enumerate() {
            // Display columns: docker aligns by display width (T-301 #10).
            widths[i] = widths[i].max(row_width(cell));
        }
    }
    let mut at = vec![0usize];
    for w in &widths[..columns - 1] {
        at.push(at.last().unwrap() + (w + 3).max(min_width));
    }
    rows.iter()
        .map(|cells| {
            let mut line = String::new();
            for (cell, pos) in cells.iter().zip(&at) {
                while row_width(&line) < *pos {
                    line.push(' ');
                }
                line.push_str(cell);
            }
            line
        })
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

/// The minimum column width of the family that prints the command's table.
fn min_width_of(cmd: &str) -> usize {
    if cmd.starts_with("kubectl") {
        0
    } else {
        10
    }
}

#[test]
fn every_dockertab_row_round_trips() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/testcase.csv")).unwrap();
    let mut applied = 0;
    let mut checked = 0;
    for row in csv_rows(&text).iter().skip(1).filter(|r| r.len() == 6 && r[0].starts_with("dockertab_")) {
        let (name, cmd, original) = (&row[0], &row[1], &row[3]);
        let lines: Vec<String> = original.lines().map(str::to_string).collect();
        let clean = clean_lines(&lines);
        let normal = render_command(cmd, &lines, Level::Normal).unwrap_or_else(|| clean.clone());
        checked += 1;
        if lines.iter().any(|l| l.contains('\t')) {
            // K1: a TAB in the input keeps the table as it is.
            assert_eq!(normal, clean, "{name}: a table with a TAB in it is kept as it is");
            continue;
        }
        if normal.iter().any(|l| l.contains('\t')) {
            applied += 1;
        }
        assert_eq!(restore(&normal, min_width_of(cmd)), clean, "{name} via `{cmd}`: restore(Normal) differs");
    }
    assert!(checked >= 15, "the dockertab rows are in the table: {checked}");
    assert!(applied >= 8, "the tables the layout applies to are checked: {applied}");
}

#[test]
fn a_cut_that_does_not_fit_the_widths_keeps_the_table() {
    // K1: the second column starts at 7, but its first cell is 7 wide, so the widths
    // predict the second column at 10: the positions cannot be recomputed, so no layout.
    let lines: Vec<String> = ["AAAA   BBBB", "abcdefg hi"].iter().map(|s| s.to_string()).collect();
    assert_eq!(squeez::rewrite::columns::tab_layout(&lines, 0, 3), None);
}

#[test]
fn a_row_with_fewer_cells_than_the_header_keeps_the_table() {
    // K2: a row that ends before the last column has fewer cells than the header.
    let lines: Vec<String> = ["NAME      STATUS", "api", "grafana   CrashLoopBackOff"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(squeez::rewrite::columns::tab_layout(&lines, 0, 3), None);
}

#[test]
fn a_tab_in_a_cell_keeps_the_table() {
    // K1: a TAB in a cell would be read as a boundary: the table is kept as it is.
    let lines: Vec<String> = ["NAME      STATUS", "a\tb       Up"].iter().map(|s| s.to_string()).collect();
    assert_eq!(squeez::rewrite::columns::tab_layout(&lines, 0, 3), None);
}

#[test]
fn the_real_docker_tables_of_this_machine_round_trip() {
    // K3: the real tables. Skipped where docker cannot be run.
    let commands: &[&[&str]] = &[&["ps"], &["ps", "-a"], &["images"], &["ps", "--no-trunc"]];
    let mut checked = 0;
    for args in commands {
        let Ok(out) = std::process::Command::new("docker").args(*args).output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
        if raw.len() < 2 {
            continue;
        }
        let cmd = format!("docker {}", args.join(" "));
        let clean = clean_lines(&raw);
        let normal = render_command(&cmd, &raw, Level::Normal).unwrap();
        assert_eq!(restore(&normal, 10), clean, "a real `{cmd}`: {} lines", raw.len());
        checked += 1;
    }
    if checked == 0 {
        eprintln!("docker is not available: the real tables were not checked");
    }
}
