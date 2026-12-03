//! `git blame` in Ultra: never mangled (T-287; the layout of T-294, rewrite.md entry 19).
//!
//! T-287: the legacy `git` handler read blame lines as `git status` entries and printed them
//! cut and joined (`00:./  16 modified`). T-294 gives `git blame` its own layout: the Ultra is
//! one summary line, `N lines | by author: <name> <count> (<first>..<last>); ...`. The oracle
//! here is independent of the content: the Ultra is that one line, its line count is the
//! input's, its author counts add up to it, and Ultra is not larger than Normal.

use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::strategies::normal::bytes;

fn config(mode: Mode) -> Config {
    Config { mode, ..Config::default() }
}


/// Whether `ultra` is the blame summary of `input_lines` lines: one line, then `name count
/// (day..day)` parts (`day` is `YYYY-MM-DD`) whose counts add up to the line count. Anything
/// else is mangled.
fn is_summary(ultra: &[String], input_lines: usize) -> bool {
    let [line] = ultra else { return false };
    let Some(rest) = line.strip_prefix(&format!("{input_lines} lines | by author: ")) else { return false };
    let mut total = 0;
    for part in rest.split("; ") {
        // `name count (YYYY-MM-DD..YYYY-MM-DD)`
        let Some(body) = part.strip_suffix(')') else { return false };
        let Some((head, days)) = body.rsplit_once(" (") else { return false };
        let Some((name, count)) = head.rsplit_once(' ') else { return false };
        let Ok(count) = count.parse::<usize>() else { return false };
        if name.is_empty() || days.len() != 22 || &days[10..12] != ".." {
            return false;
        }
        total += count;
    }
    total == input_lines
}

/// Blame lines of the shape `git blame` prints, with the boundary (`^`) and not-committed
/// rows, and words the legacy status handler reads as status (`modified`, `./`).
fn blame_fixture() -> Vec<String> {
    let mut lines = vec![
        "^1a2b3c4 (Ann Lee          2020-01-02 10:00:00 +0000  1) // boundary commit".to_string(),
        "00000000 (Not Committed Yet 2026-12-02 09:14:29 +0700  2) modified: edited here".to_string(),
    ];
    for i in 3..=60 {
        lines.push(format!(
            "ee26ad12 (claudioemmanuel   2026-03-23 00:55:44 -0300 {i:>3}) let v{i} = \"./src/x{i}.rs\"; // modified"
        ));
    }
    lines
}

// T-294: the Ultra is the summary line (entry 19), not input lines; the check is `is_summary`.
#[test]
fn git_blame_ultra_is_the_summary_of_the_input() {
    let raw = blame_fixture();
    for cmd in ["git blame src/filter.rs", "git blame -L 1,8 src/filter.rs"] {
        let ultra = filter::compress(cmd, raw.clone(), &config(Mode::Ultra));
        assert!(is_summary(&ultra, raw.len()), "{cmd}: Ultra is not the summary: {ultra:?}");
        let normal = filter::compress(cmd, raw.clone(), &config(Mode::Normal));
        assert!(bytes(&ultra) <= bytes(&normal), "{cmd}: Ultra is not larger than Normal");
    }
}

// T-294: the same oracle on this repository's real `git blame`, where git can run.
#[test]
fn git_blame_of_this_repository_is_summarised_in_ultra() {
    let Ok(out) = std::process::Command::new("git")
        .args(["blame", "src/filter.rs"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/"))
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
    if raw.len() < 20 {
        return;
    }
    let ultra = filter::compress("git blame src/filter.rs", raw.clone(), &config(Mode::Ultra));
    assert!(is_summary(&ultra, raw.len()), "real blame: Ultra is not the summary: {ultra:?}");
}
