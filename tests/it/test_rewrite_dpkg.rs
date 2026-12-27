//! `dpkg -l` and `dpkg-query -l` (rewrite.md entry 24, `docs/command-formats.md` section 2.4).
//!
//! The rows are `dpkg_*` in `tests/testcase.csv`: real listings of this machine, except the
//! three named `*_synthetic` (listed in `tests/testcase_synthetic.txt`). The whole listing of
//! this machine is read live (`dpkg -l`); the test is skipped where dpkg cannot be run.
//!
//! The undo (`restore`) is written here, apart from the family's code: it re-pads the Normal
//! cells to the widest cell of each column (never narrower than dpkg's minimum widths) and
//! restores the legend and the dashed line from those widths. Trailing blanks are not kept
//! (an empty description ends its row in padding), so lines are compared with them removed.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

const LEGEND: [&str; 3] = [
    "Desired=Unknown/Install/Remove/Purge/Hold",
    "| Status=Not/Inst/Conf-files/Unpacked/halF-conf/Half-inst/trig-aWait/Trig-pend",
    "|/ Err?=(none)/Reinst-required (Status,Err: uppercase=bad)",
];
/// dpkg's minimum widths of the name, version, architecture and description columns.
const MINIMA: [usize; 4] = [14, 12, 12, 33];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("dpkg -l has a family")
}

/// The widths of the four columns: the widest cell (the header's word included), never less
/// than the minimum.
fn widths(rows: &[Vec<String>]) -> [usize; 4] {
    let headers = ["Name", "Version", "Architecture", "Description"];
    let mut w = [0usize; 4];
    for (i, h) in headers.iter().enumerate() {
        w[i] = h.len().max(MINIMA[i]);
    }
    for row in rows {
        for i in 0..4 {
            w[i] = w[i].max(row[i + 1].chars().count());
        }
    }
    w
}

/// `cells` padded to `widths` (every cell but the last), one space after each padded cell.
fn pad(cells: &[String], widths: &[usize]) -> String {
    let mut out = String::new();
    for (i, c) in cells.iter().enumerate() {
        if i + 1 < cells.len() {
            out.push_str(&format!("{c:<w$} ", w = widths[i]));
        } else {
            out.push_str(c);
        }
    }
    out
}

/// The undo of the Normal layout: the legend, the header, the dashed line and every row, as
/// dpkg prints them. Rows are `[code, name, version, arch, description]` split from the Normal
/// text (the code is the first word, the description the rest after three words).
fn restore(normal: &[String]) -> Vec<String> {
    assert_eq!(normal[0], "# status name version architecture description", "the Normal header");
    let rows: Vec<Vec<String>> = normal[1..]
        .iter()
        .map(|l| {
            let mut cells = Vec::new();
            let mut rest = l.as_str();
            for _ in 0..4 {
                let (cell, tail) = rest.split_once(' ').unwrap_or((rest, ""));
                cells.push(cell.to_string());
                rest = tail;
            }
            cells.push(rest.to_string());
            cells
        })
        .collect();
    let w = widths(&rows);
    let mut out: Vec<String> = LEGEND.iter().map(|s| s.to_string()).collect();
    let header = ["||/", "Name", "Version", "Architecture", "Description"].map(String::from);
    out.push(pad(&header, &[3, w[0], w[1], w[2]]));
    out.push(format!("+++-{}-{}-{}-{}", "=".repeat(w[0]), "=".repeat(w[1]), "=".repeat(w[2]), "=".repeat(w[3])));
    for row in &rows {
        // The state code is padded to three characters (its flag column), as dpkg prints it.
        out.push(pad(row, &[3, w[0], w[1], w[2]]));
    }
    out
}

fn bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

fn trimmed(lines: &[String]) -> Vec<String> {
    lines.iter().map(|l| l.trim_end().to_string()).collect()
}

/// The raw lines of a row that is a dpkg listing (not the generic pass).
fn dpkg_rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("dpkg_"))
        .map(|c| (c.name, c.command, c.original.lines().map(String::from).collect()))
        .collect()
}

#[test]
fn every_dpkg_row_has_its_oracles_and_its_normal_undoes_to_the_original() {
    let mut checked = 0;
    for (name, cmd, raw) in dpkg_rows() {
        let f = family(&cmd);
        let normal = f.render(&cmd, &raw, Level::Normal).unwrap_or_else(|| raw.clone());
        if normal.first().map(String::as_str) != Some("# status name version architecture description") {
            // The rows that are not this layout (a row with fewer cells, a listing with no rows).
            assert_eq!(normal, raw, "{name}: not the layout, so the listing stays as it was");
            continue;
        }
        assert_normal_lossless(f, &cmd, &raw);
        assert_eq!(trimmed(&restore(&normal)), trimmed(&raw), "{name}: the undo gives the listing back");
        checked += 1;
    }
    assert!(checked >= 6, "the layout rows are checked: {checked}");
}

#[test]
fn the_entry_sample_is_the_entry_byte_for_byte_in_both_modes() {
    let sample = load().into_iter().find(|c| c.name == "dpkg_sample").expect("the entry's sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let f = family(&sample.command);
    let normal = f.render(&sample.command, &raw, Level::Normal).unwrap();
    assert_eq!(bytes(&normal), 695, "the entry's Normal");
    let ultra = f.render(&sample.command, &raw, Level::Ultra).unwrap();
    assert_eq!(bytes(&ultra), 212, "the entry's Ultra");
    assert_eq!(ultra[0], "9 packages | ii 5, un 4");
    assert_eq!(ultra[1], "libssl-dev:amd64 1.1.1f-1ubuntu2.24");
}

#[test]
fn ultra_keeps_the_counts_and_the_installed_packages_and_is_never_larger_than_normal() {
    for (name, cmd, raw) in dpkg_rows() {
        let f = family(&cmd);
        let normal = f.render(&cmd, &raw, Level::Normal).unwrap_or_else(|| raw.clone());
        let ultra = f.render(&cmd, &raw, Level::Ultra).unwrap_or_else(|| raw.clone());
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra {} > Normal {}", bytes(&ultra), bytes(&normal));
        if normal.first().map(String::as_str) != Some("# status name version architecture description") {
            continue;
        }
        // Every row is one package: the count, the states, and each installed name and version.
        let rows: Vec<Vec<&str>> = normal[1..].iter().map(|l| l.split(' ').collect()).collect();
        assert!(ultra[0].starts_with(&format!("{} package", rows.len())), "{name}: {}", ultra[0]);
        // The first 40 installed packages are listed, the rest are the marker's count; a problem
        // state is always listed with its code.
        let installed: Vec<&Vec<&str>> = rows.iter().filter(|r| r[0] == "ii").collect();
        for r in installed.iter().take(40) {
            let want = format!("{} {}", r[1], r[2]);
            assert!(ultra.contains(&want), "{name}: `{want}` is not in Ultra");
        }
        if installed.len() > 40 {
            assert!(ultra.contains(&format!("+{} more installed packages", installed.len() - 40)), "{name}: the marker");
        }
        for r in rows.iter().filter(|r| !matches!(r[0], "ii" | "un" | "rc")) {
            let want = format!("{} {} ({})", r[1], r[2], r[0]);
            assert!(ultra.contains(&want), "{name}: `{want}` is not in Ultra");
        }
    }
}

#[test]
fn the_whole_machine_listing_is_lossless_in_normal_and_summarised_in_ultra() {
    let Ok(output) = std::process::Command::new("dpkg").arg("-l").output() else {
        eprintln!("dpkg cannot be run here: the whole-machine check is skipped");
        return;
    };
    let raw: Vec<String> = String::from_utf8_lossy(&output.stdout).lines().map(String::from).collect();
    let f = family("dpkg -l");
    let normal = f.render("dpkg -l", &raw, Level::Normal).expect("the whole listing is this layout");
    assert_normal_lossless(f, "dpkg -l", &raw);
    assert_eq!(trimmed(&restore(&normal)), trimmed(&raw), "the whole listing comes back");
    let ultra = f.render("dpkg -l", &raw, Level::Ultra).unwrap();
    assert!(bytes(&ultra) < bytes(&normal) / 2, "Ultra {} against Normal {}", bytes(&ultra), bytes(&normal));
    let installed = raw.iter().filter(|l| l.starts_with("ii ")).count();
    assert!(ultra[0].contains(&format!("ii {installed}")), "{}", ultra[0]);
    assert!(ultra.contains(&format!("+{} more installed packages", installed - 40)), "the marker of the rest");
    assert!(bytes(&ultra) < 4000, "Ultra of the whole machine: {} bytes", bytes(&ultra));
}

#[test]
fn the_legend_is_fixed_and_a_listing_with_no_rows_is_not_this_layout() {
    let raw: Vec<String> = LEGEND
        .iter()
        .map(|s| s.to_string())
        .chain(["||/ Name Version Architecture Description".to_string(), "+++-====-=======-============-====".to_string()])
        .collect();
    assert!(family("dpkg -l").render("dpkg -l", &raw, Level::Normal).is_none(), "no rows, no layout");
}

#[test]
fn dpkg_query_list_is_the_same_family_and_dpkg_status_is_not() {
    assert!(for_command("dpkg-query -l zlib1g").is_some(), "dpkg-query -l prints the same listing");
    assert!(for_command("dpkg -s zlib1g").is_none(), "dpkg -s is another output");
}
