//! `tree` (`docs/command-formats.md` section 2.4). Captures: `tree_src` is a real
//! `tree -L 3 src` in the ASCII layout (`|--`), `tree_unicode` the same tree in the
//! UTF-8 layout (`├──`, `└──`). Normal is the indentation (rewrite.md entry 6); Ultra
//! is directories with their entry counts, at most 30 file names, and the summary
//! (T-272).
//!
//! The undo proof (`rebuild`) puts the connectors back from the indentation, for a
//! charset the caller names: the Normal layout does not record the charset, so the
//! charset is an input of the undo, not something read from the output.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

/// The `tree_*` rows that are not a tree layout: no summary line (`--noreport`), no
/// branch (`-i`), an attribute column (`-p -s -D`), a full path (`-f`), a name that
/// starts with a space, and an empty directory (no entry to indent).
const UNRUN_ROWS: &[&str] = &[
    "tree_noreport",
    "tree_no_connectors",
    "tree_attributes_p_s_D",
    "tree_full_path",
    "tree_name_begins_with_space",
    "tree_empty_directory",
];

const FAMILY: &str = "tree_view";
const CMD: &str = "tree -L 3 src";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("tree has a family")
}

#[test]
fn golden_and_oracles_ascii() {
    golden_and_oracles("tree_src");
}

#[test]
fn golden_and_oracles_unicode() {
    golden_and_oracles("tree_unicode");
}

fn golden_and_oracles(case: &str) {
    let raw = raw_case(FAMILY, case);
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, case, &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

/// The expected Normal of a capture, computed here from the connectors: a root and
/// the blank and summary lines stay; an entry becomes `2 * depth` spaces and its name.
fn indented(raw: &[String]) -> Vec<String> {
    raw.iter()
        .map(|line| {
            let chars: Vec<char> = line.chars().collect();
            let at = (0..chars.len()).find(|&k| {
                matches!(chars[k], '├' | '└' | '|' | '`')
                    && matches!((chars.get(k + 1), chars.get(k + 2)), (Some('─'), Some('─')) | (Some('-'), Some('-')))
                    && chars.get(k + 3) == Some(&' ')
            });
            match at {
                Some(k) => {
                    let name: String = chars[k + 4..].iter().collect();
                    format!("{}{name}", "  ".repeat(k / 4 + 1))
                }
                None => line.clone(),
            }
        })
        .collect()
}

#[test]
fn normal_is_the_indentation_of_each_capture() {
    for case in ["tree_src", "tree_unicode"] {
        let raw = raw_case(FAMILY, case);
        assert_eq!(family().render(CMD, &raw, Level::Normal).unwrap(), indented(&raw), "{case}");
    }
}

#[derive(Clone, Copy, Debug)]
enum Charset {
    Utf8,
    Ascii,
}

/// The undo: connectors rebuilt from the indentation. A line with no depth (blank,
/// summary) and a root are copied. An entry at depth d gets d-1 prefixes (the
/// vertical bar where the ancestor at that depth has later siblings, else blanks),
/// then the corner for the last child at its depth and the tee otherwise.
fn rebuild(normal: &[String], charset: Charset) -> Vec<String> {
    let (tee, corner, vertical, blank) = match charset {
        Charset::Utf8 => ("├── ", "└── ", "│\u{a0}\u{a0} ", "    "),
        Charset::Ascii => ("|-- ", "`-- ", "|   ", "    "),
    };
    let n = normal.len();
    // None for a blank line or the summary, 0 for a root, d for an entry at depth d.
    let depth: Vec<Option<usize>> = normal
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if i + 1 == n || l.is_empty() {
                None
            } else {
                let indent = l.len() - l.trim_start_matches(' ').len();
                Some(if indent == 0 { 0 } else { indent / 2 })
            }
        })
        .collect();
    // An entry is the last child when no later line has its depth before the depth drops below it.
    let is_last = |i: usize, d: usize| -> bool {
        for dj in &depth[i + 1..] {
            match dj {
                Some(x) if *x == d => return false,
                Some(x) if *x < d => return true,
                _ => {}
            }
        }
        true
    };
    // ancestors[k] is whether the latest entry at depth k+1 is the last child.
    let mut ancestors: Vec<bool> = Vec::new();
    let mut out = Vec::with_capacity(n);
    for (i, line) in normal.iter().enumerate() {
        match depth[i] {
            None => out.push(line.clone()),
            Some(0) => {
                ancestors.clear();
                out.push(line.clone());
            }
            Some(d) => {
                let mut prefix = String::new();
                for k in 0..d - 1 {
                    let last = *ancestors.get(k).expect("the ancestor at each depth");
                    prefix.push_str(if last { blank } else { vertical });
                }
                let last = is_last(i, d);
                prefix.push_str(if last { corner } else { tee });
                prefix.push_str(line.trim_start_matches(' '));
                ancestors.truncate(d - 1);
                ancestors.push(last);
                out.push(prefix);
            }
        }
    }
    out
}

fn charset_of(raw: &[String]) -> Charset {
    if raw.iter().any(|l| l.contains('│')) {
        Charset::Utf8
    } else {
        Charset::Ascii
    }
}

#[test]
fn undoing_the_layout_gives_back_the_original_on_the_sample_and_every_edge_row() {
    let (mut checked, mut kept) = (0, 0);
    for case in load().into_iter().filter(|c| c.name.starts_with("tree_")) {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        let normal = for_command(&case.command).and_then(|f| f.render(&case.command, &raw, Level::Normal));
        let Some(normal) = normal else {
            assert!(UNRUN_ROWS.contains(&case.name.as_str()), "{}: not understood but not listed", case.name);
            continue;
        };
        // A listing Normal keeps as it is (a leading-space name, a full path) has no
        // indentation to undo: the output is the input.
        if normal == raw {
            kept += 1;
            continue;
        }
        assert_eq!(rebuild(&normal, charset_of(&raw)), raw, "{}", case.name);
        checked += 1;
    }
    assert!(checked >= 9, "only {checked} rows checked");
    assert!(kept >= 2, "only {kept} rows kept as they are");
}

#[test]
fn undoing_the_layout_gives_back_a_real_tree_of_this_repo_in_both_charsets() {
    for (case, charset) in [("tree_repo_utf8", Charset::Utf8), ("tree_repo_ascii", Charset::Ascii)] {
        let raw = raw_case(FAMILY, case);
        let normal = family().render("tree -L 3 src tests", &raw, Level::Normal).expect("parsable");
        assert_eq!(rebuild(&normal, charset), raw, "{case}");
        assert_eq!(normal, indented(&raw), "{case}");
    }
}

#[test]
fn ultra_shortens_a_real_tree_in_both_layouts() {
    for case in ["tree_src", "tree_unicode"] {
        let raw = raw_case(FAMILY, case);
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        let size = |l: &[String]| l.iter().map(|x| x.len() + 1).sum::<usize>();
        assert!(size(&ultra) * 2 < size(&raw), "{case}: ultra {} vs raw {}", size(&ultra), size(&raw));
        assert_eq!(ultra.last(), raw.last(), "{case}: the summary line is kept");
    }
}

#[test]
fn ultra_gives_directories_their_counts_and_at_most_thirty_file_names() {
    for case in ["tree_src", "tree_unicode"] {
        let raw = raw_case(FAMILY, case);
        let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
        // The entries below depth two are not listed, only counted by their parent: no line
        // is indented to depth three (six spaces; depth two is four, T-300 #4).
        assert!(ultra.iter().all(|l| !l.starts_with("      ")), "{case}: {ultra:?}");
        let dirs: Vec<&String> = ultra.iter().filter(|l| l.trim_end().ends_with(')') && l.contains("/ (")).collect();
        assert!(!dirs.is_empty(), "{case}: no directory with a count");
        // Every name that is not a directory line and not a count or summary line is a file.
        let files = ultra
            .iter()
            .skip(1)
            .filter(|l| !l.contains("/ (") && !l.starts_with('+') && !l.contains(" files") && !l.contains(" directories") && !l.contains(" directory"))
            .count();
        assert!(files <= 30, "{case}: {files} file names");
        assert!(ultra.iter().any(|l| l.starts_with("+") && l.ends_with(" more files")), "{case}: the rest are counted");
    }
}

#[test]
fn a_listing_without_a_summary_is_not_parsed() {
    let raw = vec![".".to_string(), "├── a".to_string()];
    assert!(family().render(CMD, &raw, Level::Normal).is_none());
}

/// T-300 #4: `tree -F` names a directory `src/` already; Ultra adds the count after it and
/// must not add a second slash (`src/ (2)`, not `src// (2)`).
#[test]
fn a_name_that_already_ends_in_a_slash_gets_no_second_slash() {
    let case = load().into_iter().find(|c| c.name == "tree_classify_markers").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    // The Ultra function itself (the framework may still ship Normal here: on this small tree
    // the counts make the Ultra longer than the Normal listing).
    use squeez::rewrite::tree_view::TreeView;
    use squeez::rewrite::Rewriter;
    let model = Rewriter::parse(&TreeView, &case.command, &raw).expect("parsable");
    let ultra = Rewriter::ultra(&TreeView, &model);
    assert!(ultra.iter().all(|l| !l.contains("//")), "a doubled slash in {ultra:?}");
    assert!(ultra.iter().any(|l| l == "  src/ (2)"), "the directory with its count in {ultra:?}");
}

/// T-300 #4: with several roots, each entry is indented under its root, so the Ultra tells
/// whose entry it is: every line that is not a root or the summary starts with a space.
#[test]
fn several_roots_keep_each_entry_under_its_root() {
    let case = load().into_iter().find(|c| c.name == "tree_several_roots").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let ultra = family().render(&case.command, &raw, Level::Ultra).expect("parsable");
    let body: Vec<&String> = ultra[..ultra.len() - 1].iter().filter(|l| !l.is_empty()).collect();
    let roots: Vec<&&String> = body.iter().filter(|l| !l.starts_with(' ')).collect();
    assert_eq!(roots.len(), 2, "the two roots: {ultra:?}");
    for l in body.iter().filter(|l| !l.is_empty()) {
        if !roots.contains(&l) {
            assert!(l.starts_with("  "), "an entry at column 0 under no root: {l:?} in {ultra:?}");
        }
    }
}
