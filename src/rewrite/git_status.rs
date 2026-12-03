//! `git status`, long form (`docs/command-formats.md` section 2.3).
//!
//! The parser reads the head (`On branch X`, `HEAD detached at SHA`, or a rebase
//! in progress), the tracking sentence, the sections (`Changes to be committed`,
//! `Changes not staged for commit`, `Untracked files`, `Unmerged paths`) with their
//! tab-indented entries, and the footer sentences. Hint lines (`  (use ...)`) are
//! not facts and are dropped. Anything else is not understood: `None`.
//!
//! Normal: `branch: main (ahead 2, behind 1 of origin/main)`, a `rebase:` line when
//! a rebase is in progress, then the sections `staged:`, `unstaged:`,
//! `untracked:`, `conflicted:`, each entry as its two-letter code and path, then
//! the footers verbatim.
//!
//! Ultra: one header line (`main ↑2 ↓1 | staged 3 | unstaged 5 | untracked 2`,
//! zero counters dropped, `main clean` for a clean tree), then the paths of the
//! conflicted files only.

use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    /// A detached HEAD and its short id.
    Detached(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tracking {
    pub ahead: usize,
    pub behind: usize,
}

/// One path of a section: the two-letter code (`M `, ` M`, `??`, `UU`, ...) and
/// the path (`a.txt -> b.txt` for a rename).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub code: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    pub head: Option<Head>,
    /// `Some` when the branch tracks an upstream; `upstream` is its name.
    pub upstream: Option<String>,
    pub tracking: Tracking,
    /// No commit on the branch yet.
    pub unborn: bool,
    /// `(onto, branch)` when a rebase is in progress.
    pub rebase: Option<(String, String)>,
    pub staged: Vec<Entry>,
    pub unstaged: Vec<Entry>,
    pub untracked: Vec<Entry>,
    pub conflicted: Vec<Entry>,
    /// Footer sentences such as `nothing to commit, working tree clean`.
    pub footer: Vec<String>,
}

pub struct GitStatus;

impl Rewriter for GitStatus {
    type Model = Model;

    fn name(&self) -> &'static str {
        "git_status"
    }

    fn matches(&self, cmd: &str) -> bool {
        super::git_common::is_sub(cmd, "status")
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
        let model = if is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            parse_raw(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

// ── Raw parser ───────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Staged,
    Unstaged,
    Untracked,
    Conflicted,
}

/// The two-letter code of a section entry's label, e.g. `modified` in the staged
/// section is `M `. `None` for a label the section does not have.
fn code_of(section: Section, label: &str) -> Option<&'static str> {
    Some(match (section, label) {
        (Section::Staged, "modified") => "M ",
        (Section::Staged, "deleted") => "D ",
        (Section::Staged, "new file") => "A ",
        (Section::Staged, "renamed") => "R ",
        (Section::Staged, "typechange") => "T ",
        (Section::Staged, "copied") => "C ",
        (Section::Unstaged, "modified") => " M",
        (Section::Unstaged, "deleted") => " D",
        (Section::Unstaged, "typechange") => " T",
        (Section::Conflicted, "both modified") => "UU",
        (Section::Conflicted, "both added") => "AA",
        (Section::Conflicted, "both deleted") => "DD",
        (Section::Conflicted, "deleted by us") => "DU",
        (Section::Conflicted, "deleted by them") => "UD",
        (Section::Conflicted, "added by us") => "AU",
        (Section::Conflicted, "added by them") => "UA",
        _ => return None,
    })
}

fn section_header(line: &str) -> Option<Section> {
    Some(match line {
        "Changes to be committed:" => Section::Staged,
        "Changes not staged for commit:" => Section::Unstaged,
        "Untracked files:" => Section::Untracked,
        "Unmerged paths:" => Section::Conflicted,
        _ => return None,
    })
}

fn is_footer(line: &str) -> bool {
    line.starts_with("nothing to commit")
        || line.starts_with("nothing added to commit")
        || line.starts_with("no changes added to commit")
}

/// The text between the first and the last single quote: `origin/main` in
/// `'origin/main'`.
fn quoted(s: &str) -> Option<&str> {
    let first = s.find('\'')?;
    let last = s.rfind('\'')?;
    (last > first).then(|| &s[first + 1..last])
}

/// Reads `N commit` or `N commits` (the count, and whether a word follows).
fn count_commits(s: &str) -> Option<usize> {
    s.split_whitespace().next()?.parse().ok()
}

fn parse_entry(section: Section, line: &str) -> Option<Entry> {
    let body = line.strip_prefix('\t')?;
    if section == Section::Untracked {
        return Some(Entry { code: "??".into(), path: body.to_string() });
    }
    let (label, path) = body.split_once(':')?;
    let code = code_of(section, label.trim())?;
    Some(Entry { code: code.into(), path: path.trim().to_string() })
}

fn parse_raw(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let start = lines.iter().position(|l| !l.trim().is_empty())?;
    let first = &lines[start];
    let mut i = start + 1;
    if let Some(branch) = first.strip_prefix("On branch ") {
        m.head = Some(Head::Branch(branch.trim().to_string()));
    } else if let Some(sha) = first.strip_prefix("HEAD detached at ") {
        m.head = Some(Head::Detached(sha.trim().to_string()));
    } else if let Some(onto) = first.strip_prefix("rebase in progress; onto ") {
        // The next line names the branch being rebased.
        let onto = onto.trim();
        let rest = lines.get(i)?.strip_prefix("You are currently rebasing branch '")?;
        let branch = rest.strip_suffix(&format!("' on '{onto}'."))?;
        m.rebase = Some((onto.to_string(), branch.to_string()));
        m.head = Some(Head::Branch(branch.to_string()));
        i += 1;
    } else {
        return None;
    }
    let mut section: Option<Section> = None;
    while i < lines.len() {
        let line = &lines[i];
        i += 1;
        if line.trim().is_empty() || line.starts_with("  (") {
            continue; // blank, or a hint: not a fact
        }
        if let Some(s) = section.filter(|_| line.starts_with('\t')) {
            m.push_entry(s, parse_entry(s, line)?);
            continue;
        }
        if let Some(s) = section_header(line) {
            section = Some(s);
            continue;
        }
        if line == "No commits yet" {
            m.unborn = true;
            continue;
        }
        if line == "You have unmerged paths." {
            continue; // implied by the conflicted entries
        }
        if let Some(rest) = line.strip_prefix("Your branch ") {
            // A diverged sentence spans two lines: its counts come next.
            let next = lines.get(i).map(String::as_str);
            parse_tracking(&mut m, rest, next)?;
            if rest.contains("have diverged") {
                i += 1;
            }
            continue;
        }
        if is_footer(line) {
            m.footer.push(line.clone());
            continue;
        }
        return None;
    }
    Some(m)
}

/// The tracking sentence after `Your branch `. A diverged branch prints its
/// counts on the following line, which the caller passes as `next`.
fn parse_tracking(m: &mut Model, rest: &str, next: Option<&str>) -> Option<()> {
    if let Some(r) = rest.strip_prefix("is up to date with ") {
        m.upstream = Some(quoted(r)?.to_string());
        m.tracking = Tracking::default();
    } else if let Some(r) = rest.strip_prefix("is ahead of ") {
        let up = quoted(r)?;
        let after = r.split(" by ").nth(1)?;
        m.upstream = Some(up.to_string());
        m.tracking = Tracking { ahead: count_commits(after)?, behind: 0 };
    } else if let Some(r) = rest.strip_prefix("is behind ") {
        let up = quoted(r)?;
        let after = r.split(" by ").nth(1)?;
        m.upstream = Some(up.to_string());
        m.tracking = Tracking { ahead: 0, behind: count_commits(after)? };
    } else if let Some(r) = rest.strip_prefix("and ") {
        // `and 'origin/main' have diverged,` then `and have 2 and 1 different ...`.
        let up = quoted(r)?;
        let counts = next?.strip_prefix("and have ")?;
        let mut parts = counts.split_whitespace();
        let ahead: usize = parts.next()?.parse().ok()?;
        if parts.next()? != "and" {
            return None;
        }
        let behind: usize = parts.next()?.parse().ok()?;
        m.upstream = Some(up.to_string());
        m.tracking = Tracking { ahead, behind };
    } else {
        return None;
    }
    Some(())
}

impl Model {
    fn push_entry(&mut self, section: Section, e: Entry) {
        match section {
            Section::Staged => self.staged.push(e),
            Section::Unstaged => self.unstaged.push(e),
            Section::Untracked => self.untracked.push(e),
            Section::Conflicted => self.conflicted.push(e),
        }
    }
}

// ── Normal ───────────────────────────────────────────────────────────────────

fn head_text(m: &Model) -> String {
    match &m.head {
        Some(Head::Branch(b)) => b.clone(),
        Some(Head::Detached(sha)) => format!("detached at {sha}"),
        None => "?".to_string(),
    }
}

fn normal_header(m: &Model) -> String {
    let mut s = format!("branch: {}", head_text(m));
    let mut inner = Vec::new();
    if let Some(up) = &m.upstream {
        if m.tracking == Tracking::default() {
            inner.push(format!("up to date with {up}"));
        } else {
            let mut parts = Vec::new();
            if m.tracking.ahead > 0 {
                parts.push(format!("ahead {}", m.tracking.ahead));
            }
            if m.tracking.behind > 0 {
                parts.push(format!("behind {}", m.tracking.behind));
            }
            inner.push(format!("{} of {up}", parts.join(", ")));
        }
    }
    if m.unborn {
        inner.push("no commits yet".to_string());
    }
    if !inner.is_empty() {
        s.push_str(&format!(" ({})", inner.join("; ")));
    }
    s
}

fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = vec![normal_header(m)];
    if let Some((onto, branch)) = &m.rebase {
        out.push(format!("rebase: in progress onto {onto} (branch {branch})"));
    }
    for (name, list) in [
        ("staged", &m.staged),
        ("unstaged", &m.unstaged),
        ("untracked", &m.untracked),
        ("conflicted", &m.conflicted),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push(format!("{name}:"));
        out.extend(list.iter().map(|e| format!("{} {}", e.code, e.path)));
    }
    out.extend(m.footer.iter().cloned());
    out
}

// ── Ultra ────────────────────────────────────────────────────────────────────

fn ultra_lines(m: &Model) -> Vec<String> {
    let name = match &m.head {
        Some(Head::Branch(b)) => b.clone(),
        Some(Head::Detached(sha)) => format!("HEAD@{}", super::git_common::short(sha)),
        None => "?".to_string(),
    };
    let mut head = name;
    if m.tracking.ahead > 0 {
        head.push_str(&format!(" ↑{}", m.tracking.ahead));
    }
    if m.tracking.behind > 0 {
        head.push_str(&format!(" ↓{}", m.tracking.behind));
    }
    if m.unborn {
        head.push_str(" (no commits)");
    }
    let mut parts: Vec<String> = Vec::new();
    for (word, n) in [
        ("conflicted", m.conflicted.len()),
        ("staged", m.staged.len()),
        ("unstaged", m.unstaged.len()),
        ("untracked", m.untracked.len()),
    ] {
        if n > 0 {
            parts.push(format!("{word} {n}"));
        }
    }
    let mut line = if parts.is_empty() {
        format!("{head} clean")
    } else {
        format!("{head} | {}", parts.join(" | "))
    };
    if let Some((onto, branch)) = &m.rebase {
        line.push_str(&format!(" | rebasing {branch} onto {onto}"));
    }
    let mut out = vec![line];
    out.extend(m.conflicted.iter().map(|e| format!("{} {}", e.code, e.path)));
    out
}

// ── Normal decoder (the facts oracle reads Normal back) ──────────────────────

fn is_normal_layout(lines: &[String]) -> bool {
    lines.iter().find(|l| !l.trim().is_empty()).is_some_and(|l| l.starts_with("branch: "))
}

fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    let mut it = lines.iter().filter(|l| !l.is_empty()).peekable();
    let header = it.next()?.strip_prefix("branch: ")?;
    let (head, inner) = match header.split_once(" (") {
        Some((h, rest)) => (h, Some(rest.strip_suffix(')')?)),
        None => (header, None),
    };
    m.head = Some(match head.strip_prefix("detached at ") {
        Some(sha) => Head::Detached(sha.to_string()),
        None => Head::Branch(head.to_string()),
    });
    if let Some(inner) = inner {
        for part in inner.split("; ") {
            if part == "no commits yet" {
                m.unborn = true;
            } else if let Some(up) = part.strip_prefix("up to date with ") {
                m.upstream = Some(up.to_string());
            } else if let Some((counts, up)) = part.rsplit_once(" of ") {
                m.upstream = Some(up.to_string());
                for c in counts.split(", ") {
                    if let Some(n) = c.strip_prefix("ahead ") {
                        m.tracking.ahead = n.parse().ok()?;
                    } else if let Some(n) = c.strip_prefix("behind ") {
                        m.tracking.behind = n.parse().ok()?;
                    } else {
                        return None;
                    }
                }
            } else {
                return None;
            }
        }
    }
    let mut section: Option<&str> = None;
    for line in it {
        if let Some(rest) = line.strip_prefix("rebase: in progress onto ") {
            let (onto, branch) = rest.split_once(" (branch ")?;
            m.rebase = Some((onto.to_string(), branch.strip_suffix(')')?.to_string()));
            continue;
        }
        if matches!(line.as_str(), "staged:" | "unstaged:" | "untracked:" | "conflicted:") {
            section = Some(match line.as_str() {
                "staged:" => "staged",
                "unstaged:" => "unstaged",
                "untracked:" => "untracked",
                _ => "conflicted",
            });
            continue;
        }
        let is_entry = section.is_some()
            && line.len() >= 4
            && line.is_char_boundary(2)
            && line.as_bytes()[2] == b' '
            && line[..2].bytes().all(|b| b" MADRCTU?!".contains(&b));
        if is_entry {
            let e = Entry { code: line[..2].to_string(), path: line[3..].to_string() };
            match section {
                Some("staged") => m.staged.push(e),
                Some("unstaged") => m.unstaged.push(e),
                Some("untracked") => m.untracked.push(e),
                _ => m.conflicted.push(e),
            }
            continue;
        }
        section = None;
        m.footer.push(line.clone());
    }
    Some(m)
}

// ── Facts ────────────────────────────────────────────────────────────────────

fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    f.insert(format!("head:{}", head_text(m)));
    f.insert(format!(
        "track:{}|{}|{}",
        m.upstream.as_deref().unwrap_or("-"),
        m.tracking.ahead,
        m.tracking.behind
    ));
    if m.unborn {
        f.insert("unborn".to_string());
    }
    if let Some((onto, branch)) = &m.rebase {
        f.insert(format!("rebase:{onto}|{branch}"));
    }
    for (name, list) in [
        ("staged", &m.staged),
        ("unstaged", &m.unstaged),
        ("untracked", &m.untracked),
        ("conflicted", &m.conflicted),
    ] {
        for e in list {
            f.insert(format!("{name}|{}|{}", e.code, e.path));
        }
    }
    for line in &m.footer {
        f.insert(format!("footer:{line}"));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    use crate::rewrite::testutil::v;

    const MIXED: &str = "On branch main
Your branch and 'origin/main' have diverged,
and have 2 and 1 different commits each, respectively.
  (use \"git pull\" to merge the remote branch into yours)

Changes to be committed:
  (use \"git restore --staged <file>...\" to unstage)
\tmodified:   b.txt
\tdeleted:    bin.dat

Changes not staged for commit:
  (use \"git add <file>...\" to update what will be committed)
\tmodified:   a.txt

Untracked files:
  (use \"git add <file>...\" to include in what will be committed)
\tc.txt
";


    #[test]
    fn parses_head_tracking_and_each_section() {
        let m = parse_raw(&text_lines(MIXED)).expect("parsed");
        assert_eq!(m.head, Some(Head::Branch("main".into())));
        assert_eq!(m.upstream.as_deref(), Some("origin/main"));
        assert_eq!(m.tracking, Tracking { ahead: 2, behind: 1 });
        assert_eq!(m.staged, vec![
            Entry { code: "M ".into(), path: "b.txt".into() },
            Entry { code: "D ".into(), path: "bin.dat".into() },
        ]);
        assert_eq!(m.unstaged, vec![Entry { code: " M".into(), path: "a.txt".into() }]);
        assert_eq!(m.untracked, vec![Entry { code: "??".into(), path: "c.txt".into() }]);
    }

    #[test]
    fn normal_is_the_header_then_sections_without_hints() {
        let m = parse_raw(&text_lines(MIXED)).unwrap();
        assert_eq!(
            normal_lines(&m),
            v(&[
                "branch: main (ahead 2, behind 1 of origin/main)",
                "staged:",
                "M  b.txt",
                "D  bin.dat",
                "unstaged:",
                " M a.txt",
                "untracked:",
                "?? c.txt",
            ])
        );
    }

    #[test]
    fn ultra_is_one_header_line_with_counts_and_conflicted_paths() {
        let m = parse_raw(&text_lines(MIXED)).unwrap();
        assert_eq!(ultra_lines(&m), v(&["main ↑2 ↓1 | staged 2 | unstaged 1 | untracked 1"]));
    }

    #[test]
    fn clean_tree_is_one_line_in_ultra() {
        let raw = "On branch main\nYour branch is up to date with 'origin/main'.\n\nnothing to commit, working tree clean\n";
        let m = parse_raw(&text_lines(raw)).unwrap();
        assert_eq!(ultra_lines(&m), v(&["main clean"]));
        assert_eq!(normal_lines(&m).last().unwrap(), "nothing to commit, working tree clean");
    }

    #[test]
    fn conflict_state_keeps_codes_and_lists_the_paths_in_ultra() {
        let raw = "On branch main
Your branch is ahead of 'origin/main' by 1 commit.
  (use \"git push\" to publish your local commits)

You have unmerged paths.
  (fix conflicts and run \"git commit\")
  (use \"git merge --abort\" to abort the merge)

Unmerged paths:
  (use \"git add <file>...\" to mark resolution)
\tboth modified:   a.txt

no changes added to commit (use \"git add\" and/or \"git commit -a\")
";
        let m = parse_raw(&text_lines(raw)).unwrap();
        assert_eq!(m.conflicted, vec![Entry { code: "UU".into(), path: "a.txt".into() }]);
        assert_eq!(ultra_lines(&m), v(&["main ↑1 | conflicted 1", "UU a.txt"]));
    }

    #[test]
    fn rebase_detached_and_unborn_states_are_read() {
        let rebase = "rebase in progress; onto a43dfdd
You are currently rebasing branch 'feat' on 'a43dfdd'.
  (fix conflicts and then run \"git rebase --continue\")

Unmerged paths:
  (use \"git restore --staged <file>...\" to unstage)
\tboth modified:   a.txt

no changes added to commit (use \"git add\" and/or \"git commit -a\")
";
        let m = parse_raw(&text_lines(rebase)).unwrap();
        assert_eq!(m.rebase, Some(("a43dfdd".into(), "feat".into())));
        assert_eq!(normal_lines(&m)[1], "rebase: in progress onto a43dfdd (branch feat)");

        let detached = parse_raw(&text_lines("HEAD detached at 17eb8ae\nnothing to commit, working tree clean\n")).unwrap();
        assert_eq!(ultra_lines(&detached), v(&["HEAD@17eb8ae clean"]));

        let empty = parse_raw(&text_lines("On branch main\n\nNo commits yet\n\nnothing to commit (create/copy files and use \"git add\" to track)\n")).unwrap();
        assert!(empty.unborn);
        assert_eq!(ultra_lines(&empty), v(&["main (no commits) clean"]));
    }

    #[test]
    fn parser_returns_none_on_an_unknown_shape() {
        assert!(parse_raw(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_raw(&text_lines("On branch main\nsome line nobody expects\n")).is_none());
        assert!(parse_raw(&text_lines("On branch main\n\nChanges to be committed:\n\tfrobnicated:   a.txt\n")).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_raw(&text_lines(MIXED)).unwrap();
        let back = decode_normal(&normal_lines(&m)).expect("decodes");
        assert_eq!(facts_of(&back), facts_of(&m));
        assert!(is_normal_layout(&normal_lines(&m)));
        assert!(!is_normal_layout(&text_lines(MIXED)));
    }
}
