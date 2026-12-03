//! Shared helpers for the git families (`docs/command-formats.md` section 2.3).
//!
//! The git families are `git_status`, `git_log`, `git_diff` (diff and show),
//! `git_refs` (branch, stash list, tag) and `git_ops` (push, pull, fetch, commit,
//! add, merge, rebase). Each owns one file; they share how a command line is read
//! (`git -C dir --no-pager status` is the `status` subcommand) and how a sha is
//! shortened.

/// Global options of `git` that take no value.
const FLAG_OPTIONS: [&str; 5] = ["--no-pager", "-P", "--no-optional-locks", "--bare", "--literal-pathspecs"];
/// Global options of `git` whose value is the next word.
const VALUE_OPTIONS: [&str; 3] = ["-C", "-c", "--exec-path"];

/// The subcommand of a `git` command line and the words after it. `None` when
/// the command is not `git ...` or has no subcommand. Launchers (`env`, `time`,
/// `VAR=value`) before `git` are skipped, as in the other families.
pub fn subcommand(cmd: &str) -> Option<(String, Vec<String>)> {
    let all: Vec<&str> = cmd.split_whitespace().collect();
    let at = all
        .iter()
        .position(|w| !(w.contains('=') || *w == "env" || *w == "time"))?;
    let first = all[at];
    if first != "git" && !first.ends_with("/git") {
        return None;
    }
    let mut rest = all[at + 1..].iter().copied().peekable();
    while let Some(w) = rest.peek().copied() {
        if VALUE_OPTIONS.contains(&w) {
            rest.next();
            rest.next();
        } else if FLAG_OPTIONS.contains(&w) || w.starts_with("--git-dir=") || w.starts_with("--work-tree=") {
            rest.next();
        } else {
            break;
        }
    }
    let sub = rest.next()?.to_string();
    Some((sub, rest.map(str::to_string).collect()))
}

/// Whether `cmd` is `git <sub> ...`.
pub fn is_sub(cmd: &str, sub: &str) -> bool {
    subcommand(cmd).is_some_and(|(s, _)| s == sub)
}

/// Whether `cmd` is a `git log` that prints each commit's patch (`-p`, `-u`, `--patch`): the
/// commit and its diff, which the diff family reads as it reads `git show` (T-300 #5).
pub fn is_patch_log(cmd: &str) -> bool {
    subcommand(cmd).is_some_and(|(s, args)| s == "log" && args.iter().any(|a| matches!(a.as_str(), "-p" | "-u" | "--patch")))
}

/// The short form of a commit id: the first seven characters, as git prints it
/// by default.
pub fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// Whether `s` is a hexadecimal object id of 7 to 40 characters.
pub fn is_hex_id(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// `n` items then `+N more` when there are more than `max`.
pub fn capped<T: Clone>(items: &[T], max: usize) -> (Vec<T>, usize) {
    let kept = items.iter().take(max).cloned().collect();
    (kept, items.len().saturating_sub(max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subcommand_skips_launchers_and_global_options() {
        assert_eq!(subcommand("git status").unwrap().0, "status");
        assert_eq!(subcommand("git -C repo --no-pager log -n 2").unwrap(), ("log".into(), vec!["-n".into(), "2".into()]));
        assert_eq!(subcommand("env LANG=C time git push origin main").unwrap().0, "push");
        assert_eq!(subcommand("/usr/bin/git diff --cached").unwrap().0, "diff");
        assert!(subcommand("grep git status").is_none());
        assert!(subcommand("git").is_none());
    }

    #[test]
    fn short_and_hex() {
        assert_eq!(short("81f0d7e5b60b7ab4777832c8e1aff85a55795adb"), "81f0d7e");
        assert_eq!(short("abc"), "abc");
        assert!(is_hex_id("783c81d"));
        assert!(!is_hex_id("783C81D"));
        assert!(!is_hex_id("abc"));
    }

    #[test]
    fn capped_counts_the_rest() {
        let (kept, more) = capped(&[1, 2, 3, 4], 2);
        assert_eq!(kept, vec![1, 2]);
        assert_eq!(more, 2);
    }
}
