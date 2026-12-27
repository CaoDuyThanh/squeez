//! `lsof -i` (rewrite.md entry 16, T-291): the aligned table collapsed, and the socket summary.
//!
//! The `lsof_*` rows of `tests/testcase.csv` (the sample, the LISTEN, UDP, IPv6, escaped-space
//! and many-listener rows, the refusal rows and the `lsof` without `-i`) are checked by the
//! table test. Here: the real `lsof -i` of this machine (golden `lsof_real`) and the rows where
//! the layout applies.
//!
//! What Normal loses, stated precisely: the runs of spaces that align the columns. Nothing
//! else: every cell and the whole NAME come back byte for byte, and the non-space bytes of each
//! line are the original's. Ultra keeps the socket count, the count of each state, the five
//! busiest commands with their counts, and every listening socket up to the cap (pid, command,
//! address).

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::lsof::Lsof;
use squeez::rewrite::{for_command, Family, Level, Rewriter};
use squeez::strategies::normal::clean_lines;

const FAMILY: &str = "lsof";
const CMD: &str = "lsof -i";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("lsof -i has a family")
}

/// The line without its non-space bytes removed: what Normal must keep, in order.
fn without_spaces(line: &str) -> String {
    line.chars().filter(|c| *c != ' ').collect()
}

/// The text after the first eight words of a line (NAME), as it is printed.
fn name_of(line: &str) -> &str {
    let mut rest = line.trim_start();
    for _ in 0..8 {
        let end = rest.find(' ').expect("eight cells before NAME");
        rest = rest[end..].trim_start();
    }
    rest
}

/// The socket rows of a raw listing, in order: (command, pid, state, address).
fn sockets(raw: &[String]) -> Vec<(String, String, String, String)> {
    clean_lines(raw)
        .iter()
        .skip(1)
        .map(|l| {
            let words: Vec<&str> = l.split_whitespace().collect();
            let name = name_of(l);
            let (state, address) = if words[7] == "UDP" {
                ("UDP".to_string(), name.to_string())
            } else {
                let (addr, rest) = name.rsplit_once(" (").expect("a TCP state");
                (rest.trim_end_matches(')').to_string(), addr.to_string())
            };
            (words[0].to_string(), words[1].to_string(), state, address)
        })
        .collect()
}

/// The Ultra the entry describes, derived here from the raw rows: the count, the state counts
/// and the five busiest commands (equal counts in the order of their first row), then the
/// listeners (`pid command address`, capped at ten).
fn expected_ultra(raw: &[String]) -> Vec<String> {
    let rows = sockets(raw);
    if rows.is_empty() {
        return vec!["0 sockets | no listeners".to_string()];
    }
    type Row = (String, String, String, String);
    let tally = |key: &dyn Fn(&Row) -> String| -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for r in &rows {
            let k = key(r);
            match out.iter_mut().find(|(n, _)| *n == k) {
                Some(e) => e.1 += 1,
                None => out.push((k, 1)),
            }
        }
        out.sort_by_key(|e| std::cmp::Reverse(e.1));
        out
    };
    let states = tally(&|r| r.2.clone());
    let state_text: Vec<String> = states.iter().map(|(s, n)| format!("{s} {n}")).collect();
    let procs = tally(&|r| r.0.clone());
    let proc_text: Vec<String> = procs.iter().take(5).map(|(p, n)| format!("{p} {n}")).collect();
    let head = format!("{} sockets | {}", rows.len(), state_text.join(", "));
    let listeners: Vec<String> = rows
        .iter()
        .filter(|r| r.2 == "LISTEN")
        .take(10)
        .map(|r| format!("{} {} {}", r.1, r.0, r.3))
        .collect();
    if listeners.is_empty() {
        return vec![format!("{head} | {} | no listeners", proc_text.join(", "))];
    }
    let mut out = vec![head, format!("by process: {}", proc_text.join(", ")), "listening:".to_string()];
    out.extend(listeners);
    out
}

#[test]
fn golden_and_oracles_on_the_real_capture() {
    let raw = raw_case(FAMILY, "lsof_real");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "lsof_real", &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn the_normal_loses_only_the_runs_of_spaces_on_every_lsof_row_and_the_real_capture() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.name.starts_with("lsof_")) {
        if !Rewriter::matches(&Lsof, &case.command) {
            // `lsof` without `-i`: today's path, not this layout.
            assert!(for_command(&case.command).is_none(), "{}", case.name);
            continue;
        }
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let cleaned = clean_lines(&original);
        if Rewriter::parse(&Lsof, &case.command, &cleaned).is_none() {
            // Refused (an empty cell): the listing is shipped as it is, checked by the table.
            continue;
        }
        let normal = family().render(&case.command, &original, Level::Normal).expect("parsable");
        if normal == cleaned {
            // Not shorter than the raw listing: the raw lines are shipped (never larger).
            continue;
        }
        assert_undoes(&case.name, &cleaned, &normal);
        checked += 1;
    }
    assert!(checked >= 6, "only {checked} lsof rows checked");
    let raw = raw_case(FAMILY, "lsof_real");
    let normal = family().render(CMD, &raw, Level::Normal).expect("parsable");
    assert_undoes("lsof_real", &clean_lines(&raw), &normal);
}

/// Each Normal line is its original with runs of spaces shortened: the same non-space bytes in
/// the same order, the same first eight words, and NAME byte for byte.
fn assert_undoes(name: &str, original: &[String], normal: &[String]) {
    assert_eq!(normal.len(), original.len(), "{name}: the line count changed");
    for (i, (o, n)) in original.iter().zip(normal).enumerate() {
        assert_eq!(without_spaces(n), without_spaces(o), "{name} line {i}: a non-space byte changed");
        assert_eq!(
            o.split_whitespace().take(8).collect::<Vec<_>>(),
            n.split_whitespace().take(8).collect::<Vec<_>>(),
            "{name} line {i}: a cell changed"
        );
        if i > 0 {
            assert_eq!(name_of(n), name_of(o), "{name} line {i}: NAME is not byte for byte");
        }
    }
}

#[test]
fn the_ultra_keeps_the_count_the_states_the_busiest_commands_and_the_listeners() {
    for name in ["lsof_sample", "lsof_listen", "lsof_many_listeners"] {
        let case = load().into_iter().find(|c| c.name == name).expect("the row is in testcase.csv");
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let ultra = family().render(&case.command, &raw, Level::Ultra).expect("parsable");
        assert_eq!(ultra, expected_ultra(&raw), "{name}");
    }

    let raw = raw_case(FAMILY, "lsof_real");
    let ultra = family().render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, expected_ultra(&raw), "the real capture");
}

#[test]
fn the_sample_ultra_is_the_one_line_form_of_the_entry_without_listeners() {
    let case = load().into_iter().find(|c| c.name == "lsof_sample").expect("the sample row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let ultra = family().render(&case.command, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra.len(), 1, "the sample has no listener: one line");
    assert!(ultra[0].contains(" sockets | ESTABLISHED ") && ultra[0].ends_with(" | no listeners"), "{}", ultra[0]);
}

#[test]
fn a_listener_list_is_capped_at_ten_and_the_count_still_shows_them_all() {
    let case = load().into_iter().find(|c| c.name == "lsof_many_listeners").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let ultra = family().render(&case.command, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra[0], "12 sockets | LISTEN 12");
    assert_eq!(ultra.len(), 3 + 10, "the header, the process line, `listening:` and ten listeners");
}

#[test]
fn the_rows_that_are_not_this_layout_are_refused_and_only_lsof_dash_i_matches() {
    for name in ["lsof_empty_node_synthetic", "lsof_empty_size_synthetic"] {
        let case = load().into_iter().find(|c| c.name == name).expect("the refusal row");
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        assert!(Rewriter::parse(&Lsof, &case.command, &raw).is_none(), "{name} must be refused");
    }
    for cmd in ["lsof -i", "lsof -nP -iTCP:8787", "lsof -nP -iUDP:53", "lsof -iTCP -sTCP:LISTEN"] {
        assert!(Rewriter::matches(&Lsof, cmd), "{cmd}");
    }
    for cmd in ["lsof", "lsof -nP -p 1234", "lsof -c python3", "netstat -i", "lsblk -i"] {
        assert!(!Rewriter::matches(&Lsof, cmd), "{cmd}");
    }
}
