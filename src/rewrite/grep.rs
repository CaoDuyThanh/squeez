//! `grep` and `rg` with line numbers (`docs/command-formats.md` section 2.5).
//!
//! Every match line is `path:line:text`. The parser reads them all; a context line
//! (`path-line-text`), a `--` separator, or any other line is not understood, so
//! the output falls back to the generic renderer.
//!
//! Normal: the matches grouped by file, the files in the order they first appear,
//! each file a heading line and then its matches as `  line:text` (the text
//! verbatim). Every match is kept.
//!
//! Normal, shared directory (rewrite.md entry 5): when two or more files share a
//! leading directory (whole directory names: `src/commands` and `src/context` share
//! `src/`, not `src/co`), the output starts with `in <dir>` and each heading is the
//! path relative to it. The marker is kept only when the output gets smaller than
//! the grouped form. It is recognised only as the first line, starting `in ` and
//! ending `/`: a heading is a path that never ends in `/`, and a match line starts
//! with two spaces, so no other line can be read as the marker.
//!
//! Ultra: `N matches in M files`, then one line per file with its first five line
//! numbers (`path: 7, 14, 21, 28, 35, +3`), and for the ten files with the most
//! matches the first matching text trimmed after a `|`.

use crate::rewrite::{Facts, Rewriter};
use super::paths::common_dir;
use super::columns::counted;
use super::paths::{base_name};
use crate::strategies::normal;

use super::git_common::capped;
use crate::strategies::normal::bytes;

/// Line numbers listed per file in Ultra.
const ULTRA_LINE_NUMBERS: usize = 5;
/// Files that also show their first matching text in Ultra.
const ULTRA_TEXT_FILES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub file: String,
    /// The line number as printed.
    pub line: String,
    /// The line's text, verbatim.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    pub matches: Vec<Match>,
}

pub struct Grep;

impl Rewriter for Grep {
    type Model = Model;

    fn name(&self) -> &'static str {
        "grep"
    }

    /// `grep ...`, `rg ...` (a launcher such as `env` or `time` may come first).
    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => {
                let base = base_name(w);
                base == "grep" || base == "rg"
            }
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_raw(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let model = match parse_raw(&cleaned) {
            Some(m) => m,
            None => decode_normal(&cleaned)?,
        };
        Some(facts_of(&model))
    }
}

/// `path:line:text`: the path ends at the first `:` that is followed by digits and
/// another `:`.
fn match_line(l: &str) -> Option<Match> {
    let bytes = l.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b != b':' || i == 0 {
            continue;
        }
        let rest = &l[i + 1..];
        let digits = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            continue;
        }
        if rest.as_bytes().get(digits) == Some(&b':') {
            return Some(Match {
                file: l[..i].to_string(),
                line: rest[..digits].to_string(),
                text: rest[digits + 1..].to_string(),
            });
        }
    }
    None
}

fn parse_raw(lines: &[String]) -> Option<Model> {
    let mut matches = Vec::new();
    for l in lines {
        if l.is_empty() {
            continue;
        }
        matches.push(match_line(l)?);
    }
    if matches.is_empty() {
        return None;
    }
    Some(Model { matches })
}

/// Files in the order they first appear, with their matches in order.
fn by_file(m: &Model) -> Vec<(&str, Vec<&Match>)> {
    let mut groups: Vec<(&str, Vec<&Match>)> = Vec::new();
    for hit in &m.matches {
        match groups.iter_mut().find(|(f, _)| *f == hit.file) {
            Some((_, hits)) => hits.push(hit),
            None => groups.push((hit.file.as_str(), vec![hit])),
        }
    }
    groups
}

/// The grouped form: each file's heading, then its matches.
fn grouped_lines(groups: &[(&str, Vec<&Match>)]) -> Vec<String> {
    let mut out = Vec::new();
    for (file, hits) in groups {
        out.push(file.to_string());
        out.extend(hits.iter().map(|h| format!("  {}:{}", h.line, h.text)));
    }
    out
}

/// The directory that two or more files share, with its trailing `/`: the longest
/// common run of whole directory names. `None` for one file, or no shared directory.
fn shared_dir(files: &[&str]) -> Option<String> {
    if files.len() < 2 {
        return None;
    }
    let dir = common_dir(files.iter().copied());
    (!dir.is_empty()).then(|| dir.to_string())
}


fn normal_lines(m: &Model) -> Vec<String> {
    let groups = by_file(m);
    let grouped = grouped_lines(&groups);
    let files: Vec<&str> = groups.iter().map(|(f, _)| *f).collect();
    let Some(dir) = shared_dir(&files) else {
        return grouped;
    };
    // A heading is a file path, so it starts with the shared directory; a match
    // line starts with two spaces and is copied as it is.
    let mut out = vec![format!("in {dir}")];
    out.extend(grouped.iter().map(|line| match line.strip_prefix(dir.as_str()) {
        Some(rest) if !line.starts_with("  ") => rest.to_string(),
        _ => line.clone(),
    }));
    if bytes(&out) < bytes(&grouped) {
        out
    } else {
        grouped
    }
}

/// The marker line `in <dir>`, when `line` is one (see the module doc).
fn marker_dir(line: &str) -> Option<&str> {
    let dir = line.strip_prefix("in ")?;
    dir.ends_with('/').then_some(dir)
}

fn ultra_lines(m: &Model) -> Vec<String> {
    let groups = by_file(m);
    let files = groups.len();
    let mut out = vec![format!(
        "{} in {}",
        counted(m.matches.len(), "match", "matches"),
        counted(files, "file", "files")
    )];
    // The top files by match count, first ones first on a tie.
    let mut ranked: Vec<usize> = (0..groups.len()).collect();
    ranked.sort_by_key(|&i| std::cmp::Reverse(groups[i].1.len()));
    let text_files: Vec<usize> = ranked.into_iter().take(ULTRA_TEXT_FILES).collect();
    for (i, (file, hits)) in groups.iter().enumerate() {
        let numbers: Vec<&str> = hits.iter().map(|h| h.line.as_str()).collect();
        let (kept, more) = capped(&numbers, ULTRA_LINE_NUMBERS);
        let mut line = format!("{file}: {}", kept.join(", "));
        if more > 0 {
            line.push_str(&format!(", +{more}"));
        }
        if text_files.contains(&i) {
            line.push_str(&format!(" | {}", hits[0].text.trim()));
        }
        out.push(line);
    }
    out
}

/// Reads the Normal layout back: a heading line, then `  line:text` matches.
fn decode_normal(lines: &[String]) -> Option<Model> {
    // The shared directory, when the marker leads: each heading is relative to it.
    let (dir, lines) = match lines.first().and_then(|l| marker_dir(l)) {
        Some(dir) => (dir.to_string(), &lines[1..]),
        None => (String::new(), lines),
    };
    let mut matches = Vec::new();
    let mut file: Option<String> = None;
    for l in lines {
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("  ") {
            let digits = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 || rest.as_bytes().get(digits) != Some(&b':') {
                return None;
            }
            matches.push(Match {
                file: file.clone()?,
                line: rest[..digits].to_string(),
                text: rest[digits + 1..].to_string(),
            });
        } else {
            file = Some(format!("{dir}{l}"));
        }
    }
    if matches.is_empty() {
        return None;
    }
    Some(Model { matches })
}

fn facts_of(m: &Model) -> Facts {
    m.matches
        .iter()
        .map(|h| format!("match:{}|{}|{}", h.file, h.line, h.text))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn match_line_splits_path_line_and_text() {
        let m = match_line("src/commands/wrap.rs:7:    fn helper_1(x: u64)").unwrap();
        assert_eq!(m.file, "src/commands/wrap.rs");
        assert_eq!(m.line, "7");
        assert_eq!(m.text, "    fn helper_1(x: u64)");
        // Text may contain colons.
        assert_eq!(match_line("a.rs:3:x: y").unwrap().text, "x: y");
        assert!(match_line("a.rs-3-context").is_none());
        assert!(match_line("--").is_none());
        assert!(match_line("a.rs:12").is_none());
    }

    #[test]
    fn normal_groups_by_file_in_first_appearance_order_and_keeps_every_match() {
        let raw = v(&["b.rs:2:beta", "a.rs:1:alpha", "b.rs:9:beta again"]);
        let m = parse_raw(&raw).unwrap();
        assert_eq!(
            normal_lines(&m),
            v(&["b.rs", "  2:beta", "  9:beta again", "a.rs", "  1:alpha"])
        );
    }

    #[test]
    fn ultra_counts_files_and_lists_five_numbers_then_the_rest() {
        let raw: Vec<String> = (1..=7).map(|i| format!("f.rs:{i}:hit {i}")).collect();
        let m = parse_raw(&raw).unwrap();
        assert_eq!(ultra_lines(&m), v(&["7 matches in 1 file", "f.rs: 1, 2, 3, 4, 5, +2 | hit 1"]));
    }

    #[test]
    fn ultra_text_is_shown_only_for_the_top_ten_files() {
        let mut raw = Vec::new();
        for f in 0..12 {
            for i in 0..(12 - f) {
                raw.push(format!("file{f:02}.rs:{}:x", i + 1));
            }
        }
        let m = parse_raw(&raw).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out.len(), 13);
        assert!(out[1].contains(" | x"), "the most-matching file shows its text");
        assert!(!out[11].contains('|'), "the eleventh file does not");
        assert!(!out[12].contains('|'));
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let raw = v(&["b.rs:2:beta", "a.rs:1:alpha", "b.rs:9:beta again"]);
        let m = parse_raw(&raw).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_grep_with_context_or_no_matches_is_not_parsed() {
        assert!(parse_raw(&v(&["a.rs:1:x", "a.rs-2-context"])).is_none());
        assert!(parse_raw(&v(&["grep: x: No such file or directory"])).is_none());
    }

    #[test]
    fn the_shared_directory_is_whole_directory_names_only() {
        assert_eq!(shared_dir(&["src/commands/a.rs", "src/context/b.rs"]).as_deref(), Some("src/"));
        assert_eq!(shared_dir(&["packages/api/src/a.rs", "packages/api/src/lib/b.rs"]).as_deref(), Some("packages/api/src/"));
        assert_eq!(shared_dir(&["/home/u/p/src/a.rs", "/home/u/p/src/x/b.rs"]).as_deref(), Some("/home/u/p/src/"));
        assert_eq!(shared_dir(&["a.rs", "src/b.rs"]), None, "a file at the top has no shared directory");
        assert_eq!(shared_dir(&["src/a.rs"]), None, "one file has nothing to factor");
    }

    #[test]
    fn a_shared_directory_is_printed_once_and_the_headings_are_relative() {
        let raw = v(&["packages/api/src/c/a.rs:1:one", "packages/api/src/c/a.rs:4:two", "packages/api/src/d/b.rs:2:three"]);
        let m = parse_raw(&raw).unwrap();
        assert_eq!(
            normal_lines(&m),
            v(&["in packages/api/src/", "c/a.rs", "  1:one", "  4:two", "d/b.rs", "  2:three"])
        );
    }

    #[test]
    fn a_short_shared_directory_that_does_not_pay_for_the_marker_is_not_printed() {
        // `src/` saves 4 bytes per heading, the marker `in src/` costs 8: grouped stays.
        let raw = v(&["src/c/a.rs:1:one", "src/d/b.rs:2:three"]);
        let m = parse_raw(&raw).unwrap();
        assert_eq!(normal_lines(&m), v(&["src/c/a.rs", "  1:one", "src/d/b.rs", "  2:three"]));
    }

    #[test]
    fn the_marker_is_read_back_into_full_headings() {
        let raw = v(&["packages/api/src/c/a.rs:1:one", "packages/api/src/c/a.rs:4:two", "packages/api/src/d/b.rs:2:three"]);
        let m = parse_raw(&raw).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn only_a_first_line_in_dir_is_the_marker() {
        assert_eq!(marker_dir("in src/"), Some("src/"));
        assert_eq!(marker_dir("in notes.txt"), None, "a heading never ends in /");
        assert_eq!(marker_dir("  3:in the middle/"), None, "a match line is indented");
    }

    #[test]
    fn matches_grep_and_rg_only() {
        assert!(Grep.matches("grep -rn TODO src"));
        assert!(Grep.matches("rg --line-number foo"));
        assert!(Grep.matches("/usr/bin/grep x"));
        assert!(!Grep.matches("git grep foo"));
        assert!(!Grep.matches("cat grep.txt"));
    }
}
