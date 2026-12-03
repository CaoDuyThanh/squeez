//! `git diff` and `git show`, patches and `--stat` (`docs/command-formats.md`
//! section 2.3).
//!
//! The parser reads an optional commit header (`git show`: the commit, its
//! message, and a `--stat` block when asked), then the file sections: each
//! `diff --git a/X b/Y` line starts a file, its extended header lines (`index`,
//! mode, rename, binary notice) and its hunks follow verbatim. A `--stat`-only
//! output (no patch) is read as the stat lines.
//!
//! Normal (rewrite.md entry 14): the commit part is the `git log` layout
//! (`git_log::normal_log`: the author line, the hash lines, the messages at two
//! spaces), then one blank line, then per file `path  +A -D` (`old => new` for a
//! rename; `path  binary` for a binary file) and the file's extended header lines and
//! hunks verbatim. A tag's header lines (`git show <tag>`) come first, verbatim. Every
//! line of git's output is kept; only the `diff --git` line becomes the per-file header.
//!
//! Ultra: for a commit output (`git show`, a tag), one row per commit (`git_log::ultra_row`:
//! `hash subject`), then one line per file `path +A -D`, with `(new file)`, `(deleted)` or
//! `(renamed from X)` where it applies, at most 40 files then `+N more files`. Hunks are
//! cut (the stash keeps them). A plain diff keeps its hunks: a file with at most 40
//! changed lines is shown with them, a larger one by its stat line alone.

use super::columns::more_counted;
use super::columns::is_digits;
use crate::rewrite::{Facts, Rewriter};

use super::git_common::capped;
use super::git_log::{self, LogCommit};

/// Files listed per diff in Ultra before `+N more files`.
const ULTRA_FILES: usize = 40;
/// Changed lines (added plus removed) at or below which a plain diff's Ultra keeps a file's hunks.
const ULTRA_HUNK_CHANGES: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// The path before the change (`a/` side); equal to `new` unless renamed.
    pub old: String,
    /// The path after the change.
    pub new: String,
    /// Every line after the `diff --git` line, verbatim.
    pub body: Vec<String>,
    /// The names are git's quoted form (`"a/q\"uote.txt" "b/q\"uote.txt"`): `old` and
    /// `new` both hold that label, and the file line keeps it as it is.
    pub quoted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// The lines before the first commit of a tag (`git show <tag>`), verbatim, its blank line included.
    pub tag: Vec<String>,
    /// The commits of `git show` (message and `--stat` included); empty for a plain diff.
    pub commits: Vec<LogCommit>,
    /// `--stat` lines of a diff that has no patch and no commit.
    pub stat: Vec<String>,
    pub files: Vec<File>,
    /// The raw lines of a `git log -p` (T-300 #5): its Normal stays the generic lossless
    /// pass, as it was; its Ultra is the commit and per-file rows of `git show`.
    pub patch_log: Option<Vec<String>>,
    /// Several commits (`git log -p -n 2`, `git show a b`): the reading of each commit's own
    /// lines, in order. Its Ultra is the rows of each; its Normal is the generic pass (`patch_log`).
    pub log: Vec<Model>,
}

pub struct GitDiff;

impl Rewriter for GitDiff {
    type Model = Model;

    fn name(&self) -> &'static str {
        "git_diff"
    }

    fn matches(&self, cmd: &str) -> bool {
        super::git_common::is_sub(cmd, "diff")
            || super::git_common::is_sub(cmd, "show")
            || super::git_common::is_patch_log(cmd)
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Model> {
        let mut m = parse_raw(lines)?;
        if super::git_common::is_patch_log(cmd) {
            m.patch_log = Some(lines.to_vec());
        }
        Some(m)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        match &m.patch_log {
            Some(raw) => crate::strategies::normal::apply(raw.clone()),
            None => normal_lines(m),
        }
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    /// A diff's lines are kept as they are: a context line is a space, and a removed
    /// blank line is `-`, and the shared clean would change or drop them.
    fn clean(&self, lines: &[String]) -> Vec<String> {
        lines.to_vec()
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        // Raw output is read first: the Normal text has no `diff --git` line and no `commit` line,
        // so the raw reader refuses it, and the Normal decoder reads it instead.
        let model = match parse_raw(lines) {
            Some(m) => m,
            None => decode_normal(lines)?,
        };
        Some(facts_of(&model))
    }
}

// ── Counting ─────────────────────────────────────────────────────────────────

/// The added and removed lines of a file's hunks. The `---`/`+++` lines before the
/// first hunk are not changes; after the first `@@` every `+` and `-` line is.
fn counts(body: &[String]) -> (usize, usize) {
    let mut in_hunk = false;
    let (mut plus, mut minus) = (0, 0);
    for l in body {
        if l.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            if l.starts_with('+') {
                plus += 1;
            } else if l.starts_with('-') {
                minus += 1;
            }
        }
    }
    (plus, minus)
}

fn is_binary(body: &[String]) -> bool {
    body.iter().any(|l| l.starts_with("Binary files ") || l == "GIT binary patch")
}

// ── Raw parser ───────────────────────────────────────────────────────────────

/// Extended header lines of a file (between `diff --git` and its hunks).
const EXTENDED: [&str; 13] = [
    "index ",
    "new file mode ",
    "deleted file mode ",
    "old mode ",
    "new mode ",
    "similarity index ",
    "dissimilarity index ",
    "rename from ",
    "rename to ",
    "copy from ",
    "copy to ",
    "Binary files ",
    "GIT binary patch",
];

/// Whether a body line is one git prints in a patch.
fn is_patch_line(l: &str) -> bool {
    l.is_empty()
        || l.starts_with("@@")
        || l.starts_with("--- ")
        || l.starts_with("+++ ")
        || l.starts_with('+')
        || l.starts_with('-')
        || l.starts_with(' ')
        || l.starts_with('\\')
        || EXTENDED.iter().any(|e| l.starts_with(e))
}

/// `diff --git a/old b/new` → the two paths. Quoted names are not read.
fn file_names(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("diff --git a/")?;
    if rest.starts_with('"') {
        return None;
    }
    let (old, new) = rest.split_once(" b/")?;
    Some((old.to_string(), new.to_string()))
}

fn parse_files(lines: &[String]) -> Option<Vec<File>> {
    let mut files: Vec<File> = Vec::new();
    let mut binary_patch = false;
    for line in lines {
        if line.starts_with("diff --git ") {
            files.push(match file_names(line) {
                Some((old, new)) => File { old, new, body: Vec::new(), quoted: false },
                // git's quoted names are kept as printed: the label is the text after `diff --git `.
                None => {
                    let label = line.strip_prefix("diff --git ").unwrap_or(line).to_string();
                    File { old: label.clone(), new: label, body: Vec::new(), quoted: true }
                }
            });
            binary_patch = false;
            continue;
        }
        let f = files.last_mut()?;
        if line == "GIT binary patch" {
            binary_patch = true;
        }
        // The base85 lines of a binary patch are not patch lines.
        if !binary_patch && !is_patch_line(line) {
            return None;
        }
        f.body.push(line.clone());
    }
    Some(files)
}

fn parse_raw(lines: &[String]) -> Option<Model> {
    if lines.is_empty() {
        return Some(Model::default());
    }
    let commit_at: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.starts_with("commit ")).map(|(i, _)| i).collect();
    if commit_at.len() > 1 {
        // Several commits: the output starts with the first commit (no tag), and each commit's
        // lines run to the next one. Each is read as a single commit.
        if commit_at[0] != 0 {
            return None;
        }
        let mut log = Vec::with_capacity(commit_at.len());
        for (k, &start) in commit_at.iter().enumerate() {
            let end = commit_at.get(k + 1).copied().unwrap_or(lines.len());
            log.push(parse_raw(&lines[start..end])?);
        }
        return Some(Model { log, patch_log: Some(lines.to_vec()), ..Model::default() });
    }
    let patch_at = lines.iter().position(|l| l.starts_with("diff --git ")).unwrap_or(lines.len());
    let head = &lines[..patch_at];
    let mut m = Model::default();
    if let Some(c) = head.iter().position(|l| l.starts_with("commit ")) {
        // The tag's lines before its commit are kept verbatim; the commits are read as git log's.
        m.tag = head[..c].to_vec();
        m.commits = git_log::parse_log(&head[c..])?;
    } else if !head.is_empty() {
        // Text before the first diff that is no commit (and no tag) is not a layout we rebuild.
        if !head.iter().all(|l| l.trim().is_empty() || l.starts_with(' ')) || !lines[patch_at..].is_empty() {
            return None;
        }
        // A `--stat` with no patch: every non-blank line is a stat line.
        m.stat = head.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
        return Some(m);
    }
    if patch_at < lines.len() {
        m.files = parse_files(&lines[patch_at..])?;
    }
    Some(m)
}

// ── Normal ───────────────────────────────────────────────────────────────────

/// The old and new modes of a file whose mode changed (`old mode 100644`, `new mode 100755`).
fn mode_change(body: &[String]) -> Option<(String, String)> {
    let old = body.iter().find_map(|l| l.strip_prefix("old mode "))?;
    let new = body.iter().find_map(|l| l.strip_prefix("new mode "))?;
    Some((old.to_string(), new.to_string()))
}

fn file_label(f: &File) -> String {
    if f.quoted || f.old == f.new {
        f.new.clone()
    } else {
        format!("{} => {}", f.old, f.new)
    }
}

fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = m.tag.clone();
    out.extend(git_log::normal_log(&m.commits));
    out.extend(m.stat.iter().cloned());
    if !out.is_empty() && !m.files.is_empty() {
        out.push(String::new());
    }
    for f in &m.files {
        let label = file_label(f);
        let (plus, minus) = counts(&f.body);
        if is_binary(&f.body) {
            out.push(format!("{label}  binary"));
        } else {
            out.push(format!("{label}  +{plus} -{minus}"));
        }
        match plain_header(f) {
            // A plain modification: the `---`/`+++` pair repeats the file line's path.
            Some(at) => out.extend(f.body[..at].iter().chain(&f.body[at + 2..]).cloned()),
            None => out.extend(f.body.iter().cloned()),
        }
    }
    out
}

/// The index of the `--- a/P` line of a plain modification, when the `+++ b/P` line
/// follows it before the first hunk and both paths are the file line's path `P`.
/// New, deleted and renamed files, and paths that do not match, keep their lines.
fn plain_header(f: &File) -> Option<usize> {
    if f.quoted || f.old != f.new {
        return None;
    }
    let first_hunk = f.body.iter().position(|l| l.starts_with("@@")).unwrap_or(f.body.len());
    let minus = format!("--- a/{}", f.new);
    let plus = format!("+++ b/{}", f.new);
    let at = f.body[..first_hunk].iter().position(|l| *l == minus)?;
    (f.body.get(at + 1)? == &plus && at + 1 < first_hunk).then_some(at)
}

/// The inverse of [`plain_header`] for the decoder: a file with an `index` line and
/// hunks, whose header has no `---`/`+++` line, is a plain modification whose pair was
/// dropped, so the pair goes back before the first hunk. Binary files, mode-only
/// changes (no hunks) and files whose pair was kept are left as they are.
fn restore_plain_header(f: &mut File) {
    if f.quoted || f.old != f.new || is_binary(&f.body) {
        return;
    }
    let Some(first_hunk) = f.body.iter().position(|l| l.starts_with("@@")) else { return };
    let header = &f.body[..first_hunk];
    if !header.iter().any(|l| l.starts_with("index ")) || header.iter().any(|l| l.starts_with("--- ") || l.starts_with("+++ ")) {
        return;
    }
    f.body.insert(first_hunk, format!("+++ b/{}", f.new));
    f.body.insert(first_hunk, format!("--- a/{}", f.new));
}

// ── Ultra ────────────────────────────────────────────────────────────────────

fn ultra_lines(m: &Model) -> Vec<String> {
    if !m.log.is_empty() {
        return m.log.iter().flat_map(ultra_lines).collect();
    }
    if !m.commits.is_empty() || !m.tag.is_empty() {
        return commit_ultra(m);
    }
    let mut out = ultra_stat(&m.stat);
    let (kept, more) = capped(&m.files, ULTRA_FILES);
    for f in kept {
        let label = file_label(&f).replace("  ", " ");
        let (plus, minus) = counts(&f.body);
        // A mode change reads as `mode OLD->NEW` (T-300 #6); the counts follow only when the
        // content changed too, so a mode-only change never reads as `+0 -0`.
        let mode = mode_change(&f.body);
        let mut line = label;
        if let Some((old, new)) = &mode {
            line.push_str(&format!(" mode {old}->{new}"));
        }
        if is_binary(&f.body) {
            line.push_str(" binary");
        } else if mode.is_none() || plus + minus > 0 {
            line.push_str(&format!(" +{plus} -{minus}"));
        }
        out.push(line);
        if plus + minus <= ULTRA_HUNK_CHANGES {
            if let Some(at) = f.body.iter().position(|l| l.starts_with("@@")) {
                out.extend(f.body[at..].iter().cloned());
            }
        }
    }
    if more > 0 {
        out.push(more_counted(more, "more file", "more files"));
    }
    out
}

/// Ultra of a commit output (rewrite.md entry 14): the tag's lines, one row per commit,
/// the commit's stat (when asked), then one line per file. No hunks.
fn commit_ultra(m: &Model) -> Vec<String> {
    let mut out = m.tag.clone();
    for c in &m.commits {
        out.push(git_log::ultra_row(c));
        out.extend(ultra_stat(&c.stat));
    }
    let (kept, more) = capped(&m.files, ULTRA_FILES);
    out.extend(kept.iter().map(ultra_file_line));
    if more > 0 {
        out.push(more_counted(more, "more file", "more files"));
    }
    out
}

/// `path +A -D`, `path binary`, with `(new file)`, `(deleted)` or `(renamed from X)` after it.
/// Mode changes and copies have no marker (the entry lists these three).
fn ultra_file_line(f: &File) -> String {
    let (plus, minus) = counts(&f.body);
    let change = if is_binary(&f.body) { "binary".to_string() } else { format!("+{plus} -{minus}") };
    let marker = if f.body.iter().any(|l| l.starts_with("new file mode ")) {
        " (new file)".to_string()
    } else if f.body.iter().any(|l| l.starts_with("deleted file mode ")) {
        " (deleted)".to_string()
    } else if f.old != f.new {
        format!(" (renamed from {})", f.old)
    } else {
        String::new()
    };
    format!("{} {change}{marker}", f.new)
}

/// A `--stat` block in Ultra: the file lines (capped) and the summary line (the last one).
fn ultra_stat(stat: &[String]) -> Vec<String> {
    let (files, summary) = match stat.last() {
        Some(last) if last.contains("changed") => (&stat[..stat.len() - 1], Some(last.trim_start().to_string())),
        _ => (stat, None),
    };
    let (kept, more) = capped(files, ULTRA_FILES);
    let mut out: Vec<String> = kept.iter().map(|s| s.trim_start().to_string()).collect();
    if more > 0 {
        out.push(more_counted(more, "more file", "more files"));
    }
    out.extend(summary);
    out
}

// ── Normal decoder (the facts oracle reads Normal back) ──────────────────────

/// The `(old, new)` paths of a Normal file header, when the line is one.
fn file_header(l: &str) -> Option<(String, String)> {
    let label = if let Some(p) = l.strip_suffix("  binary") {
        p
    } else {
        let (p, counts) = l.rsplit_once("  +")?;
        let (a, b) = counts.split_once(" -")?;
        if !is_digits(a) || !is_digits(b) {
            return None;
        }
        p
    };
    if label.is_empty() || label.starts_with(' ') || label.starts_with('+') || label.starts_with('-') {
        return None;
    }
    Some(match label.split_once(" => ") {
        Some((old, new)) => (old.to_string(), new.to_string()),
        None => (label.to_string(), label.to_string()),
    })
}

fn decode_normal(lines: &[String]) -> Option<Model> {
    let mut m = Model::default();
    if lines.first()?.starts_with(' ') {
        // A `--stat` with no patch.
        m.stat = lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
        return Some(m);
    }
    // The header runs to the first file header; the blank line before the files is the separator.
    let k = lines.iter().position(|l| file_header(l).is_some()).unwrap_or(lines.len());
    let head_end = if k > 0 && k < lines.len() && lines[k - 1].is_empty() { k - 1 } else { k };
    let head = &lines[..head_end];
    if !head.is_empty() {
        // The tag's lines are whatever precedes the first commit the log decoder reads.
        let (at, commits) = (0..head.len()).find_map(|j| git_log::decode_log(&head[j..]).map(|cs| (j, cs)))?;
        m.tag = head[..at].to_vec();
        m.commits = commits;
    }
    for line in &lines[k..] {
        if let Some((old, new)) = file_header(line) {
            // A quoted label starts with its quote; the label is kept whole.
            let quoted = old.starts_with('"');
            let (old, new) = if quoted { (old.clone(), old) } else { (old, new) };
            m.files.push(File { old, new, body: Vec::new(), quoted });
            continue;
        }
        m.files.last_mut()?.body.push(line.clone());
    }
    for f in &mut m.files {
        restore_plain_header(f);
    }
    Some(m)
}

// ── Facts ────────────────────────────────────────────────────────────────────

fn facts_of(m: &Model) -> Facts {
    if !m.log.is_empty() {
        return m.log.iter().flat_map(facts_of).collect();
    }
    let mut f = git_log::facts_log(&m.commits);
    for t in &m.tag {
        f.insert(format!("tag:{t}"));
    }
    for s in &m.stat {
        f.insert(format!("stat:{}", s.trim()));
    }
    for file in &m.files {
        let (plus, minus) = counts(&file.body);
        f.insert(format!(
            "file:{}=>{}|{plus}|{minus}|{}",
            file.old,
            file.new,
            is_binary(&file.body)
        ));
        for l in &file.body {
            f.insert(format!("diffline:{}=>{}|{l}", file.old, file.new));
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;
    use crate::rewrite::testutil::v;


    const TWO_FILES: &str = "diff --git a/a.txt b/a.txt
index 4cb29ea..d96039a 100644
--- a/a.txt
+++ b/a.txt
@@ -1,3 +1,4 @@
-one
+ONE
 two
 three
+four
diff --git a/bin.dat b/bin.dat
index 90927af..8f02846 100644
Binary files a/bin.dat and b/bin.dat differ
";

    #[test]
    fn files_hunks_and_binary_are_read() {
        let m = parse_raw(&text_lines(TWO_FILES)).expect("parsed");
        assert_eq!(m.files.len(), 2);
        assert_eq!(counts(&m.files[0].body), (2, 1));
        assert!(is_binary(&m.files[1].body));
    }

    #[test]
    fn normal_gives_the_per_file_header_and_keeps_every_line() {
        let m = parse_raw(&text_lines(TWO_FILES)).unwrap();
        let out = normal_lines(&m);
        assert_eq!(out[0], "a.txt  +2 -1");
        assert_eq!(out[1], "index 4cb29ea..d96039a 100644");
        assert!(out.contains(&"+four".to_string()));
        assert!(out.contains(&"bin.dat  binary".to_string()));
        assert_eq!(out.last().unwrap(), "Binary files a/bin.dat and b/bin.dat differ");
    }

    #[test]
    fn a_patch_log_of_two_commits_is_summarised_per_commit_in_ultra() {
        // T-301 #8: `git log -p -n 2` prints two commits, each with its patch. Ultra gives each
        // commit its row and its file lines (no hunks); Normal stays the generic pass.
        let raw = text_lines(
            "commit 1111111aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
Author: Dev <dev@example.com>
Date:   Fri Nov 27 17:23:38 2026 +0700

    second change

diff --git a/a.txt b/a.txt
index 1..2 100644
--- a/a.txt
+++ b/a.txt
@@ -1 +1 @@
-x
+y

commit 2222222bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
Author: Dev <dev@example.com>
Date:   Thu Nov 26 17:23:38 2026 +0700

    first change

diff --git a/b.txt b/b.txt
new file mode 100644
index 0000000..3
--- /dev/null
+++ b/b.txt
@@ -0,0 +1 @@
+z
",
        );
        let m = GitDiff.parse("git log -p -n 2", &raw).expect("two commits with patches are read");
        assert_eq!(
            GitDiff.ultra(&m),
            v(&["1111111 second change", "a.txt +1 -1", "2222222 first change", "b.txt +1 -0 (new file)"])
        );
        assert_eq!(GitDiff.normal(&m), raw, "Normal stays the generic pass, which keeps this text");
    }

    #[test]
    fn ultra_gives_a_stat_line_and_the_hunks_of_small_files() {
        let m = parse_raw(&text_lines(TWO_FILES)).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out[0], "a.txt +2 -1");
        assert_eq!(out[1], "@@ -1,3 +1,4 @@");
        assert_eq!(out[out.len() - 2], "+four");
        assert_eq!(out.last().unwrap(), "bin.dat binary");
    }

    #[test]
    fn a_large_file_is_only_its_stat_line_in_ultra() {
        let mut raw = String::from("diff --git a/src/big.rs b/src/big.rs\n--- a/src/big.rs\n+++ b/src/big.rs\n@@ -1,100 +1,100 @@\n");
        for i in 0..100 {
            raw.push_str(&format!("+line {i}\n"));
        }
        let m = parse_raw(&text_lines(&raw)).unwrap();
        assert_eq!(ultra_lines(&m), vec!["src/big.rs +100 -0".to_string()]);
    }

    #[test]
    fn rename_is_old_arrow_new() {
        let raw = "diff --git a/b.txt b/bee.txt
similarity index 57%
rename from b.txt
rename to bee.txt
index dcd1c49..86bae12 100644
--- a/b.txt
+++ b/bee.txt
@@ -1,3 +1,3 @@
 alpha
-x
+xrename
";
        let m = parse_raw(&text_lines(raw)).unwrap();
        assert_eq!(normal_lines(&m)[0], "b.txt => bee.txt  +1 -1");
        assert_eq!(ultra_lines(&m)[0], "b.txt => bee.txt +1 -1");
    }

    #[test]
    fn show_header_and_stat_only_forms() {
        let show = "commit cadf7b1aba30b16d2fb6f20a8882dba9a51dfeb4
Author: Dev Ker <dev@example.com>
Date:   Fri Nov 27 17:23:38 2026 +0700

    rename b

 b.txt => bee.txt | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)
";
        let m = parse_raw(&text_lines(show)).expect("show stat");
        assert_eq!(m.commits.len(), 1);
        assert!(m.files.is_empty());
        // Reason (entry 14): the commit's Ultra row is `hash subject`, without the date and author.
        assert_eq!(ultra_lines(&m)[0], "cadf7b1 rename b");

        let stat_only = " a.txt | 1 +\n 1 file changed, 1 insertion(+)\n";
        let s = parse_raw(&text_lines(stat_only)).unwrap();
        assert_eq!(s.stat.len(), 2);
        assert_eq!(ultra_lines(&s), vec!["a.txt | 1 +".to_string(), "1 file changed, 1 insertion(+)".to_string()]);
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let raw = text_lines(TWO_FILES);
        let m = parse_raw(&raw).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(GitDiff.facts(&normal), GitDiff.facts(&raw));
    }

    #[test]
    fn unknown_shapes_are_not_parsed() {
        assert!(parse_raw(&text_lines("hello\nworld")).is_none());
        assert!(parse_raw(&text_lines("diff --git a/x b/x\n@@ -1 +1 @@\nsomething odd\n")).is_none());
        // Quoted names are read as the label they print (T-278), not refused.
        assert!(parse_raw(&text_lines("diff --git \"a/x\" \"b/x\"\n")).is_some_and(|m| m.files[0].quoted));
    }
}
