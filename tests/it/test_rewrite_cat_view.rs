//! `cat` / `head` / `tail` of one file (`docs/command-formats.md` section 2.5; the
//! Ultra view is the T-260 form in `context/single_file.rs`). The captures are the
//! bench fixtures: `cat_claude_md` (a real CLAUDE.md-shaped file of 485 lines),
//! `summarize_huge` (a 5,002-line log) and `intensity_budget80` (a 628-line build log).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "cat_view";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("a one-file viewer has a family")
}

const CASES: [(&str, &str); 3] = [
    ("cat_claude_md", "cat CLAUDE.md"),
    ("summarize_huge", "tail -n 5000 app.log"),
    ("intensity_budget80", "cat build.log"),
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
fn ultra_view_keeps_the_head_the_outline_and_the_tail() {
    let raw = raw_case(FAMILY, "cat_claude_md");
    let ultra = family("cat CLAUDE.md").render("cat CLAUDE.md", &raw, Level::Ultra).unwrap();
    assert_eq!(&ultra[..30], &raw[..30]);
    assert!(ultra.iter().any(|l| l.starts_with("── outline:")));
    assert_eq!(&ultra[ultra.len() - 10..], &raw[raw.len() - 10..]);
    let raw_bytes: usize = bytes(&raw);
    let ultra_bytes: usize = bytes(&ultra);
    assert!(ultra_bytes < raw_bytes, "Ultra is smaller than the file");
}

#[test]
fn normal_is_the_file_verbatim() {
    let raw = raw_case(FAMILY, "intensity_budget80");
    assert_eq!(family("cat build.log").render("cat build.log", &raw, Level::Normal).unwrap(), raw);
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["cat: missing.md: No such file or directory".into()];
    assert!(family("cat missing.md").render("cat missing.md", &garbage, Level::Normal).is_none());
}
