//! Chained commands with `echo` markers (T-316, rewrite.md entry 33, `src/chain.rs`). The rows are
//! `chain_*` in `tests/testcase.csv`: real runs in a throw-away repository (the entry's sample and six
//! more). Each section of a chain is what `squeez filter` gives for its own command, in both modes;
//! the facts oracle of each section's family holds; the whole result is never larger than the output
//! and is the same twice.

use crate::common;

use common::rewrite::assert_normal_lossless;
use common::testcase::{load, Case};
use squeez::chain::{compress_chain, parse, split_output};
use squeez::config::{Config, Mode};
use squeez::context::intensity;
use squeez::filter;
use squeez::rewrite::for_command;
use squeez::strategies::normal::bytes;

fn config(mode: Mode) -> Config {
    let c = Config { mode, ..Config::default() };
    let level = intensity::for_mode(&c);
    intensity::scale(&c, level)
}

fn chain_rows() -> Vec<Case> {
    load().into_iter().filter(|c| c.name.starts_with("chain_")).collect()
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

/// The output of a chain that splits: the head, then each marker and the rendering of its section,
/// built from `filter::compress` for each section's command alone.
fn expected(cmd: &str, raw: &[String], cfg: &Config) -> Vec<String> {
    let chain = parse(cmd).expect("a chain");
    let split = split_output(&chain, raw).expect("the output splits");
    let mut out = split.head.to_vec();
    for (section, body) in chain.sections.iter().zip(&split.sections) {
        out.push(section.marker.clone());
        out.extend(filter::compress(&section.command, body.to_vec(), cfg));
    }
    out
}

#[test]
fn every_section_is_what_its_command_gives_alone_in_both_modes() {
    for row in chain_rows() {
        let raw = lines(&row.original);
        if split_output(&parse(&row.command).unwrap_or_else(|| panic!("{} is a chain", row.name)), &raw).is_none() {
            continue;
        }
        for mode in [Mode::Normal, Mode::Ultra] {
            let cfg = config(mode);
            let got = compress_chain(&row.command, &raw, &cfg).unwrap_or_else(|| panic!("{}: splits", row.name));
            assert_eq!(got, expected(&row.command, &raw, &cfg), "{} in {mode:?}", row.name);
        }
    }
}

#[test]
fn the_facts_of_each_section_with_a_family_are_kept() {
    for row in chain_rows() {
        let raw = lines(&row.original);
        let Some(chain) = parse(&row.command) else { continue };
        let Some(split) = split_output(&chain, &raw) else { continue };
        for (section, body) in chain.sections.iter().zip(&split.sections) {
            // A family that cannot parse its section leaves it to the generic Normal pass, which is
            // lossless on its own; the oracle is asked only of the sections a family renders.
            let body = body.to_vec();
            if let Some(family) = for_command(&section.command) {
                if family.render(&section.command, &body, squeez::rewrite::Level::Normal).is_some() {
                    assert_normal_lossless(family, &section.command, &body);
                }
            }
        }
    }
}

#[test]
fn a_chain_result_is_never_larger_than_its_output_and_is_deterministic() {
    for row in chain_rows() {
        let raw = lines(&row.original);
        for mode in [Mode::Normal, Mode::Ultra] {
            let cfg = config(mode);
            let once = filter::compress(&row.command, raw.clone(), &cfg);
            let twice = filter::compress(&row.command, raw.clone(), &cfg);
            assert_eq!(once, twice, "{} is deterministic", row.name);
            assert!(bytes(&once) <= bytes(&raw), "{} in {mode:?} is larger than its output", row.name);
        }
    }
}

#[test]
fn the_rows_split_or_stay_as_they_were() {
    let split_rows = ["chain_sample", "chain_two_sections", "chain_four_sections", "chain_no_family_section", "chain_and_stopped_early"];
    let unchanged_rows = ["chain_missing_marker", "chain_repeated_marker", "chain_glued_marker"];
    for row in chain_rows() {
        let raw = lines(&row.original);
        let cfg = config(Mode::Normal);
        let splits = compress_chain(&row.command, &raw, &cfg).is_some();
        if split_rows.contains(&row.name.as_str()) {
            assert!(splits, "{} splits", row.name);
        } else if unchanged_rows.contains(&row.name.as_str()) {
            assert!(!splits, "{} is not split: today's rendering", row.name);
        }
    }
}
