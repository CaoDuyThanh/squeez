//! `tree` (`docs/command-formats.md` section 2.4).
//!
//! A listing is one or more roots (a line with no branch marker, at column zero),
//! each followed by its entries. An entry line is a branch prefix (`│` or `|`, a
//! space or a no-break space, and four columns per depth level) and a marker
//! (`├── ` or `└── `, or `|-- ` and `` `-- ``) at a multiple of four columns, then
//! the name. A blank line separates roots, and the last line is the summary
//! (`3 directories, 7 files`). Any other shape is not understood: `None`.
//!
//! Normal (rewrite.md entry 6): each entry is `2 * depth` spaces plus the name as
//! `tree` printed it (`name -> target`, `[perm]`, `-F` markers stay byte for byte).
//! The roots, the blank lines and the summary stay. The branch characters go, so
//! the charset (`│` or `|`, no-break spaces or not) is not in the output.
//!
//! Kept as today's listing (Normal verbatim): an entry whose name begins with a
//! space (its indentation would be ambiguous), a `-f` full path (a `/` inside a
//! name), and an empty listing. Not a tree at all (`None`, the generic pass): an
//! attribute column before the marker (`-p`, `-s`, `-D`), and several names with no
//! branch (`-i`).
//!
//! Ultra: the roots, the directories of depth two and less as `name/ (N)` with N
//! their listed entries, then at most 30 file names (`+N more files` after them),
//! then the summary line. A directory whose children are not in the listing
//! cannot be told from a file, so it is a file.

use super::columns::more_counted;
use super::paths::{is_program};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const ULTRA_DEPTH: usize = 2;
/// File names listed in Ultra; the rest are counted.
const ULTRA_FILES: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub lines: Vec<String>,
    /// Each line's depth: `Some(0)` a root, `Some(d)` an entry at depth `d >= 1`,
    /// `None` a blank line or the summary.
    pub depths: Vec<Option<usize>>,
    /// Whether Normal indents the entries. False keeps the listing as it is: a name
    /// that starts with a space, or a `-f` path (Ultra reads it all the same).
    pub indented: bool,
}

pub struct TreeView;

impl Rewriter for TreeView {
    type Model = Tree;

    fn name(&self) -> &'static str {
        "tree"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "tree"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Tree> {
        let (last, body) = lines.split_last()?;
        if !is_summary(last) || body.is_empty() {
            return None;
        }
        let mut depths = Vec::with_capacity(lines.len());
        let (mut entries, mut roots) = (0usize, 0usize);
        let mut indented = true;
        for line in body {
            if line.is_empty() {
                depths.push(None);
            } else if marker_at(line).is_none() {
                // A root: no branch marker.
                roots += 1;
                depths.push(Some(0));
            } else {
                let depth = depth_of(line)?;
                let name = entry_name(line);
                // A name that starts with a space, or a `-f` path, cannot be
                // told apart from its indentation: Normal keeps the listing. Tree
                // prints a leading space escaped as `\ `, which is the same name.
                if name.starts_with(' ') || name.starts_with("\\ ") || is_full_path(name) {
                    indented = false;
                }
                entries += 1;
                depths.push(Some(depth));
            }
        }
        if depths.first() != Some(&Some(0)) {
            return None;
        }
        // Several lines with no branch at all are names (`tree -i`), not a tree.
        if entries == 0 && roots > 1 {
            return None;
        }
        depths.push(None);
        Some(Tree { lines: lines.to_vec(), depths, indented: indented && entries > 0 })
    }

    fn normal(&self, t: &Tree) -> Vec<String> {
        if !t.indented {
            return t.lines.clone();
        }
        t.lines
            .iter()
            .zip(&t.depths)
            .map(|(line, depth)| match depth {
                Some(d) if *d > 0 => format!("{}{}", "  ".repeat(*d), entry_name(line)),
                _ => line.clone(),
            })
            .collect()
    }

    fn ultra(&self, t: &Tree) -> Vec<String> {
        let n = t.lines.len();
        let mut out = Vec::new();
        let mut files = 0;
        let mut hidden_files = 0;
        // Every line but the summary, which is the last line.
        for i in 0..n - 1 {
            let Some(d) = t.depths[i] else { continue };
            if d == 0 {
                out.push(t.lines[i].clone());
                continue;
            }
            if d > ULTRA_DEPTH {
                continue;
            }
            // Direct children: the entries after it at depth d+1, up to the next
            // line at depth d or less (a root or a deeper-to-shallower step ends it).
            let mut children = 0;
            for dj in &t.depths[i + 1..n - 1] {
                match dj {
                    Some(dj) if *dj == d + 1 => children += 1,
                    Some(dj) if *dj <= d => break,
                    _ => {}
                }
            }
            // Indented by depth, so under its root (two spaces per level, as Normal does).
            let indent = "  ".repeat(d);
            let name = entry_name(&t.lines[i]);
            if children > 0 {
                // `tree -F` already ends a directory name in `/`: no second one.
                let slash = if name.ends_with('/') { "" } else { "/" };
                out.push(format!("{indent}{name}{slash} ({children})"));
            } else if files < ULTRA_FILES {
                out.push(format!("{indent}{name}"));
                files += 1;
            } else {
                hidden_files += 1;
            }
        }
        if hidden_files > 0 {
            out.push(more_counted(hidden_files, "more file", "more files"));
        }
        out.push(t.lines[n - 1].clone());
        out
    }

    /// The facts are the structure of the listing: each root, each entry with its
    /// depth, whether it is the last child, and its name. The charset and the
    /// spacing are not facts, since the layout does not carry them.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let items = match self.parse("tree", &cleaned) {
            Some(t) => t
                .lines
                .iter()
                .zip(&t.depths)
                .map(|(line, depth)| match depth {
                    Some(d) if *d > 0 => (Some(*d), entry_name(line).to_string()),
                    _ => (*depth, line.clone()),
                })
                .collect(),
            None => decode_normal(&cleaned)?,
        };
        Some(facts_of(&items))
    }
}

/// `3 directories, 7 files`, `1 directory, 0 files`, `0 directories, 1 file`, or
/// `4 directories` alone (`-d` prints no file count).
fn is_summary(l: &str) -> bool {
    let mut words = l.split(' ');
    let n = words.next().and_then(|w| w.parse::<usize>().ok());
    let dirs = words.next().is_some_and(|w| w.starts_with("director"));
    let counted = l.ends_with(" directories") || l.ends_with(" directory") || l.contains(" file");
    n.is_some() && dirs && counted
}

/// The index of the first branch marker in `chars`, with its column in characters.
fn marker_at(line: &str) -> Option<usize> {
    let chars: Vec<char> = line.chars().collect();
    (0..chars.len()).find(|&i| is_marker(&chars, i))
}

/// The name of an entry: the text after its branch marker (`├── ` or `|-- `).
fn entry_name(line: &str) -> &str {
    let chars: Vec<char> = line.chars().collect();
    let Some(at) = (0..chars.len()).find(|&i| is_marker(&chars, i)) else {
        return line;
    };
    // The marker is four characters, `├── ` or `|-- `.
    let start: usize = chars[..at + 4].iter().map(|c| c.len_utf8()).sum();
    &line[start..]
}

/// `-f` prints the path: a `/` in the name before its end (`-F` adds one at the
/// end of a directory name, and a symlink's target follows ` -> `).
fn is_full_path(name: &str) -> bool {
    let shown = name.split(" -> ").next().unwrap_or(name);
    shown.trim_end_matches('/').contains('/')
}

/// The depth of an entry line: its marker starts at column four times (depth - 1),
/// after `│`/`|` and space (or no-break space) prefixes. The marker is `├── ` or `└── `
/// (UTF-8 output) or `|-- ` or `` `-- `` (the ASCII output of a non-UTF-8 locale).
fn depth_of(line: &str) -> Option<usize> {
    let chars: Vec<char> = line.chars().collect();
    let at = (0..chars.len()).find(|&i| is_marker(&chars, i))?;
    // Some tree builds indent the unicode layout with no-break spaces (U+00A0).
    if at % 4 != 0 || !chars[..at].iter().all(|c| matches!(c, ' ' | '\u{a0}' | '│' | '|')) {
        return None;
    }
    Some(at / 4 + 1)
}

fn is_marker(chars: &[char], i: usize) -> bool {
    let rest = |a: char, b: char| chars.get(i + 1) == Some(&a) && chars.get(i + 2) == Some(&b) && chars.get(i + 3) == Some(&' ');
    match chars[i] {
        '├' | '└' => rest('─', '─'),
        '|' | '`' => rest('-', '-'),
        _ => false,
    }
}

/// Reads the Normal layout back into (depth, name) items: a line with leading
/// spaces is an entry at half its indentation (an odd count is not this layout), a
/// line without is a root, and the blank lines and the summary keep their text.
fn decode_normal(lines: &[String]) -> Option<Vec<(Option<usize>, String)>> {
    let (last, body) = lines.split_last()?;
    if !is_summary(last) {
        return None;
    }
    let mut items = Vec::with_capacity(lines.len());
    for line in body {
        if line.is_empty() {
            items.push((None, line.clone()));
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        if indent == 0 {
            items.push((Some(0), line.clone()));
        } else if indent % 2 == 0 {
            items.push((Some(indent / 2), line.trim_start_matches(' ').to_string()));
        } else {
            return None;
        }
    }
    items.push((None, last.clone()));
    Some(items)
}

/// One fact per line: roots and the blank and summary lines by their text; an entry
/// by its depth, whether it is the last child at its depth, and its name.
fn facts_of(items: &[(Option<usize>, String)]) -> Facts {
    let depths: Vec<Option<usize>> = items.iter().map(|(d, _)| *d).collect();
    items
        .iter()
        .enumerate()
        .map(|(i, (depth, name))| match depth {
            Some(0) => format!("root|{name}"),
            Some(d) => format!("entry|{d}|{}|{name}", is_last(&depths, i, *d)),
            None => format!("line|{name}"),
        })
        .collect()
}

/// Whether the entry at `i` is the last child at depth `d`: no later entry at `d`
/// before the depth drops below `d` (a root, or the end of the listing).
fn is_last(depths: &[Option<usize>], i: usize, d: usize) -> bool {
    for dj in &depths[i + 1..] {
        match dj {
            Some(x) if *x == d => return false,
            Some(x) if *x < d => return true,
            _ => {}
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    const TREE: &[&str] = &[
        ".",
        "├── Cargo.toml",
        "├── src",
        "│   ├── lib.rs",
        "│   └── deep",
        "│       └── too_deep.rs",
        "└── README.md",
        "",
        "2 directories, 4 files",
    ];

    #[test]
    fn depths_follow_the_branch_columns() {
        let t = TreeView.parse("tree", &v(TREE)).unwrap();
        assert_eq!(t.depths[1], Some(1));
        assert_eq!(t.depths[3], Some(2));
        assert_eq!(t.depths[5], Some(3));
    }

    #[test]
    fn normal_is_the_indentation_and_ultra_drops_the_third_level() {
        let t = TreeView.parse("tree", &v(TREE)).unwrap();
        assert_eq!(
            TreeView.normal(&t),
            v(&[
                ".",
                "  Cargo.toml",
                "  src",
                "    lib.rs",
                "    deep",
                "      too_deep.rs",
                "  README.md",
                "",
                "2 directories, 4 files",
            ])
        );
        let ultra = TreeView.ultra(&t);
        assert!(!ultra.iter().any(|l| l.contains("too_deep")));
        // `deep` is a directory whose one child is below depth two: `deep/ (1)`.
        assert!(ultra.iter().any(|l| l == "    deep/ (1)"), "{ultra:?}");
        assert_eq!(ultra.last().unwrap(), "2 directories, 4 files");
    }

    #[test]
    fn a_depth_cut_directory_keeps_its_slash_in_ultra() {
        // T-301 #6 (guard): `tree -F` ends a directory name in `/`; a directory at the depth cut
        // (no listed children) and one with children both keep it.
        let lines = v(&[".", "├── src/", "│   ├── commands/", "│   └── lib.rs", "└── empty/", "", "2 directories, 1 file"]);
        let t = TreeView.parse("tree -F -L 2 .", &lines).unwrap();
        assert_eq!(
            TreeView.ultra(&t),
            v(&[".", "  src/ (2)", "    commands/", "    lib.rs", "  empty/", "2 directories, 1 file"])
        );
    }

    #[test]
    fn ultra_lists_at_most_thirty_file_names_and_counts_the_rest() {
        let mut lines = vec![".".to_string()];
        lines.extend((0..35).map(|i| format!("├── f{i:02}")));
        lines.push(String::new());
        lines.push("0 directories, 35 files".to_string());
        let t = TreeView.parse("tree", &lines).unwrap();
        let ultra = TreeView.ultra(&t);
        assert_eq!(ultra.iter().filter(|l| l.trim_start().starts_with('f')).count(), 30);
        assert!(ultra.iter().any(|l| l == "+5 more files"), "{ultra:?}");
        assert_eq!(ultra.last().unwrap(), "0 directories, 35 files");
    }

    #[test]
    fn a_listing_without_a_summary_is_not_parsed() {
        assert!(TreeView.parse("tree", &v(&[".", "├── a"])).is_none());
        assert!(for_command("tree -L 2").unwrap().render("tree -L 2", &v(&["x"]), Level::Normal).is_none());
    }

    #[test]
    fn a_listing_with_no_branch_is_not_a_tree() {
        // `tree -i`: several names without connectors.
        assert!(TreeView.parse("tree", &v(&[".", "src", "Cargo.toml", "", "1 directory, 1 file"])).is_none());
    }

    #[test]
    fn a_name_starting_with_a_space_or_a_full_path_keeps_the_listing() {
        let lead = v(&[".", "├──  lead.txt", "", "0 directories, 1 file"]);
        let t = TreeView.parse("tree", &lead).unwrap();
        assert!(!t.indented);
        assert_eq!(TreeView.normal(&t), lead);
        let full = v(&[".", "├── ./Cargo.toml", "", "0 directories, 1 file"]);
        let t = TreeView.parse("tree", &full).unwrap();
        assert_eq!(TreeView.normal(&t), full);
        // Ultra still reads the full paths, as it did before.
        assert!(!TreeView.ultra(&t).is_empty());
        // `-F` adds a trailing slash to a directory: still a name, not a path.
        assert!(TreeView.parse("tree", &v(&[".", "├── src/", "", "1 directory, 0 files"])).unwrap().indented);
    }

    #[test]
    fn several_roots_are_each_kept_and_their_entries_indented() {
        let lines = v(&["src", "├── a.rs", "└── b.rs", "", "tests", "└── c.rs", "", "2 directories, 3 files"]);
        let t = TreeView.parse("tree", &lines).unwrap();
        assert_eq!(
            TreeView.normal(&t),
            v(&["src", "  a.rs", "  b.rs", "", "tests", "  c.rs", "", "2 directories, 3 files"])
        );
    }

    #[test]
    fn a_symlink_keeps_its_target() {
        let t = TreeView.parse("tree", &v(&[".", "└── link -> Cargo.toml", "", "0 directories, 1 file"])).unwrap();
        assert_eq!(TreeView.normal(&t)[1], "  link -> Cargo.toml");
    }

    #[test]
    fn the_facts_do_not_depend_on_the_charset() {
        let utf8 = v(&[".", "├── a", "│   └── b", "└── c", "", "1 directory, 2 files"]);
        let ascii = v(&[".", "|-- a", "|   `-- b", "`-- c", "", "1 directory, 2 files"]);
        let f = TreeView.facts(&utf8).unwrap();
        assert_eq!(f, TreeView.facts(&ascii).unwrap());
        assert_eq!(f, TreeView.facts(&TreeView.normal(&TreeView.parse("tree", &utf8).unwrap())).unwrap());
    }
}
