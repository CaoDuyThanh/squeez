//! `grep` / `rg` rewriter (`docs/command-formats.md` section 2.5). The capture
//! `tests/golden/rewrite/grep/grep_rg/` is the bench fixture `bench/fixtures/grep_rg.txt`
//! (a synthetic `rg -n` run over squeez's source: real line shape, generated text).

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "grep";
const CMD: &str = "rg -n TODO src";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("rg has a family")
}

#[test]
fn golden_and_oracles() {
    let raw = raw_case(FAMILY, "grep_rg");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "grep_rg", &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn normal_groups_every_match_under_its_file() {
    let raw = raw_case(FAMILY, "grep_rg");
    let normal = family().render(CMD, &raw, Level::Normal).unwrap();
    let headings: Vec<&String> = normal.iter().filter(|l| !l.starts_with("  ")).collect();
    assert!(!headings.is_empty() && headings.iter().all(|h| !h.starts_with(" ")), "{headings:?}");
    let matches = normal.iter().filter(|l| l.starts_with("  ")).count();
    assert_eq!(matches, raw.len(), "every match is kept");
}

#[test]
fn ultra_is_one_count_line_then_one_line_per_file() {
    let raw = raw_case(FAMILY, "grep_rg");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert!(ultra[0].starts_with(&format!("{} matches in ", raw.len())), "{ultra:?}");
    assert!(ultra[0].ends_with(" files") || ultra[0].ends_with(" file"), "{ultra:?}");
    assert!(ultra.iter().skip(1).all(|l| l.contains(": ")), "{ultra:?}");
    assert!(ultra.len() < raw.len() / 2, "the summary is far shorter than the matches");
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["hello".into(), "world".into()];
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
}

// ── Shared directory (rewrite.md entry 5): the undo proof ─────────────────────

/// The `grep_*` rows that are not matches (`path:line:text`) and so take the generic
/// pass: context lines and `--`, `grep -c` counts, `grep -l` paths, a binary notice.
const UNRUN_ROWS: &[&str] = &["grep_context_lines", "grep_count", "grep_files_only", "grep_binary_file"];

/// The layout undone: the leading `in <dir>` line goes, and its directory is put
/// back on every heading. A match line (two spaces first) is copied as it is.
/// Written here from the rule, not from the family.
fn undo(normal: &[String]) -> Vec<String> {
    let (dir, body) = match normal.first().and_then(|l| l.strip_prefix("in ")).filter(|d| d.ends_with('/')) {
        Some(dir) => (dir.to_string(), &normal[1..]),
        None => (String::new(), normal),
    };
    body.iter()
        .map(|l| if l.starts_with("  ") { l.clone() } else { format!("{dir}{l}") })
        .collect()
}

/// Today's grouped layout, rebuilt from the raw matches (`path:line:text`, the path
/// has no colon): each file's heading, then its matches, in first-appearance order.
fn grouped_today(raw: &[String]) -> Vec<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for l in raw {
        let mut parts = l.splitn(3, ':');
        let (file, line, text) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let hit = format!("  {line}:{text}");
        match groups.iter_mut().find(|(f, _)| f == file) {
            Some((_, hits)) => hits.push(hit),
            None => groups.push((file.to_string(), vec![hit])),
        }
    }
    groups.into_iter().flat_map(|(file, hits)| std::iter::once(file).chain(hits)).collect()
}

/// What Normal prints today: the grouped layout, or the raw lines when grouping is
/// not smaller (the never-larger rule of the family).
fn today_layout(raw: &[String]) -> Vec<String> {
    let grouped = grouped_today(raw);
    let size = |v: &[String]| -> usize { bytes(v) };
    if size(&grouped) < size(raw) {
        grouped
    } else {
        raw.to_vec()
    }
}

#[test]
fn undoing_the_marker_gives_back_today_grouped_layout_on_every_edge_row() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.name.starts_with("grep_")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let normal = for_command(&case.command).and_then(|f| f.render(&case.command, &raw, Level::Normal));
        let Some(normal) = normal else {
            assert!(UNRUN_ROWS.contains(&case.name.as_str()), "{}: not understood but not listed", case.name);
            continue;
        };
        assert_eq!(undo(&normal), today_layout(&raw), "{}", case.name);
        // The Normal oracle: the marker form reads back to the same facts.
        let f = for_command(&case.command).unwrap();
        assert_eq!(f.facts(&normal), f.facts(&raw), "{}: Normal lost a fact", case.name);
        checked += 1;
    }
    assert!(checked >= 9, "only {checked} match rows checked");
}

#[test]
fn undoing_the_marker_gives_back_today_grouped_layout_on_a_real_grep() {
    // A real `grep -rn fn src` of this repo (the first 400 lines; see the golden dir).
    let raw = raw_case("grep", "grep_fn_src");
    let f = for_command("grep -rn fn src").expect("grep has a family");
    let normal = f.render("grep -rn fn src", &raw, Level::Normal).expect("parsable");
    assert!(normal[0].starts_with("in src/"), "the real capture shares src/: {:?}", normal.first());
    assert_eq!(undo(&normal), today_layout(&raw));
}
