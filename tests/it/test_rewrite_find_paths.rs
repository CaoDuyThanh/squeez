//! `find` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `find_deep` is the bench fixture (real `find` output); `find_real` is a
//! real `find bench -maxdepth 2`. `find` prints errors on stderr with its own prefix:
//! a listing with one is not understood, so the generic renderer keeps it.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "find_paths";
const CASES: &[(&str, &str)] = &[("find_deep", "find . -maxdepth 3"), ("find_real", "find bench -maxdepth 2")];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("find has a family")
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

#[test]
fn normal_keeps_every_path_under_its_directory_heading() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
        // A heading ends with `/`; every other line is one path (leaves are indented).
        let paths = normal.iter().filter(|l| !l.ends_with('/')).count();
        assert_eq!(paths, raw.len(), "{case}: every path is kept");
    }
}

#[test]
fn ultra_counts_paths_then_thirty_then_the_busiest_directories() {
    // The deep capture is large enough for the Ultra form to be smaller than the
    // Normal listing, so it is the one shipped.
    let (case, cmd) = CASES[0];
    let raw = raw_case(FAMILY, case);
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], format!("{} paths", raw.len()), "{case}");
    assert_eq!(ultra[31], format!("+{} more", raw.len() - 30), "{case}");
    assert!(ultra.last().unwrap().starts_with("dirs: "), "{case}: {ultra:?}");
}

#[test]
fn ultra_ships_normal_when_the_counted_form_is_no_smaller() {
    // A 47-path listing: the counted form is not smaller than the grouped Normal
    // listing, and Ultra is never larger than Normal (T-272).
    let (case, cmd) = CASES[1];
    let raw = raw_case(FAMILY, case);
    let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, normal, "{case}");
}

#[test]
fn a_find_error_is_not_a_listing() {
    let raw = vec!["find: '/root': Permission denied".to_string()];
    assert!(family("find /root").render("find /root", &raw, Level::Ultra).is_none());
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage = vec!["  indented".to_string(), "x".to_string()];
    assert!(family("find .").render("find .", &garbage, Level::Normal).is_none());
}
