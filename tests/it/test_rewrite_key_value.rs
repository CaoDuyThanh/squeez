//! `hostnamectl`, `lscpu` and `timedatectl` (`docs/command-formats.md` section 2.4;
//! rewrite.md entry 18). Captures under `tests/golden/rewrite/key_value/`: `lscpu_real`
//! and `timedatectl_real` are this machine's output. The entry's sample and the edge
//! rows are rows of `tests/testcase.csv` (`hostnamectl_sample`, `kv_*`).
//!
//! What the Normal layout loses, stated precisely: the indent before each key, the
//! spaces after the colon (hostnamectl and lscpu pad them to align the values), and the
//! trailing blanks of a value (timedatectl pads its values on the right; the common
//! Normal rule strips them). The keys and the values come back byte for byte.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::key_value::KeyValue;
use squeez::rewrite::{for_command, Family, Level, Rewriter};

const FAMILY: &str = "key_value";
const CASES: [(&str, &str); 2] = [("lscpu_real", "lscpu"), ("timedatectl_real", "timedatectl")];

/// The eight `lscpu` keys the Ultra keeps, in the order of entry 18.
const LSCPU_KEYS: [&str; 8] = [
    "Architecture",
    "CPU(s)",
    "Model name",
    "Thread(s) per core",
    "Core(s) per socket",
    "Socket(s)",
    "CPU max MHz",
    "L3 cache",
];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the key-value commands have a family")
}

/// The key (after its indent) and the value (after the spaces that follow the first
/// colon, trailing blanks gone), read on their own: an independent scan.
fn key_and_value(line: &str) -> (String, String) {
    let body = line.trim_start_matches(' ');
    let colon = body.find(':').expect("a colon");
    let value = body[colon + 1..].trim_start_matches(' ').trim_end();
    (body[..colon].to_string(), value.to_string())
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for (case, cmd) in CASES {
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

/// The undo proof: every Normal line holds the key and the value of its original line,
/// byte for byte (trailing blanks aside), and is the line `key: value`, one space after
/// the colon. Only the indent and the spaces after the colon are not in Normal.
fn assert_undoes(name: &str, original: &[String], normal: &[String]) {
    assert_eq!(normal.len(), original.len(), "{name}: the line count changed");
    for (i, (o, n)) in original.iter().zip(normal).enumerate() {
        if o.trim().is_empty() {
            assert!(n.trim().is_empty(), "{name} line {i}: a blank line stays blank");
            continue;
        }
        let (key, value) = key_and_value(o);
        let want = if value.is_empty() { format!("{key}:") } else { format!("{key}: {value}") };
        assert_eq!(n, &want, "{name} line {i}");
        assert_eq!(key_and_value(n), (key, value), "{name} line {i}: the key and the value come back");
    }
}

#[test]
fn the_layout_undoes_to_the_keys_and_values_on_the_sample_and_every_edge_row() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.name.starts_with("hostnamectl") || c.name.starts_with("kv_")) {
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let normal: Vec<String> = case.normal.lines().map(String::from).collect();
        match for_command(&case.command) {
            Some(f) if KeyValue.parse(&case.command, &original).is_some() => {
                assert!(f.render(&case.command, &original, Level::Normal).is_some(), "{}", case.name);
                assert_undoes(&case.name, &original, &normal);
                checked += 1;
            }
            _ => {
                // Not this layout (a line without a colon, a table): the listing as printed.
                let cleaned: Vec<String> = original.iter().map(|l| l.trim_end().to_string()).collect();
                assert_eq!(normal, cleaned, "{}: the listing stays as it is", case.name);
            }
        }
    }
    assert!(checked >= 7, "only {checked} key-value rows checked");
}

#[test]
fn the_layout_undoes_to_the_keys_and_values_on_the_real_captures() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let normal = family(cmd).render(cmd, &raw, Level::Normal).expect("parsable");
        assert_undoes(case, &raw, &normal);
    }
}

/// The Ultra the entry lists, derived here from the original lines on their own:
/// hostnamectl `host | OS | kernel | arch`, lscpu the eight keys, timedatectl one line.
fn expected_ultra(cmd: &str, raw: &[String]) -> Vec<String> {
    let pairs: Vec<(String, String)> = raw.iter().filter(|l| !l.trim().is_empty()).map(|l| key_and_value(l)).collect();
    let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
    match cmd {
        "hostnamectl" => vec![format!(
            "{} | {} | {} | {}",
            get("Static hostname").unwrap(),
            get("Operating System").unwrap(),
            get("Kernel").unwrap(),
            get("Architecture").unwrap()
        )],
        "lscpu" => LSCPU_KEYS
            .iter()
            .filter_map(|k| get(k).map(|v| format!("{k}: {v}")))
            .collect(),
        "timedatectl" => vec![format!(
            "Time zone: {} | System clock synchronized: {} | NTP service: {}",
            get("Time zone").unwrap(),
            get("System clock synchronized").unwrap(),
            get("NTP service").unwrap()
        )],
        other => panic!("no expectation for {other}"),
    }
}

#[test]
fn the_ultra_keeps_the_facts_the_entry_lists_on_the_sample_and_the_real_captures() {
    let sample = load().into_iter().find(|c| c.name == "hostnamectl_sample").expect("the sample row");
    let raw: Vec<String> = sample.original.lines().map(String::from).collect();
    let ultra = family("hostnamectl").render("hostnamectl", &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra, expected_ultra("hostnamectl", &raw));
    assert_eq!(ultra, vec!["thanh | Ubuntu 20.04.6 LTS | Linux 5.15.0-139-generic | x86-64".to_string()]);

    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let ultra = family(cmd).render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_eq!(ultra, expected_ultra(cmd, &raw), "{case}");
    }
    let lscpu = raw_case(FAMILY, "lscpu_real");
    let ultra = family("lscpu").render("lscpu", &lscpu, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), LSCPU_KEYS.len(), "the eight keys of this machine");
}

#[test]
fn lscpu_with_options_is_not_this_layout() {
    assert!(!Rewriter::matches(&KeyValue, "lscpu -e"));
    assert!(!Rewriter::matches(&KeyValue, "lscpu -J"));
}
