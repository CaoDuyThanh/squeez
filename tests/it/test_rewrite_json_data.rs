//! `jq` and cloud-CLI JSON rewriter (`docs/command-formats.md` section 2.5). The
//! `jq_*` captures are REAL jq 1.x output over squeez's own bench JSON
//! (`bench/substitutions_snapshot.json`, `bench/benchmark_report.json`). The
//! `aws_subnets_synthetic` capture is SYNTHETIC: `aws` needs credentials that this
//! machine does not have, so the output is written to the shape `aws ec2
//! describe-subnets --output json` prints for a list of subnets.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "json_data";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("a JSON command has a family")
}

const CASES: [(&str, &str); 8] = [
    ("jq_flat_rows", "jq '[.rows[] | {from, to, lang}]' substitutions_snapshot.json"),
    ("jq_flat_rows_compact", "jq -c '[.rows[] | {from, to, lang}]' substitutions_snapshot.json"),
    ("jq_nested_rows", "jq '.rows' substitutions_snapshot.json"),
    ("jq_pretty_subs", "jq '.' substitutions_snapshot.json"),
    ("jq_pretty_bench", "jq '.' benchmark_report.json"),
    ("jq_verdicts", "jq '.verdict_counts' substitutions_snapshot.json"),
    ("jq_len", "jq -c '.rows | length' substitutions_snapshot.json"),
    ("aws_subnets_synthetic", "aws ec2 describe-subnets --output json"),
];

#[test]
fn every_capture_has_its_golden_and_its_oracles() {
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

#[test]
fn a_flat_array_becomes_a_toon_table_and_the_compact_one_too() {
    for case in ["jq_flat_rows", "jq_flat_rows_compact", "aws_subnets_synthetic"] {
        let cmd = CASES.iter().find(|c| c.0 == case).unwrap().1;
        let raw = raw_case(FAMILY, case);
        let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
        assert!(normal[0].starts_with("items{"), "{case}: {normal:?}");
        let raw_bytes: usize = bytes(&raw);
        let normal_bytes: usize = bytes(&normal);
        assert!(normal_bytes < raw_bytes, "{case}: the table is shorter");
    }
}

#[test]
fn a_nested_or_scalar_output_stays_verbatim_in_normal() {
    for case in ["jq_nested_rows", "jq_pretty_subs", "jq_verdicts", "jq_len"] {
        let cmd = CASES.iter().find(|c| c.0 == case).unwrap().1;
        let raw = raw_case(FAMILY, case);
        assert_eq!(family(cmd).render(cmd, &raw, Level::Normal).unwrap(), raw, "{case}");
    }
}

#[test]
fn ultra_gives_the_document_shape() {
    let cmd = CASES[3].1;
    let raw = raw_case(FAMILY, "jq_pretty_subs");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert!(ultra[0].starts_with("object: 5 keys: "), "{ultra:?}");
    // Four items: the shape line costs more than the TOON table, so Ultra ships the
    // smaller of the two (T-272): the table, not the shape.
    let cmd = CASES[7].1;
    let raw = raw_case(FAMILY, "aws_subnets_synthetic");
    let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, normal);
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["jq: error (at <stdin>:0): Cannot index number".into()];
    assert!(family("jq .x").render("jq .x", &garbage, Level::Normal).is_none());
}
