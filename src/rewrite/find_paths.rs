//! `find` (`docs/command-formats.md` section 2.4): one path per line.
//!
//! The parser reads every line as a path. A line with a leading space, a
//! `find: ...` error, or an empty line in the middle is not understood: `None`.
//!
//! Normal: the paths grouped by directory, the directories in the order they first
//! appear, each a heading `dir/` (or `.` for a path with no directory) and its leaf
//! names indented by two spaces. Every path is kept.
//!
//! Ultra: `N paths`, the first 30 paths, then the five directories with the most
//! paths as `dir (count)`.

use super::columns::{counted, more_marker};
use super::paths::{is_program};
use std::collections::BTreeMap;

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const ULTRA_PATHS: usize = 30;
const ULTRA_DIRS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub paths: Vec<String>,
}

pub struct FindPaths;

impl Rewriter for FindPaths {
    type Model = Paths;

    fn name(&self) -> &'static str {
        "find_paths"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "find"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Paths> {
        let mut paths = Vec::with_capacity(lines.len());
        for l in lines {
            if l.is_empty() || l.starts_with(' ') || l.starts_with("find: ") {
                return None;
            }
            paths.push(l.clone());
        }
        if paths.is_empty() {
            return None;
        }
        Some(Paths { paths })
    }

    fn normal(&self, p: &Paths) -> Vec<String> {
        // A group is a directory with its leaves, or a path with no slash: a line of
        // its own, never merged with a directory of the same name.
        let mut groups: Vec<(String, Option<Vec<String>>)> = Vec::new();
        for path in &p.paths {
            if !path.contains('/') {
                groups.push((path.clone(), None));
                continue;
            }
            let (dir, leaf) = split(path);
            match groups.iter_mut().find(|(d, leaves)| leaves.is_some() && *d == dir) {
                Some((_, Some(leaves))) => leaves.push(leaf),
                _ => groups.push((dir, Some(vec![leaf]))),
            }
        }
        let mut out: Vec<String> = Vec::new();
        for (name, leaves) in groups {
            match leaves {
                None => out.push(name),
                Some(leaves) => {
                    out.push(format!("{name}/"));
                    out.extend(leaves.into_iter().map(|l| format!("  {l}")));
                }
            }
        }
        out
    }

    fn ultra(&self, p: &Paths) -> Vec<String> {
        let mut out = vec![counted(p.paths.len(), "path", "paths")];
        out.extend(p.paths.iter().take(ULTRA_PATHS).cloned());
        if p.paths.len() > ULTRA_PATHS {
            out.push(more_marker(p.paths.len() - ULTRA_PATHS));
        }
        let mut per_dir: BTreeMap<String, usize> = BTreeMap::new();
        for path in &p.paths {
            *per_dir.entry(split(path).0).or_insert(0) += 1;
        }
        let mut ranked: Vec<(String, usize)> = per_dir.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let busy: Vec<String> = ranked.iter().take(ULTRA_DIRS).map(|(d, n)| format!("{d} ({n})")).collect();
        if !busy.is_empty() {
            out.push(format!("dirs: {}", busy.join(", ")));
        }
        out
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let paths = match self.parse("find", &cleaned) {
            Some(p) => p.paths,
            None => decode_normal(&cleaned)?,
        };
        Some(paths.into_iter().map(|p| format!("path:{p}")).collect())
    }
}

/// `./src/a.rs` → (`./src`, `a.rs`); `./Cargo.toml` → (`.`, `Cargo.toml`); a path
/// with no slash is a directory of its own, with an empty leaf.
fn split(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(0) => ("/".to_string(), path[1..].to_string()),
        Some(i) => (path[..i].to_string(), path[i + 1..].to_string()),
        None => (path.to_string(), String::new()),
    }
}

/// The Normal layout read back: a heading `dir/` (or a lone path), then leaves.
fn decode_normal(lines: &[String]) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    let mut dir: Option<String> = None;
    for l in lines {
        if let Some(leaf) = l.strip_prefix("  ") {
            let d = dir.clone()?;
            paths.push(join(&d, leaf));
        } else if let Some(d) = l.strip_suffix('/') {
            dir = Some(d.to_string());
        } else {
            paths.push(l.clone());
            dir = None;
        }
    }
    (!paths.is_empty()).then_some(paths)
}

fn join(dir: &str, leaf: &str) -> String {
    if dir == "/" {
        format!("/{leaf}")
    } else {
        format!("{dir}/{leaf}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn normal_groups_by_directory_in_first_appearance_order() {
        let p = FindPaths.parse("find .", &v(&["./a.rs", "./src/x.rs", "./src/y.rs", "./b.md"])).unwrap();
        assert_eq!(FindPaths.normal(&p), v(&["./", "  a.rs", "  b.md", "./src/", "  x.rs", "  y.rs"]));
    }

    #[test]
    fn the_normal_layout_reads_back_to_the_same_paths() {
        // Grouping changes the order of the lines, so the paths are compared as sets.
        let raw = v(&["./a.rs", "./src/x.rs", "./src/y.rs", "./b.md"]);
        let p = FindPaths.parse("find .", &raw).unwrap();
        let mut back = decode_normal(&FindPaths.normal(&p)).unwrap();
        back.sort();
        let mut want = raw.clone();
        want.sort();
        assert_eq!(back, want);
    }

    #[test]
    fn ultra_counts_the_paths_and_names_the_busiest_directories() {
        let raw: Vec<String> = (0..40).map(|i| format!("./src/f{i}.rs")).chain(std::iter::once("./Cargo.toml".to_string())).collect();
        let p = FindPaths.parse("find .", &raw).unwrap();
        let out = FindPaths.ultra(&p);
        assert_eq!(out[0], "41 paths");
        assert_eq!(out[31], "+11 more");
        assert_eq!(out.last().unwrap(), "dirs: ./src (40), . (1)");
    }

    #[test]
    fn errors_and_indented_lines_are_not_parsed() {
        assert!(FindPaths.parse("find /root", &v(&["find: '/root': Permission denied"])).is_none());
        assert!(FindPaths.parse("find .", &v(&["  indented"])).is_none());
    }

    #[test]
    fn split_and_join_are_inverse_for_nested_and_root_paths() {
        assert_eq!(split("/etc/hosts"), ("/etc".to_string(), "hosts".to_string()));
        assert_eq!(join("/", "etc"), "/etc");
        assert_eq!(join("./src", "a.rs"), "./src/a.rs");
    }
}
