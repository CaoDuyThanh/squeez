//! `git push`, `pull`, `fetch`, `commit`, `add`, `merge` and `rebase`
//! (`docs/command-formats.md` section 2.3).
//!
//! A success is read into one of a few outcomes: a push (the refs it updated), a
//! fetch (the refs it moved), a pull or merge (the kind of integration, its range,
//! its `--stat` lines), a commit (`[branch sha] subject` and its summary), a rebase
//! (the commits it applied), or an empty output (`git add`). A failure is any output
//! with an error marker (`CONFLICT`, `error:`, `fatal:`, `! [rejected]`, `Automatic
//! merge failed`, `nothing to commit`, `Patch failed`): its lines are kept verbatim.
//!
//! Normal (success): one line per outcome, for example
//! `pushed main -> origin/main 783c81d..9d4198a`, `pulled origin/main 84405cd..72aa6a9
//! (fast-forward)`, `committed main 5037675 commit wording | 1 file changed, 1
//! insertion(+)`. A rebase lists its applied commits under it. Normal (failure): the
//! lines verbatim.
//!
//! Ultra (success): one line: `ok: pushed 783c81d..9d4198a`, `ok: committed 5037675`.
//! Ultra (failure): only the error lines (`error:`, `fatal:`, `! [`, `CONFLICT`,
//! `Automatic merge failed`, `Patch failed`, `nothing to commit`).
//!
//! The names the command gives (the remote of a push, the source of a merge, the
//! onto of a rebase) come from the command line; they are not facts, because the
//! raw output of some of these commands does not print them.

use crate::rewrite::{Facts, Rewriter};
use super::columns::counted;
use crate::strategies::normal;

use super::git_common::{is_hex_id, subcommand};

const FAILURE_MARKERS: [&str; 7] = [
    "CONFLICT",
    "error:",
    "fatal:",
    "! [",
    "Automatic merge failed",
    "nothing to commit",
    "Patch failed",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Update,
    Forced,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefUpdate {
    pub src: String,
    /// The destination as printed: `main` for a push, `origin/main` for a fetch.
    pub dst: String,
    pub kind: RefKind,
    /// `783c81d..9d4198a`; `None` for a new ref.
    pub range: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    FastForward,
    Merge,
    UpToDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Failure(Vec<String>),
    /// No output: `git add` succeeded.
    Empty,
    Push {
        remote: Option<String>,
        uptodate: bool,
        refs: Vec<RefUpdate>,
    },
    Fetch {
        refs: Vec<RefUpdate>,
    },
    Integrate {
        /// `pull` or `merge`.
        verb: String,
        /// `origin/main` for a pull, the source branch for a merge.
        target: Option<String>,
        kind: Integration,
        range: Option<String>,
        stat: Vec<String>,
    },
    Commit {
        branch: String,
        sha: String,
        subject: String,
        summary: String,
        extra: Vec<String>,
    },
    Rebase {
        onto: Option<String>,
        branch: Option<String>,
        applied: Vec<String>,
    },
}

pub struct GitOps;

impl Rewriter for GitOps {
    type Model = Op;

    fn name(&self) -> &'static str {
        "git_ops"
    }

    fn matches(&self, cmd: &str) -> bool {
        matches!(
            subcommand(cmd).map(|(s, _)| s).as_deref(),
            Some("push" | "pull" | "fetch" | "commit" | "add" | "merge" | "rebase")
        )
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Op> {
        let mut op = parse_any(lines)?;
        let (sub, args) = subcommand(cmd)?;
        let first_arg = args.iter().find(|a| !a.starts_with('-')).cloned();
        match &mut op {
            Op::Push { remote, .. } => *remote = Some(first_arg.unwrap_or_else(|| "origin".to_string())),
            Op::Integrate { verb, target, .. } if sub == "merge" => {
                *verb = "merge".to_string();
                *target = first_arg;
            }
            Op::Rebase { onto, .. } => {
                if args.iter().any(|a| a == "--continue" || a == "--abort" || a == "--skip") {
                    return None;
                }
                *onto = first_arg;
            }
            _ => {}
        }
        Some(op)
    }

    fn normal(&self, op: &Op) -> Vec<String> {
        normal_lines(op)
    }

    fn ultra(&self, op: &Op) -> Vec<String> {
        ultra_lines(op)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        if cleaned.is_empty() {
            return Some(Facts::new());
        }
        let op = parse_any(&cleaned).or_else(|| decode_normal(&cleaned))?;
        Some(facts_of(&op))
    }
}

// ── Raw parser ───────────────────────────────────────────────────────────────

fn is_failure(l: &str) -> bool {
    FAILURE_MARKERS.iter().any(|m| l.trim_start().starts_with(m))
}

/// `   783c81d..9d4198a  main -> main`, `* [new branch]  feat -> feat`,
/// `+ 1a2b3c4...5d6e7f8 main -> main (forced update)`.
fn ref_line(line: &str) -> Option<RefUpdate> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix("* [new branch]").or_else(|| t.strip_prefix("* [new tag]")) {
        let (src, dst) = rest.trim().split_once(" -> ")?;
        return Some(RefUpdate { src: src.to_string(), dst: dst.to_string(), kind: RefKind::New, range: None });
    }
    let (kind, rest) = if let Some(r) = t.strip_prefix("+ ") {
        (RefKind::Forced, r.strip_suffix(" (forced update)")?)
    } else {
        (RefKind::Update, t)
    };
    let (range, refs) = rest.split_once(' ')?;
    if !range.contains("..") {
        return None;
    }
    let (src, dst) = refs.trim().split_once(" -> ")?;
    Some(RefUpdate { src: src.to_string(), dst: dst.to_string(), kind, range: Some(range.to_string()) })
}

/// The `a..b` range of an `Updating a..b` line.
fn updating(line: &str) -> Option<String> {
    line.strip_prefix("Updating ").map(str::to_string)
}

fn is_stat(l: &str) -> bool {
    l.starts_with(' ') && (l.contains(" | ") || l.contains(" changed") || l.contains(" create mode") || l.contains(" delete mode"))
}

fn parse_any(lines: &[String]) -> Option<Op> {
    let lines: Vec<String> = lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
    if lines.is_empty() {
        return Some(Op::Empty);
    }
    if lines.iter().any(|l| is_failure(l)) {
        return Some(Op::Failure(lines));
    }
    let first = lines[0].as_str();
    if first.starts_with("To ") || lines.iter().any(|l| l == "Everything up-to-date") {
        return parse_push(&lines);
    }
    if first.starts_with('[') {
        return parse_commit(&lines);
    }
    if first.starts_with("First, rewinding") || first.starts_with("Applying: ") {
        return parse_rebase(&lines);
    }
    if lines.iter().any(|l| l == "Fast-forward" || l.starts_with("Merge made by") || l == "Already up to date.") {
        return parse_integrate(&lines);
    }
    if lines.iter().any(|l| l.starts_with("From ")) {
        return parse_fetch(&lines);
    }
    None
}

fn parse_push(lines: &[String]) -> Option<Op> {
    let mut refs = Vec::new();
    let mut uptodate = false;
    for l in lines {
        if l.starts_with("To ") {
            continue;
        }
        if l == "Everything up-to-date" {
            uptodate = true;
            continue;
        }
        refs.push(ref_line(l)?);
    }
    if refs.is_empty() && !uptodate {
        return None;
    }
    Some(Op::Push { remote: None, uptodate, refs })
}

fn parse_fetch(lines: &[String]) -> Option<Op> {
    let mut refs = Vec::new();
    for l in lines {
        if l.starts_with("From ") {
            continue;
        }
        refs.push(ref_line(l)?);
    }
    Some(Op::Fetch { refs })
}

fn parse_integrate(lines: &[String]) -> Option<Op> {
    let mut target = None;
    let mut range = None;
    let mut kind = None;
    let mut stat = Vec::new();
    for l in lines {
        if l.starts_with("From ") || l.contains("FETCH_HEAD") {
            continue;
        }
        if let Some(r) = updating(l) {
            range = Some(r);
        } else if l == "Fast-forward" {
            kind = Some(Integration::FastForward);
        } else if l.starts_with("Merge made by") {
            kind = Some(Integration::Merge);
        } else if l == "Already up to date." {
            kind = Some(Integration::UpToDate);
        } else if is_stat(l) {
            stat.push(l.trim_start().to_string());
        } else if let Some(r) = ref_line(l) {
            // `   84405cd..72aa6a9  main -> origin/main`: the remote ref and range.
            target = Some(r.dst);
            range = r.range;
        } else {
            return None;
        }
    }
    let kind = kind?;
    Some(Op::Integrate {
        verb: "pull".to_string(),
        target,
        kind,
        range: if kind == Integration::UpToDate { None } else { range },
        stat,
    })
}

fn parse_commit(lines: &[String]) -> Option<Op> {
    let head = lines[0].strip_prefix('[')?;
    let (inner, subject) = head.split_once("] ")?;
    let mut words = inner.split_whitespace();
    let branch = words.next()?.to_string();
    let sha = words.next()?.to_string();
    if words.next().is_some() || !is_hex_id(&sha) {
        return None; // a root commit `(root-commit)` is not read
    }
    let mut summary = None;
    let mut extra = Vec::new();
    for l in &lines[1..] {
        if summary.is_none() && l.trim_start().contains(" changed") && l.starts_with(' ') {
            summary = Some(l.trim().to_string());
        } else if l.starts_with(' ') && (l.contains("mode ") || l.contains(" | ")) {
            extra.push(l.trim().to_string());
        } else {
            return None;
        }
    }
    Some(Op::Commit {
        branch,
        sha,
        subject: subject.trim().to_string(),
        summary: summary?,
        extra,
    })
}

fn parse_rebase(lines: &[String]) -> Option<Op> {
    let mut applied = Vec::new();
    let mut branch = None;
    for l in lines {
        if l == "First, rewinding head to replay your work on top of it..." {
            continue;
        }
        if let Some(s) = l.strip_prefix("Applying: ") {
            applied.push(s.to_string());
        } else if let Some(b) = l.strip_prefix("Successfully rebased and updated refs/heads/") {
            branch = Some(b.trim_end_matches('.').to_string());
        } else {
            return None;
        }
    }
    Some(Op::Rebase { onto: None, branch, applied })
}

// ── Normal ───────────────────────────────────────────────────────────────────

/// `pull` → `pulled`, `merge` → `merged`.
fn past_tense(verb: &str) -> &'static str {
    if verb == "merge" { "merged" } else { "pulled" }
}

fn ref_dst(remote: Option<&str>, dst: &str) -> String {
    match remote {
        Some(r) => format!("{r}/{dst}"),
        None => dst.to_string(),
    }
}

fn normal_lines(op: &Op) -> Vec<String> {
    match op {
        Op::Failure(lines) => lines.clone(),
        Op::Empty => Vec::new(),
        Op::Push { remote, uptodate, refs } => {
            if *uptodate && refs.is_empty() {
                return vec![format!("up to date with {}", remote.as_deref().unwrap_or("origin"))];
            }
            refs.iter()
                .map(|r| {
                    let dst = ref_dst(remote.as_deref(), &r.dst);
                    match r.kind {
                        RefKind::New => format!("pushed {} -> {dst} (new branch)", r.src),
                        RefKind::Update => format!("pushed {} -> {dst} {}", r.src, r.range.as_deref().unwrap_or("")),
                        RefKind::Forced => format!("pushed (forced) {} -> {dst} {}", r.src, r.range.as_deref().unwrap_or("")),
                    }
                })
                .collect()
        }
        Op::Fetch { refs } => refs
            .iter()
            .map(|r| match r.kind {
                RefKind::New => format!("fetched {} (new branch)", r.dst),
                _ => format!("fetched {} {}", r.dst, r.range.as_deref().unwrap_or("")),
            })
            .collect(),
        Op::Integrate { verb, target, kind, range, stat } => {
            let target = target.as_deref().unwrap_or("-");
            let verb = past_tense(verb);
            let mut out = match kind {
                Integration::UpToDate => vec![format!("{verb} {target}: already up to date")],
                _ => {
                    let k = if *kind == Integration::FastForward { "fast-forward" } else { "merge commit" };
                    let range_part = range.as_deref().map(|r| format!(" {r}")).unwrap_or_default();
                    vec![format!("{verb} {target}{range_part} ({k})")]
                }
            };
            out.extend(stat.iter().map(|s| format!("  {s}")));
            out
        }
        Op::Commit { branch, sha, subject, summary, extra } => {
            let mut out = vec![format!("committed {branch} {sha} {subject} | {summary}")];
            out.extend(extra.iter().map(|e| format!("  {e}")));
            out
        }
        Op::Rebase { onto, branch, applied } => {
            let mut out = vec![format!("rebased onto {}", onto.as_deref().unwrap_or("-"))];
            out.extend(applied.iter().map(|a| format!("  applied: {a}")));
            if let Some(b) = branch {
                out.push(format!("  updated: {b}"));
            }
            out
        }
    }
}

// ── Ultra ────────────────────────────────────────────────────────────────────

fn ultra_lines(op: &Op) -> Vec<String> {
    match op {
        Op::Failure(lines) => {
            let kept: Vec<String> = lines
                .iter()
                .filter(|l| ["error:", "fatal:", "! [", "CONFLICT", "Automatic merge failed", "Patch failed", "nothing to commit"].iter().any(|m| l.trim_start().starts_with(m)))
                .cloned()
                .collect();
            if kept.is_empty() { lines.clone() } else { kept }
        }
        Op::Empty => Vec::new(),
        Op::Push { uptodate, refs, .. } => {
            if *uptodate && refs.is_empty() {
                return vec!["ok: up to date".to_string()];
            }
            let parts: Vec<String> = refs
                .iter()
                .map(|r| r.range.clone().unwrap_or_else(|| format!("new {}", r.dst)))
                .collect();
            vec![format!("ok: pushed {}", parts.join(" "))]
        }
        Op::Fetch { refs } => {
            let parts: Vec<String> = refs
                .iter()
                .map(|r| r.range.clone().unwrap_or_else(|| format!("new {}", r.dst)))
                .collect();
            vec![if parts.is_empty() { "ok: fetched".to_string() } else { format!("ok: fetched {}", parts.join(" ")) }]
        }
        Op::Integrate { verb, target, kind, range, .. } => {
            if *kind == Integration::UpToDate {
                return vec!["ok: up to date".to_string()];
            }
            let mut line = format!("ok: {}", past_tense(verb));
            if let Some(t) = target {
                line.push(' ');
                line.push_str(t);
            }
            if let Some(r) = range {
                line.push(' ');
                line.push_str(r);
            }
            vec![line]
        }
        Op::Commit { sha, .. } => vec![format!("ok: committed {sha}")],
        Op::Rebase { onto, applied, .. } => vec![format!(
            "ok: rebased {} onto {}",
            counted(applied.len(), "commit", "commits"),
            onto.as_deref().unwrap_or("-")
        )],
    }
}

// ── Normal decoder (the facts oracle reads Normal back) ──────────────────────

/// Reads a Normal success line back into the outcome it came from.
fn decode_normal(lines: &[String]) -> Option<Op> {
    let first = lines.first()?.as_str();
    if first.starts_with("up to date with ") {
        return Some(Op::Push { remote: None, uptodate: true, refs: Vec::new() });
    }
    if let Some(rest) = first.strip_prefix("pushed ") {
        let _ = rest;
        let mut refs = Vec::new();
        for l in lines {
            refs.push(decode_pushed(l.strip_prefix("pushed ")?)?);
        }
        return Some(Op::Push { remote: None, uptodate: false, refs });
    }
    if first.starts_with("fetched ") {
        let mut refs = Vec::new();
        for l in lines {
            let rest = l.strip_prefix("fetched ")?;
            refs.push(match rest.strip_suffix(" (new branch)") {
                Some(dst) => RefUpdate { src: String::new(), dst: dst.to_string(), kind: RefKind::New, range: None },
                None => {
                    let (dst, range) = rest.split_once(' ')?;
                    RefUpdate { src: String::new(), dst: dst.to_string(), kind: RefKind::Update, range: Some(range.to_string()) }
                }
            });
        }
        return Some(Op::Fetch { refs });
    }
    if let Some(verb) = first.split(' ').next().filter(|v| *v == "pulled" || *v == "merged") {
        let verb = if verb == "pulled" { "pull" } else { "merge" };
        let mut stat = Vec::new();
        for l in &lines[1..] {
            stat.push(l.strip_prefix("  ")?.to_string());
        }
        let body = first.strip_prefix(&format!("{} ", if verb == "pull" { "pulled" } else { "merged" }))?;
        if let Some(head) = body.strip_suffix(": already up to date") {
            return Some(Op::Integrate { verb: verb.into(), target: Some(head.to_string()), kind: Integration::UpToDate, range: None, stat: Vec::new() });
        }
        let (head, kind_text) = body.rsplit_once(" (")?;
        let kind = match kind_text.strip_suffix(')')? {
            "fast-forward" => Integration::FastForward,
            "merge commit" => Integration::Merge,
            _ => return None,
        };
        let mut words = head.split(' ');
        let target = words.next().map(str::to_string);
        let range = words.next().filter(|r| !r.is_empty()).map(str::to_string);
        return Some(Op::Integrate { verb: verb.into(), target: target.filter(|t| t != "-"), kind, range, stat });
    }
    if let Some(rest) = first.strip_prefix("committed ") {
        let mut words = rest.splitn(3, ' ');
        let branch = words.next()?.to_string();
        let sha = words.next()?.to_string();
        let tail = words.next()?;
        let (subject, summary) = tail.rsplit_once(" | ")?;
        let mut extra = Vec::new();
        for l in &lines[1..] {
            extra.push(l.strip_prefix("  ")?.to_string());
        }
        return Some(Op::Commit { branch, sha, subject: subject.to_string(), summary: summary.to_string(), extra });
    }
    if first.starts_with("rebased onto ") {
        let mut applied = Vec::new();
        let mut branch = None;
        for l in &lines[1..] {
            if let Some(a) = l.strip_prefix("  applied: ") {
                applied.push(a.to_string());
            } else if let Some(b) = l.strip_prefix("  updated: ") {
                branch = Some(b.to_string());
            } else {
                return None;
            }
        }
        return Some(Op::Rebase { onto: None, branch, applied });
    }
    None
}

/// One `pushed` line without its verb: `src -> remote/dst range`.
fn decode_pushed(rest: &str) -> Option<RefUpdate> {
    let (kind, rest) = match rest.strip_prefix("(forced) ") {
        Some(r) => (RefKind::Forced, r),
        None => (RefKind::Update, rest),
    };
    let (src, tail) = rest.split_once(" -> ")?;
    let (dst_full, range) = match tail.strip_suffix(" (new branch)") {
        Some(d) => (d, None),
        None => {
            let (d, r) = tail.split_once(' ')?;
            (d, Some(r.to_string()))
        }
    };
    let dst = match dst_full.split_once('/') {
        Some((_remote, d)) => d.to_string(),
        None => dst_full.to_string(),
    };
    let kind = if range.is_none() { RefKind::New } else { kind };
    Some(RefUpdate { src: src.to_string(), dst, kind, range })
}

// ── Facts ────────────────────────────────────────────────────────────────────

fn facts_of(op: &Op) -> Facts {
    let mut f = Facts::new();
    match op {
        Op::Failure(lines) => {
            for l in lines {
                f.insert(format!("fail|{l}"));
            }
        }
        Op::Empty => {}
        Op::Push { uptodate, refs, .. } => {
            if *uptodate && refs.is_empty() {
                f.insert("push|uptodate".to_string());
            }
            for r in refs {
                f.insert(format!("push|{}|{}|{:?}|{}", r.src, r.dst, r.kind, r.range.as_deref().unwrap_or("")));
            }
        }
        Op::Fetch { refs } => {
            for r in refs {
                f.insert(format!("fetch|{}|{:?}|{}", r.dst, r.kind, r.range.as_deref().unwrap_or("")));
            }
        }
        Op::Integrate { kind, range, stat, .. } => {
            f.insert(format!("integrate|{kind:?}|{}", range.as_deref().unwrap_or("")));
            for s in stat {
                f.insert(format!("stat|{s}"));
            }
        }
        Op::Commit { branch, sha, subject, summary, extra } => {
            f.insert(format!("commit|{branch}|{sha}|{subject}|{summary}"));
            for e in extra {
                f.insert(format!("stat|{e}"));
            }
        }
        Op::Rebase { branch, applied, .. } => {
            f.insert(format!("rebase|{}", branch.as_deref().unwrap_or("-")));
            for a in applied {
                f.insert(format!("applied|{a}"));
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn push_success_is_one_line_per_ref_and_one_line_in_ultra() {
        let raw = v(&["To /srv/remote.git", "   783c81d..9d4198a  main -> main"]);
        let op = GitOps.parse("git push origin main", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), v(&["pushed main -> origin/main 783c81d..9d4198a"]));
        assert_eq!(GitOps.ultra(&op), v(&["ok: pushed 783c81d..9d4198a"]));
    }

    #[test]
    fn push_rejected_is_a_failure_verbatim_and_its_errors_in_ultra() {
        let raw = v(&[
            "To /srv/remote.git",
            " ! [rejected]        main -> main (fetch first)",
            "error: failed to push some refs to '/srv/remote.git'",
            "hint: Updates were rejected because the remote contains work that you do",
        ]);
        let op = GitOps.parse("git push origin main", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), raw);
        assert_eq!(
            GitOps.ultra(&op),
            v(&[" ! [rejected]        main -> main (fetch first)", "error: failed to push some refs to '/srv/remote.git'"])
        );
    }

    #[test]
    fn pull_fast_forward_keeps_its_stat_and_is_one_line_in_ultra() {
        let raw = v(&[
            "From /srv/remote",
            " * branch            main       -> FETCH_HEAD",
            "   84405cd..72aa6a9  main       -> origin/main",
            "Updating 84405cd..72aa6a9",
            "Fast-forward",
            " b.txt | 1 +",
            " 1 file changed, 1 insertion(+)",
        ]);
        let op = GitOps.parse("git pull origin main", &raw).unwrap();
        assert_eq!(
            GitOps.normal(&op),
            v(&[
                "pulled origin/main 84405cd..72aa6a9 (fast-forward)",
                "  b.txt | 1 +",
                "  1 file changed, 1 insertion(+)",
            ])
        );
        assert_eq!(GitOps.ultra(&op), v(&["ok: pulled origin/main 84405cd..72aa6a9"]));
    }

    #[test]
    fn merge_conflict_is_a_failure_and_ultra_keeps_conflict_and_abort_lines() {
        let raw = v(&[
            "Auto-merging a.txt",
            "CONFLICT (content): Merge conflict in a.txt",
            "Automatic merge failed; fix conflicts and then commit the result.",
        ]);
        let op = GitOps.parse("git merge feat", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), raw);
        assert_eq!(
            GitOps.ultra(&op),
            v(&["CONFLICT (content): Merge conflict in a.txt", "Automatic merge failed; fix conflicts and then commit the result."])
        );
    }

    #[test]
    fn commit_success_is_one_line_with_its_summary() {
        let raw = v(&["[main 5037675] commit wording", " 1 file changed, 1 insertion(+)"]);
        let op = GitOps.parse("git commit -am 'commit wording'", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), v(&["committed main 5037675 commit wording | 1 file changed, 1 insertion(+)"]));
        assert_eq!(GitOps.ultra(&op), v(&["ok: committed 5037675"]));
    }

    #[test]
    fn nothing_to_commit_and_pathspec_errors_are_failures() {
        let nothing = v(&["On branch main", "nothing to commit, working tree clean"]);
        let op = GitOps.parse("git commit -m nothing", &nothing).unwrap();
        assert_eq!(GitOps.ultra(&op), v(&["nothing to commit, working tree clean"]));
        let add = v(&["fatal: pathspec 'does-not-exist.txt' did not match any files"]);
        let add_op = GitOps.parse("git add does-not-exist.txt", &add).unwrap();
        assert_eq!(GitOps.ultra(&add_op), add);
    }

    #[test]
    fn add_success_is_empty_and_rebase_success_lists_the_commits() {
        assert_eq!(GitOps.parse("git add a.txt", &[]).unwrap(), Op::Empty);
        let raw = v(&["First, rewinding head to replay your work on top of it...", "Applying: rb"]);
        let op = GitOps.parse("git rebase main", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), v(&["rebased onto main", "  applied: rb"]));
        assert_eq!(GitOps.ultra(&op), v(&["ok: rebased 1 commit onto main"]));
    }

    #[test]
    fn fetch_lists_the_moved_refs() {
        let raw = v(&["From /srv/remote", "   84405cd..4752f17  main       -> origin/main"]);
        let op = GitOps.parse("git fetch origin", &raw).unwrap();
        assert_eq!(GitOps.normal(&op), v(&["fetched origin/main 84405cd..4752f17"]));
        assert_eq!(GitOps.ultra(&op), v(&["ok: fetched 84405cd..4752f17"]));
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let cases: Vec<(&str, Vec<String>)> = vec![
            ("git push origin main", v(&["To /srv/remote.git", "   783c81d..9d4198a  main -> main"])),
            ("git fetch origin", v(&["From /srv/remote", "   84405cd..4752f17  main       -> origin/main"])),
            ("git commit -am x", v(&["[main 5037675] commit wording", " 1 file changed, 1 insertion(+)"])),
            ("git rebase main", v(&["First, rewinding head to replay your work on top of it...", "Applying: rb"])),
            ("git pull origin main", v(&["From /srv/remote", "   84405cd..72aa6a9  main -> origin/main", "Updating 84405cd..72aa6a9", "Fast-forward", " b.txt | 1 +", " 1 file changed, 1 insertion(+)"])),
        ];
        for (cmd, raw) in cases {
            let op = GitOps.parse(cmd, &raw).unwrap();
            let normal = GitOps.normal(&op);
            assert_eq!(GitOps.facts(&normal), GitOps.facts(&raw), "{cmd}");
        }
    }

    #[test]
    fn unknown_shapes_are_not_parsed() {
        assert!(GitOps.parse("git push origin main", &v(&["hello world"])).is_none());
        assert!(GitOps.parse("git rebase --continue", &v(&["Applying: x", "weird"])).is_none());
    }
}
