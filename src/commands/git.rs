use crate::commands::Handler;
use crate::config::Config;
use crate::strategies::{dedup, grouping, smart_filter, truncation};

pub struct GitHandler;

/// Whether `cmd` is a git command whose output this handler mangles (T-287): `blame`,
/// `cherry`, `rev-list` and `stash show` print lines that its status logic reads as
/// file entries (`src/  12 modified`). Such a command takes the generic renderer in
/// Ultra, whatever flags it has. The subcommand is the first word after `git` that is
/// not an option (`-C <dir>` and `-c <key=value>` take their value).
pub fn generic_in_ultra(cmd: &str) -> bool {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let Some(git_at) = words.iter().position(|w| *w == "git" || w.ends_with("/git")) else {
        return false;
    };
    let mut i = git_at + 1;
    while i < words.len() {
        let w = words[i];
        match w {
            "-C" | "-c" | "--git-dir" | "--work-tree" => i += 2,
            _ if w.starts_with('-') => i += 1,
            "blame" | "cherry" | "rev-list" => return true,
            "stash" => return words.get(i + 1) == Some(&"show"),
            _ => return false,
        }
    }
    false
}

impl Handler for GitHandler {
    fn compress(&self, cmd: &str, lines: Vec<String>, config: &Config) -> Vec<String> {
        let lines = smart_filter::apply(lines);
        let lines = dedup::apply(lines, config.dedup_min);

        if cmd.contains("log") {
            return truncation::apply(lines, config.git_log_max_commits, truncation::Keep::Head);
        }
        if cmd.contains("diff") {
            return truncation::apply(lines, config.git_diff_max_lines, truncation::Keep::Head);
        }
        // status, branch, etc.
        let lines = grouping::group_files_by_dir(lines, 4);
        truncation::apply(lines, 60, truncation::Keep::Head)
    }
}
