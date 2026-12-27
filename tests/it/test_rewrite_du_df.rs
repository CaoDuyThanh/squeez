//! `du` and `df` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `du_repo` is a real `du -h -d 2 src tests bench docs assets`; `df_real`
//! is a real `df -h` from this machine, in its locale: the sizes use a decimal
//! comma (`3,2G`). A `du` Normal line is the same length as its raw line (a tab
//! becomes a space), so Normal ships the raw text, as never-larger requires.

use crate::common;

use common::rewrite::*;
use common::testcase;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "du_df";
const DU: &str = "du -h -d 2 src tests bench docs assets";
const DF: &str = "df -h";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("du and df have a family")
}

/// `4.0K`, `1,2M`, `19G` in bytes, for ordering the Ultra rows.
fn bytes(size: &str) -> f64 {
    let (n, unit) = size.split_at(size.len() - 1);
    let n: f64 = n.replace(',', ".").parse().expect("a number");
    let scale = match unit {
        "K" => 1024.0,
        "M" => 1024.0 * 1024.0,
        "G" => 1024.0_f64.powi(3),
        "T" => 1024.0_f64.powi(4),
        _ => 1.0,
    };
    n * scale
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for (case, cmd) in [("du_repo", DU), ("df_real", DF)] {
        let raw = raw_case(FAMILY, case);
        let f = family(cmd);
        let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, cmd, &raw);
        assert_deterministic(f, cmd, &raw);
        assert_never_larger(f, cmd, &raw);
    }
}

#[test]
fn du_normal_keeps_every_entry_in_order_with_the_tab_as_a_space() {
    let raw = raw_case(FAMILY, "du_repo");
    let normal = family(DU).render(DU, &raw, Level::Normal).unwrap();
    let spaced = |v: &[String]| -> Vec<String> { v.iter().map(|l| l.replacen('\t', " ", 1)).collect() };
    assert_eq!(spaced(&normal), spaced(&raw));
}

#[test]
fn du_ultra_counts_the_entries_then_the_fifteen_largest() {
    let raw = raw_case(FAMILY, "du_repo");
    let ultra = family(DU).render(DU, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], format!("{} entries", raw.len()));
    let shown = &ultra[1..];
    assert_eq!(shown.len(), raw.len().min(15));
    let sizes: Vec<f64> = shown.iter().map(|l| bytes(l.split(' ').next().unwrap())).collect();
    assert!(sizes.windows(2).all(|w| w[0] >= w[1]), "largest first: {shown:?}");
}

#[test]
fn df_ultra_is_parsed_with_the_decimal_comma_locale() {
    let raw = raw_case(FAMILY, "df_real");
    assert!(raw.iter().any(|l| l.contains(',')), "the capture uses a decimal comma");
    let ultra = family(DF).render(DF, &raw, Level::Ultra).unwrap();
    // A raw df table would start with its header: the rewrite is the count line.
    assert_eq!(ultra[0], format!("{} filesystems", raw.len() - 1));
}

#[test]
fn df_ultra_ranks_by_size_and_keeps_the_mount_and_use() {
    let raw = raw_case(FAMILY, "df_real");
    let ultra = family(DF).render(DF, &raw, Level::Ultra).unwrap();
    let largest = raw[1..]
        .iter()
        .max_by(|a, b| bytes(a.split_whitespace().nth(1).unwrap()).total_cmp(&bytes(b.split_whitespace().nth(1).unwrap())))
        .unwrap();
    let f: Vec<&str> = largest.split_whitespace().collect();
    let want = format!("{} {} {} {}", f[5], f[1], f[2], f[4]);
    assert_eq!(ultra[1], want, "the largest filesystem is first");
}

#[test]
fn a_line_of_another_shape_is_not_parsed() {
    assert!(family(DU).render(DU, &["just text".to_string()], Level::Normal).is_none());
    assert!(family(DF).render(DF, &["hello".to_string()], Level::Normal).is_none());
}

/// Columns of a `df` header: its words, `Mounted on` counted as one name.
fn columns_of(header: &str) -> usize {
    let words = header.split_whitespace().count();
    if header.contains("Mounted on") {
        words - 1
    } else {
        words
    }
}

/// A `df` line's cells as printed: the first `columns - 1` words, then the last
/// cell (`Mounted on`, which can hold spaces) with the padding before it removed.
fn cells_as_printed(line: &str, columns: usize) -> (Vec<String>, String) {
    let mut cells = Vec::new();
    let mut rest = line;
    for _ in 0..columns - 1 {
        let t = rest.trim_start();
        let end = t.find(char::is_whitespace).unwrap_or(t.len());
        cells.push(t[..end].to_string());
        rest = &t[end..];
    }
    (cells, rest.trim_start().to_string())
}

/// The cells of a Normal line, undone: the leading cells are single-space joined
/// and hold no space; the last cell is everything after the last of them.
fn cells_of_normal(line: &str, columns: usize) -> (Vec<String>, String) {
    let parts: Vec<&str> = line.splitn(columns, ' ').collect();
    assert_eq!(parts.len(), columns, "a Normal line keeps every column: {line:?}");
    (parts[..columns - 1].iter().map(|s| s.to_string()).collect(), parts[columns - 1].to_string())
}

/// The sample of rewrite.md entry 10: the Normal text, byte for byte (169 bytes).
const ENTRY_10_PROPOSED: &str = "Filesystem Size Used Avail Use% Mounted on\n\
/dev/mapper/vgubuntu-root 217G 168G 38G 82% /\n\
/dev/sda5 1.4G 406M 911M 31% /boot\n\
/dev/sdb 458G 348G 87G 81% /media/thanh/data\n";

/// Every `df` case: the table in tests/testcase.csv, and the real 36-row `df -h`.
fn df_cases() -> Vec<(String, String, Vec<String>, Vec<String>)> {
    let mut out: Vec<(String, String, Vec<String>, Vec<String>)> = testcase::load()
        .into_iter()
        .filter(|c| c.command.starts_with("df "))
        .map(|c| {
            let raw = c.original.lines().map(String::from).collect();
            let normal = c.normal.lines().map(String::from).collect();
            (c.name, c.command, raw, normal)
        })
        .collect();
    assert!(out.len() >= 10, "the df rows are in the table");
    let real = raw_case(FAMILY, "df_real");
    let normal = family(DF).render(DF, &real, Level::Normal).expect("the real table renders");
    out.push(("df_real_capture".to_string(), DF.to_string(), real, normal));
    out
}

#[test]
fn the_sample_normal_is_the_169_byte_block_of_the_entry() {
    let (_, cmd, raw, normal) = df_cases().into_iter().find(|c| c.0 == "df_h_entry_sample").expect("the sample row");
    let text = |v: &[String]| v.iter().map(|l| format!("{l}\n")).collect::<String>();
    assert_eq!(text(&normal), ENTRY_10_PROPOSED);
    assert_eq!(ENTRY_10_PROPOSED.len(), 169);
    assert_eq!(text(&raw).len(), 233, "the sample original is the entry's 233 bytes");
    assert_eq!(cmd, "df -h / /boot /media/thanh/data");
}

#[test]
fn every_df_row_is_the_collapsed_original_and_undoes_to_its_cells() {
    for (name, cmd, raw, normal) in df_cases() {
        assert_eq!(normal.len(), raw.len(), "{name}: one Normal line per raw line");
        let columns = columns_of(&raw[0]);
        // A line with fewer cells than the header is not this layout: the generic
        // pass, which keeps the listing as printed.
        if raw[1..].iter().any(|l| l.splitn(columns, ' ').count() < columns) {
            assert_eq!(normal, raw, "{name}: the generic pass keeps the listing");
            continue;
        }
        for (r, n) in raw.iter().zip(&normal) {
            let (cells, last) = cells_as_printed(r, columns);
            // F2: the original with every run of spaces collapsed, the last cell kept.
            assert_eq!(n, &format!("{} {last}", cells.join(" ")), "{name}: {cmd}");
            // The undo gets back every cell and the last cell byte for byte.
            assert_eq!(cells_of_normal(n, columns), (cells, last), "{name}: undo");
        }
    }
}

#[test]
fn every_df_row_keeps_every_fact_in_normal() {
    // As the CLI renders it: a listing the layout does not parse goes to the generic pass.
    for (_, cmd, raw, _) in df_cases() {
        let normal = render_command(&cmd, &raw, Level::Normal).unwrap_or_else(|| raw.clone());
        let f = family(&cmd);
        assert_eq!(f.facts(&normal), f.facts(&raw), "{cmd}: Normal lost or changed a fact");
    }
}

#[test]
fn an_empty_df_output_prints_nothing() {
    let out = render_command("df -h -t zzz", &[], Level::Normal).unwrap_or_default();
    assert!(out.is_empty(), "{out:?}");
    assert!(generic::render(&[], Level::Normal).is_empty());
}

/// GNU df never puts a filesystem name on a line of its own (it widens the column), so
/// this table is not a real output: a listing the layout does not parse passes through.
#[test]
fn a_df_name_on_its_own_line_passes_through_verbatim() {
    let lines = vec![
        "Filesystem                 Size  Used Avail Use% Mounted on".to_string(),
        "long-filesystem-name-that-wraps-onto-its-own-line-0123456789".to_string(),
        "                          217G  168G   38G  82% /".to_string(),
    ];
    assert!(family(DF).render(DF, &lines, Level::Normal).is_none());
    assert!(family(DF).render(DF, &lines, Level::Ultra).is_none());
    assert_eq!(render_command(DF, &lines, Level::Normal).unwrap_or_else(|| lines.clone()), lines);
}

// ── T-300 #8: `df -i`, `df -T` and `--output` get the same `N filesystems` Ultra as `df -h`;
// a `-` percent cell is a percent cell. ──────────────────────────────────────────────────

/// The Ultra function of a CSV row, read directly (the framework may ship Normal when shorter).
fn df_ultra(name: &str) -> (usize, Vec<String>) {
    use squeez::rewrite::du_df::DuDf;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == name).expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&DuDf, &case.command, &raw).expect("parsable: the table is understood");
    (raw.len() - 1, Rewriter::ultra(&DuDf, &model))
}

#[test]
fn df_inodes_type_and_output_fields_give_the_same_filesystems_summary() {
    for name in ["df_inodes", "df_type", "df_output_fields"] {
        let (rows, ultra) = df_ultra(name);
        assert_eq!(ultra[0], format!("{rows} filesystems"), "{name}: the count line");
        assert!(ultra.iter().all(|l| l != "..."), "{name}: no bare marker: {ultra:?}");
        assert!(ultra.len() >= 2, "{name}: one line per filesystem: {ultra:?}");
    }
}

#[test]
fn a_dash_percent_cell_is_a_percent_cell() {
    use squeez::rewrite::du_df::DuDf;
    use squeez::rewrite::Rewriter;
    let raw: Vec<String> = [
        "Filesystem      Inodes IUsed IFree IUse% Mounted on",
        "/dev/sda1        100000  5000 95000     5% /",
        "btrfs                 0     0     0     - /data",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let model = Rewriter::parse(&DuDf, "df -i", &raw).expect("a `-` cell does not stop the table");
    let ultra = Rewriter::ultra(&DuDf, &model);
    assert_eq!(ultra[0], "2 filesystems");
    assert!(ultra.iter().any(|l| l == "/data 0 0 -"), "{ultra:?}");
}
