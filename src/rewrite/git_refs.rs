//! `git branch`, `git stash list` and `git tag` (`docs/command-formats.md`
//! section 2.3).
//!
//! The three listings are read from their lines: a branch list is `* name` for the
//! current branch (or `* (HEAD detached at sha)`) and `  name` for the others; a
//! stash list is `stash@{N}: ...`; a tag list is one name per line.
//!
//! Normal: the lines verbatim (the listing is already one entry per line, and the
//! tracking text stays). Ultra: `main | 4 branches: feat/x, feat/y, remotes/origin/main`
//! (the current branch, the count, the names, at most 20 then `+N more`);
//! `2 stashes` and the first ten stash lines; `2 tags: v1.0 v1.1` and at most ten
//! names.

use super::columns::{counted, more_marker};
use crate::rewrite::{Facts, Level, Rewriter};
use crate::strategies::normal;

use super::git_common::{capped, subcommand};

const ULTRA_NAMES: usize = 20;
const ULTRA_STASHES: usize = 10;
const ULTRA_TAGS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Branches,
    /// `git branch -v` / `-vv`: every row is `marker name  commit-id ...`.
    Verbose,
    Stashes,
    Tags,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub kind: Kind,
    /// The lines as printed.
    pub lines: Vec<String>,
}

pub struct GitRefs;

impl Rewriter for GitRefs {
    type Model = Model;

    fn name(&self) -> &'static str {
        "git_refs"
    }

    /// `git branch ...`, `git tag` (a listing: no arguments, or `-l`/`--list`), and
    /// `git stash list`.
    fn matches(&self, cmd: &str) -> bool {
        match subcommand(cmd) {
            Some((sub, args)) => match sub.as_str() {
                "branch" => is_branch_listing(&args),
                "tag" => true,
                "stash" => args.first().is_some_and(|a| a == "list"),
                _ => false,
            },
            None => false,
        }
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Model> {
        let kind = match subcommand(cmd)?.0.as_str() {
            "branch" => Kind::Branches,
            "tag" => Kind::Tags,
            "stash" => Kind::Stashes,
            _ => return None,
        };
        let lines: Vec<String> = lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
        // `-v` / `-vv`: every row is a name and a commit id; the padding after the name is the layout.
        let kind = if kind == Kind::Branches && lines.iter().all(|l| verbose_parts(l).is_some()) { Kind::Verbose } else { kind };
        let ok = lines.iter().all(|l| match kind {
            Kind::Branches => branch_line(l),
            Kind::Verbose => true,
            Kind::Stashes => l.starts_with("stash@{"),
            Kind::Tags => !l.is_empty() && !l.contains(' '),
        });
        ok.then_some(Model { kind, lines })
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        match m.kind {
            // Every row parsed in `parse`, so none is dropped: the padding after the name becomes one space.
            Kind::Verbose => m.lines.iter().filter_map(|l| verbose_parts(l)).map(|(marker, name, rest)| format!("{marker}{name} {rest}")).collect(),
            _ => m.lines.clone(),
        }
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        match m.kind {
            Kind::Branches => ultra_branches(&m.lines),
            Kind::Verbose => crate::rewrite::generic::render(&m.lines, Level::Ultra),
            Kind::Stashes => {
                let (kept, more) = capped(&m.lines, ULTRA_STASHES);
                let mut out = vec![counted(m.lines.len(), "stash", "stashes")];
                out.extend(kept);
                if more > 0 {
                    out.push(more_marker(more));
                }
                out
            }
            Kind::Tags => {
                let (kept, more) = capped(&m.lines, ULTRA_TAGS);
                let mut head = format!("{}:", counted(m.lines.len(), "tag", "tags"));
                for t in &kept {
                    head.push(' ');
                    head.push_str(t);
                }
                if more > 0 {
                    head.push_str(&format!(" {}", more_marker(more)));
                }
                vec![head]
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let lines: Vec<String> = cleaned.into_iter().filter(|l| !l.trim().is_empty()).collect();
        let kind = if lines.iter().all(|l| l.starts_with("stash@{")) && !lines.is_empty() {
            Kind::Stashes
        } else if !lines.is_empty() && lines.iter().all(|l| verbose_parts(l).is_some()) {
            Kind::Verbose
        } else if lines.iter().all(|l| branch_line(l)) && lines.iter().any(|l| l.starts_with("* ") || l.starts_with("+ ") || l.starts_with("  ")) {
            Kind::Branches
        } else if lines.iter().all(|l| !l.contains(' ')) {
            Kind::Tags
        } else {
            return None;
        };
        let model = Model { kind, lines };
        Some(facts_of(&model))
    }
}

/// `git branch` with no name to create and no flag that changes a branch: a
/// listing (`-a`, `-r`, `-v`, `--list`, `--show-current`, ...).
fn is_branch_listing(args: &[String]) -> bool {
    const CHANGES: [&str; 12] = [
        "-d", "-D", "--delete", "-m", "-M", "--move", "-c", "-C", "--copy", "-f", "--force", "-u",
    ];
    args.iter().all(|a| a.starts_with('-') && !CHANGES.contains(&a.as_str()) && !a.starts_with("--set-upstream") && !a.starts_with("--unset-upstream") && !a.starts_with("--edit-description") && !a.starts_with("--create-reflog"))
}

/// `* main`, `  feat/x`, `+ wt` (checked out in another worktree), `* (HEAD detached at 17eb8ae)`,
/// `  remotes/origin/HEAD -> origin/main`.
fn branch_line(l: &str) -> bool {
    let body = match l.strip_prefix("* ").or_else(|| l.strip_prefix("+ ")).or_else(|| l.strip_prefix("  ")) {
        Some(b) => b,
        None => return false,
    };
    if body.is_empty() {
        return false;
    }
    if body.starts_with("(HEAD detached at ") {
        return body.ends_with(')');
    }
    body.split(" -> ").all(|name| !name.is_empty() && !name.contains(' '))
}

/// A `git branch -v` row: the two-character marker (`* `, `+ ` or two spaces), the
/// name (no space), the padding, then the commit id (7 to 40 hex digits) and the rest
/// of the line. Returns (marker, name, the rest from the commit id).
fn verbose_parts(l: &str) -> Option<(&str, &str, &str)> {
    let marker = l.get(..2)?;
    if !matches!(marker, "* " | "  " | "+ ") {
        return None;
    }
    let body = &l[2..];
    let name_end = body.find(' ')?;
    let name = &body[..name_end];
    if name.is_empty() {
        return None;
    }
    let rest = body[name_end..].trim_start_matches(' ');
    let sha = &rest[..rest.find(' ').unwrap_or(rest.len())];
    if !(7..=40).contains(&sha.len()) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((marker, name, rest))
}

fn ultra_branches(lines: &[String]) -> Vec<String> {
    let current = lines.iter().find(|l| l.starts_with("* ")).map(|l| l[2..].to_string());
    let others: Vec<String> = lines
        .iter()
        .filter(|l| !l.starts_with("* "))
        .map(|l| l[2..].to_string())
        .collect();
    let head = match current {
        Some(c) if c.starts_with("(HEAD detached at ") => {
            let sha = c.trim_start_matches("(HEAD detached at ").trim_end_matches(')');
            format!("HEAD@{}", super::git_common::short(sha))
        }
        Some(c) => c,
        None => "(none)".to_string(),
    };
    let (kept, more) = capped(&others, ULTRA_NAMES);
    let mut line = format!("{head} | {}", counted(lines.len(), "branch", "branches"));
    if !kept.is_empty() {
        line.push_str(": ");
        line.push_str(&kept.join(", "));
    }
    if more > 0 {
        line.push_str(&format!(", {}", more_marker(more)));
    }
    vec![line]
}

fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    let tag = match m.kind {
        Kind::Branches => "branch",
        Kind::Verbose => "verbose",
        Kind::Stashes => "stash",
        Kind::Tags => "tag",
    };
    for l in &m.lines {
        if m.kind == Kind::Verbose {
            // The padding is not a fact: the marker, then the words of the row in order.
            let words: Vec<&str> = l[2..].split_whitespace().collect();
            f.insert(format!("{tag}:{}{}", &l[..1], words.join(" ")));
        } else {
            f.insert(format!("{tag}:{l}"));
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn branch_listing_is_verbatim_in_normal_and_summarised_in_ultra() {
        let raw = v(&["  feat/x", "  feat/y", "* main", "  remotes/origin/main"]);
        let m = GitRefs.parse("git branch -a", &raw).unwrap();
        assert_eq!(GitRefs.normal(&m), raw);
        assert_eq!(GitRefs.ultra(&m), v(&["main | 4 branches: feat/x, feat/y, remotes/origin/main"]));
    }

    #[test]
    fn detached_branch_and_one_branch() {
        let raw = v(&["* (HEAD detached at 17eb8ae)", "  main"]);
        let m = GitRefs.parse("git branch", &raw).unwrap();
        assert_eq!(GitRefs.ultra(&m), v(&["HEAD@17eb8ae | 2 branches: main"]));
        let one = GitRefs.parse("git branch", &v(&["* main"])).unwrap();
        assert_eq!(GitRefs.ultra(&one), v(&["main | 1 branch"]));
    }

    #[test]
    fn stash_list_counts_and_caps_at_ten() {
        let raw = v(&["stash@{0}: On main: wip two", "stash@{1}: On main: wip one"]);
        let m = GitRefs.parse("git stash list", &raw).unwrap();
        assert_eq!(GitRefs.normal(&m), raw);
        assert_eq!(GitRefs.ultra(&m)[0], "2 stashes");
        let many: Vec<String> = (0..12).map(|i| format!("stash@{{{i}}}: On main: w{i}")).collect();
        let big = GitRefs.parse("git stash list", &many).unwrap();
        let out = GitRefs.ultra(&big);
        assert_eq!(out.len(), 12);
        assert_eq!(out.last().unwrap(), "+2 more");
    }

    #[test]
    fn a_worktree_row_with_the_plus_marker_is_a_branch_row() {
        // T-301: `+ name` marks a branch checked out in another worktree; it is read like `  name`.
        let raw = v(&["  feat/x", "+ wt-branch", "* main"]);
        let m = GitRefs.parse("git branch", &raw).expect("the + marker is a branch row");
        assert_eq!(GitRefs.ultra(&m), v(&["main | 3 branches: feat/x, wt-branch"]));
    }

    #[test]
    fn tag_list_is_one_line_in_ultra_with_its_names() {
        let raw = v(&["v1.0", "v1.1"]);
        let m = GitRefs.parse("git tag", &raw).unwrap();
        assert_eq!(GitRefs.ultra(&m), v(&["2 tags: v1.0 v1.1"]));
    }

    #[test]
    fn only_listings_match_and_garbage_is_not_parsed() {
        assert!(GitRefs.matches("git branch -a"));
        assert!(GitRefs.matches("git tag"));
        assert!(GitRefs.matches("git stash list"));
        assert!(!GitRefs.matches("git stash push -m wip"));
        assert!(!GitRefs.matches("git branch -d feat"));
        assert!(GitRefs.parse("git branch", &v(&["error: branch 'x' not found."])).is_none());
        assert!(GitRefs.parse("git tag", &v(&["two words"])).is_none());
    }

    #[test]
    fn facts_read_the_normal_layout_the_same_as_the_raw_one() {
        let raw = v(&["  feat/x", "* main"]);
        assert_eq!(GitRefs.facts(&raw), GitRefs.facts(&GitRefs.normal(&GitRefs.parse("git branch", &raw).unwrap())));
        assert!(GitRefs.facts(&v(&["hello world"])).is_none());
    }
}
