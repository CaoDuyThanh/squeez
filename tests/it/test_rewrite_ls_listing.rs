//! `ls -l` / `ls -la` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `ls_la` is the bench fixture (a real macOS `ls -la`); `ls_la_spaces` is
//! a real `LC_ALL=C ls -la` of a folder holding `my  double  name.txt`.
//!
//! `ls` has no failure output, so the Ultra failure rule has nothing to keep here.
//! Ultra is one line on success, as section 2.4 gives it.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "ls_listing";
const CASES: &[(&str, &str)] = &[("ls_la", "ls -la"), ("ls_la_spaces", "ls -la")];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("ls -l has a family")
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
fn ultra_is_one_line_on_success() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
        assert_eq!(ultra.len(), 1, "{case}: {ultra:?}");
    }
}

#[test]
fn a_name_with_double_spaces_is_kept_byte_for_byte() {
    let raw = raw_case(FAMILY, "ls_la_spaces");
    let normal = family("ls -la").render("ls -la", &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l.ends_with(" my  double  name.txt")), "{normal:?}");
    let ultra = family("ls -la").render("ls -la", &raw, Level::Ultra).unwrap();
    assert!(ultra[0].contains("my  double  name.txt"), "{ultra:?}");
}

#[test]
fn ultra_lists_directories_first_and_counts_the_hidden_entries() {
    let raw = raw_case(FAMILY, "ls_la_spaces");
    let ultra = family("ls -la").render("ls -la", &raw, Level::Ultra).unwrap();
    // The name `my  double  name.txt` holds two spaces, so the entries are ` | `-separated (T-300 #7).
    assert!(ultra[0].starts_with("sub1/ (1) | sub2/ (0) | "), "{ultra:?}");
    assert!(ultra[0].ends_with(" | +1 hidden"), "{ultra:?}");
}

#[test]
fn garbage_is_not_a_listing() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(family("ls -la").render("ls -la", &garbage, Level::Normal).is_none());
}

// ── T-300 #7: the Ultra keeps the directory headings, separates names that hold spaces, and
// does not print a symlink's own size after its target. ─────────────────────────────────────

/// The Ultra of a CSV row, from the layout (the framework may still ship Normal when that is
/// shorter, so the Ultra function is read directly).
fn ultra_of(name: &str) -> Vec<String> {
    use squeez::rewrite::ls_listing::LsListing;
    use squeez::rewrite::Rewriter;
    let case = load().into_iter().find(|c| c.name == name).expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&LsListing, &case.command, &raw).expect("parsable");
    Rewriter::ultra(&LsListing, &model)
}

#[test]
fn a_recursive_listing_keeps_each_directory_heading_with_its_entries() {
    let ultra = ultra_of("ls_recursive");
    let sub = ultra.iter().find(|l| l.starts_with("ls_tree/sub:")).expect("the sub heading");
    assert!(sub.contains("inner.txt"), "{sub}");
    assert!(!sub.contains("top.txt"), "{sub}");
    let top = ultra.iter().find(|l| l.starts_with("ls_tree:")).expect("the top heading");
    assert!(top.contains("top.txt"), "{top}");
}

#[test]
fn names_with_double_spaces_are_separated_by_something_no_name_can_hold() {
    let ultra = ultra_of("ls_file_names_with_spaces");
    let line = ultra.join("\n");
    assert!(line.contains(" | "), "a separator other than two spaces: {ultra:?}");
    // The two-space names are whole: each is followed by its size.
    let names: Vec<&str> = ultra.iter().flat_map(|l| l.split(" | ")).collect();
    assert!(names.iter().any(|n| n.contains("  ")), "a name with two spaces stays whole: {ultra:?}");
}

#[test]
fn a_symlink_has_no_size_after_its_target() {
    let ultra = ultra_of("ls_symlink");
    let line = ultra.join("\n");
    assert!(!line.contains("sub 3"), "the link's own size reads as the size of sub: {ultra:?}");
    assert!(line.contains("dirlink -> sub"), "{ultra:?}");
    assert!(line.contains("target.txt 7"), "a regular file keeps its size: {ultra:?}");
}
