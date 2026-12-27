//! `ps aux` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `ps_aux` is the bench fixture (a real macOS `ps aux`, first 60 rows);
//! `ps_real` is a real Linux `ps aux`: the header and 30 rows, one of them a process
//! started with a double-space command (`python3 -c ... # a  b  c  d`); `ps_full`
//! is the header and the first 120 rows of a real Linux `ps aux` (large enough for
//! the undo proof, small enough to keep in the repo).
//!
//! The table rows of `tests/testcase.csv` (names `ps_*`) are read by the undo proof.

use crate::common;

use std::collections::BTreeMap;

use common::rewrite::*;
use common::testcase::{load, Case};
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "ps_table";
const CASES: &[&str] = &["ps_aux", "ps_real"];
const CMD: &str = "ps aux";
const DOUBLE_SPACED: &str = "python3 -c import time; time.sleep(300) # a  b  c  d";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("ps has a family")
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for case in CASES {
        let raw = raw_case(FAMILY, case);
        let f = family();
        let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, CMD, &raw);
        assert_deterministic(f, CMD, &raw);
        assert_never_larger(f, CMD, &raw);
    }
}

#[test]
fn the_command_keeps_its_double_spaces_byte_for_byte() {
    let raw = raw_case(FAMILY, "ps_real");
    assert!(raw.iter().any(|l| l.ends_with(DOUBLE_SPACED)), "the capture has the command");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l.ends_with(DOUBLE_SPACED)), "{normal:?}");
}

/// Entry 15, the kernel-thread rule for `ps aux` too: the header counts the processes
/// and the kernel threads (not listed), then the ten highest user processes by %CPU.
#[test]
fn ultra_counts_the_processes_then_the_top_ten_user_processes_by_cpu_with_the_command_cut() {
    for case in CASES {
        let raw = raw_case(FAMILY, case);
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        let kernel = raw[1..]
            .iter()
            .filter(|l| {
                let t = l.trim_end();
                let command = &t[command_start(t, 10).unwrap()..];
                command.starts_with('[') && !command.contains("<defunct>")
            })
            .count();
        let users = raw.len() - 1 - kernel;
        let head = format!("{} processes | kernel threads {kernel} (not listed) | ", raw.len() - 1);
        assert!(ultra[0].starts_with(&head), "{case}: {}", ultra[0]);
        assert_eq!(ultra.len() - 1, users.min(10), "{case}: the ten highest user processes");
        let cpus: Vec<f64> = ultra[1..].iter().map(|l| l.split(' ').nth(2).unwrap().parse().unwrap()).collect();
        assert!(cpus.windows(2).all(|w| w[0] >= w[1]), "{case}: {cpus:?}");
        for l in &ultra[1..] {
            let command = l.splitn(5, ' ').nth(4).unwrap();
            // T-301 #3: the command is cut at 60 characters (for `ps aux` too), with `…` after a cut.
            assert!(command.chars().count() <= 61, "{case}: {command:?}");
            assert!(!command.starts_with('['), "{case}: a kernel thread is not listed: {command:?}");
        }
    }
}

#[test]
fn a_comma_decimal_cpu_is_read_as_a_number() {
    let header = "USER               PID  %CPU %MEM      VSZ    RSS   TT  STAT STARTED      TIME COMMAND";
    let raw = vec![
        header.to_string(),
        "thanh            2197  21,3  0.2 435683152  36160   ??  Ss   Sat07PM 221:51.41 /usr/bin/app".to_string(),
    ];
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(
        ultra,
        vec![
            // T-301: one process is `1 process` (the count noun is singular for one).
            "1 process | kernel threads 0 (not listed) | thanh 1".to_string(),
            "2197 thanh 21.3 0.2 /usr/bin/app".to_string()
        ]
    );
}

#[test]
fn a_plain_ps_table_and_garbage_are_not_parsed() {
    let plain = vec!["  PID TTY          TIME CMD".to_string(), "  123 ttys000    0:00.01 zsh".to_string()];
    assert!(family().render(CMD, &plain, Level::Normal).is_none());
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
}

// ── Normal layout (rewrite.md entry 1): the undo proof ─────────────────────────

/// The `ps` rows whose Normal is NOT the table layout: a row with fewer cells than the
/// header, a continuation line, a row with no COMMAND text, and a `ps -f` table with a
/// row of fewer cells. Their Normal is the generic pass.
// `ps_empty_command` is a table row since T-301 #4 (an empty COMMAND cell is still a row).
const FALLBACK_ROWS: &[&str] = &["ps_fewer_cells", "ps_wrapped_command", "psef_fewer_cells"];

/// Byte index of the COMMAND cell: the first non-blank byte after the `n`th word,
/// where a word is a run of bytes that are neither space nor tab. `None` when the
/// line has no `n`th word followed by text. (An independent scan: it does not call
/// the family's `split_fields`.)
fn command_start(line: &str, n: usize) -> Option<usize> {
    let mut words = 0;
    let mut in_word = false;
    for (i, c) in line.char_indices() {
        if c == ' ' || c == '\t' {
            if in_word {
                words += 1;
                in_word = false;
            }
        } else {
            if words == n {
                return Some(i);
            }
            in_word = true;
        }
    }
    None
}

/// The Normal line the layout must give for an original line, whose header has `n`
/// words before COMMAND. Trailing blanks go first (the Normal trailing-whitespace
/// rule). Then the words before COMMAND are joined by one space, so every run of
/// spaces or tabs there becomes one space and leading blanks go. Then COMMAND is copied
/// from its first byte to the end of the line.
fn expected_normal(line: &str, n: usize) -> Option<String> {
    let line = line.trim_end();
    match command_start(line, n) {
        Some(at) => {
            let head: Vec<&str> = line[..at].split([' ', '\t']).filter(|w| !w.is_empty()).collect();
            Some(format!("{} {}", head.join(" "), &line[at..]))
        }
        // An empty COMMAND cell (T-301 #4): the n cells, then one space and the empty command.
        None => {
            let cells: Vec<&str> = line.split([' ', '\t']).filter(|w| !w.is_empty()).collect();
            (cells.len() == n).then(|| format!("{} ", cells.join(" ")))
        }
    }
}

/// The undo proof: each Normal line is the expected line of its original, which
/// means that undoing the layout (re-padding aside) gives the original back with
/// only the padding removed. The COMMAND cell is also a byte-identical suffix. The
/// header gives the number of words before COMMAND.
fn assert_undoes(name: &str, original: &[String], normal: &[String]) {
    assert_eq!(normal.len(), original.len(), "{name}: the line count changed");
    let n = original[0].split_whitespace().count() - 1;
    for (i, (o, nl)) in original.iter().zip(normal).enumerate() {
        let want = expected_normal(o, n).unwrap_or_else(|| panic!("{name} line {i}: no COMMAND cell in {o:?}"));
        assert_eq!(nl, &want, "{name} line {i}");
        let trimmed = o.trim_end();
        let command = command_start(trimmed, n).map_or("", |at| &trimmed[at..]);
        assert!(nl.ends_with(command), "{name} line {i}: COMMAND changed: {nl:?}");
    }
}

fn ps_rows() -> Vec<Case> {
    load().into_iter().filter(|c| c.name.starts_with("ps")).collect()
}

#[test]
fn the_layout_undoes_to_the_original_on_the_sample_and_every_table_edge_row() {
    let mut checked = 0;
    for case in ps_rows() {
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let f = for_command(&case.command).expect("ps has a family");
        if FALLBACK_ROWS.contains(&case.name.as_str()) {
            assert!(
                f.render(&case.command, &original, Level::Normal).is_none(),
                "{}: a fallback row must not get the table layout",
                case.name
            );
            continue;
        }
        let normal = f
            .render(&case.command, &original, Level::Normal)
            .unwrap_or_else(|| panic!("{}: the table layout must apply", case.name));
        assert_undoes(&case.name, &original, &normal);
        checked += 1;
    }
    assert!(checked >= 5, "only {checked} table rows checked");
}

#[test]
fn the_layout_undoes_to_the_original_on_a_large_real_capture() {
    let raw = raw_case(FAMILY, "ps_full");
    assert!(raw.len() > 100, "the capture has {} lines", raw.len());
    let normal = family().render(CMD, &raw, Level::Normal).expect("parsable");
    assert_undoes("ps_full", &raw, &normal);
}

#[test]
fn the_command_cell_is_copied_byte_for_byte_with_double_spaces_and_ps_escapes() {
    // The real capture: ps shows the TAB of the command as `?`, and the two spaces stay.
    let case = ps_rows()
        .into_iter()
        .find(|c| c.name == "ps_double_space_and_tab_command")
        .expect("the edge row is in testcase.csv");
    let original: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family().render(CMD, &original, Level::Normal).unwrap();
    assert!(normal[1].ends_with("sh -c sleep  1103?;  true"), "{normal:?}");
}

// ── Entry 15: `ps -ef` and the other forms ─────────────────────────────────────

/// The Ultra the entry lists for a `ps -ef`-shaped listing (header of seven words
/// before CMD), derived here on its own: the process count, the kernel threads
/// (commands starting with `[`, not zombies), the four largest users by process
/// count, then the eight highest user processes by TIME (equal times keep the listing
/// order) as `pid user time command`, the command cut to 60 characters.
fn ef_expected_ultra(raw: &[String]) -> Vec<String> {
    let rows = &raw[1..];
    let cmd = |l: &str| -> String {
        let t = l.trim_end();
        t[command_start(t, 7).unwrap()..].to_string()
    };
    let is_kernel = |l: &str| {
        let c = cmd(l);
        c.starts_with('[') && !c.contains("<defunct>")
    };
    let time_word = |l: &str| l.split_whitespace().nth(6).unwrap().to_string();
    let seconds = |w: &str| -> f64 {
        let (days, clock) = match w.split_once('-') {
            Some((d, c)) => (d.parse::<f64>().unwrap(), c),
            None => (0.0, w),
        };
        let p: Vec<f64> = clock.split(':').map(|x| x.parse().unwrap()).collect();
        days * 86400.0 + p[0] * 3600.0 + p[1] * 60.0 + p[2]
    };
    let kernels = rows.iter().filter(|l| is_kernel(l)).count();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for l in rows.iter().filter(|l| !is_kernel(l)) {
        *counts.entry(l.split_whitespace().next().unwrap().to_string()).or_insert(0) += 1;
    }
    let mut users: Vec<(String, usize)> = counts.into_iter().collect();
    users.sort_by(|a, b| b.1.cmp(&a.1));
    let mut head = format!("{} processes | kernel threads {kernels} (not listed)", rows.len());
    if !users.is_empty() {
        let shown: Vec<String> = users.iter().take(4).map(|(u, n)| format!("{u} {n}")).collect();
        head = format!("{head} | {}", shown.join(", "));
    }
    let mut procs: Vec<&String> = rows.iter().filter(|l| !is_kernel(l)).collect();
    procs.sort_by(|a, b| seconds(&time_word(b)).partial_cmp(&seconds(&time_word(a))).unwrap());
    let mut out = vec![head];
    for l in procs.iter().take(8) {
        let pid = l.split_whitespace().nth(1).unwrap();
        let user = l.split_whitespace().next().unwrap();
        // The command is cut at 60 characters and a cut is marked `…` (T-301 #3).
        let text = cmd(l);
        let command: String = if text.chars().count() > 60 { format!("{}…", text.chars().take(60).collect::<String>()) } else { text };
        out.push(format!("{pid} {user} {} {command}", time_word(l)));
    }
    out
}

#[test]
fn ef_ultra_keeps_the_entry_facts_on_the_sample_and_a_real_capture() {
    let sample = ps_rows().into_iter().find(|c| c.name == "psef_sample").expect("the sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let ultra = for_command(&sample.command).unwrap().render(&sample.command, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, ef_expected_ultra(&raw));
    assert_eq!(ultra[0], "5 processes | kernel threads 4 (not listed) | root 1");

    let raw = raw_case(FAMILY, "ps_ef_full");
    let ultra = for_command("ps -ef").unwrap().render("ps -ef", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, ef_expected_ultra(&raw));
}

#[test]
fn the_layout_undoes_to_the_original_on_a_large_real_ps_ef_capture() {
    let raw = raw_case(FAMILY, "ps_ef_full");
    assert!(raw.len() > 250, "the capture has {} lines", raw.len());
    let normal = for_command("ps -ef").unwrap().render("ps -ef", &raw, Level::Normal).expect("parsable");
    assert_undoes("ps_ef_full", &raw, &normal);
}
