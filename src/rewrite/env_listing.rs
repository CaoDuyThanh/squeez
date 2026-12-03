//! `env` and `printenv` with no command to run (`docs/command-formats.md` section 2.4).
//!
//! Every line is `KEY=value` (the key is a shell name). A value may hold spaces; a
//! line that is not `KEY=...` is not understood: `None`.
//!
//! Normal (rewrite.md entry 3): in a PATH-like value, every repeated non-empty entry
//! becomes `=N`, N being the 1-based position of its first occurrence. Positions
//! count empty entries, and an empty entry is never replaced.
//!
//! A value is PATH-like when its name ends in `PATH` (PATH, MANPATH, LD_LIBRARY_PATH,
//! PYTHONPATH, ...) or is CLASSPATH, XDG_DATA_DIRS or XDG_CONFIG_DIRS, or when it has
//! at least three repeated entries. The name list keeps the rewrite to variables
//! known to be path lists. The repeat count admits any other colon list that repeats
//! itself. A value with no repeat (a URL, TERM_PROGRAM) is never rewritten, since
//! nothing in it can become `=N`.
//!
//! A value with an entry that already begins with `=` is left alone, since its `=N`
//! would be read as a back-reference. The first rewritten variable gets the note
//! line `# NAME: =N repeats entry N` above it, once. The rewrite is applied only
//! when the whole output, note line included, is smaller than the raw listing.
//!
//! Ultra: `N variables: KEY1, KEY2, ...` (the keys only: no value appears in the
//! Ultra form, so a secret's value is never shown there), at most 40 keys then
//! `+N more`. Ultra reads the raw lines and is unchanged by the Normal rewrite.

use std::collections::{HashMap, HashSet};
use super::paths::{base_name};

use crate::rewrite::columns::more_marker;
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;
use crate::strategies::normal::bytes;

const ULTRA_KEYS: usize = 40;
/// A non-PATH-named value is a path list when it repeats at least this many entries.
const MIN_REPEATS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    pub lines: Vec<String>,
}

pub struct EnvListing;

fn is_key(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The note line that goes above the first rewritten variable.
fn note_line(name: &str) -> String {
    format!("# {name}: =N repeats entry N")
}

/// The variable name a note line names, when `line` is a note line.
fn note_name(line: &str) -> Option<&str> {
    let body = line.strip_prefix("# ")?.strip_suffix(" repeats entry N")?;
    let name = body.strip_suffix(": =N")?;
    is_key(name).then_some(name)
}

fn is_path_like_name(name: &str) -> bool {
    name.ends_with("PATH") || matches!(name, "CLASSPATH" | "XDG_DATA_DIRS" | "XDG_CONFIG_DIRS")
}

/// The number of non-empty entries that repeat an earlier entry.
fn repeats(entries: &[&str]) -> usize {
    let mut seen = HashSet::new();
    entries.iter().filter(|e| !e.is_empty() && !seen.insert(**e)).count()
}

/// The value with its repeats replaced by `=N`, or `None` when the variable is not
/// rewritten (not PATH-like, an entry begins with `=`, or nothing repeats).
fn back_references(name: &str, value: &str) -> Option<String> {
    let entries: Vec<&str> = value.split(':').collect();
    if !is_path_like_name(name) && repeats(&entries) < MIN_REPEATS {
        return None;
    }
    if entries.iter().any(|e| e.starts_with('=')) {
        return None;
    }
    let mut first: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::with_capacity(entries.len());
    let mut changed = false;
    for (i, e) in entries.iter().enumerate() {
        if e.is_empty() {
            out.push(String::new());
            continue;
        }
        match first.get(*e) {
            Some(n) => {
                out.push(format!("={n}"));
                changed = true;
            }
            None => {
                first.insert(*e, i + 1);
                out.push((*e).to_string());
            }
        }
    }
    changed.then(|| out.join(":"))
}

/// The whole listing with back-references, the note line above the first rewritten
/// variable. `None` when nothing is rewritten or the output is not smaller.
fn back_referenced(lines: &[String]) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(lines.len() + 1);
    let mut first: Option<(usize, &str)> = None;
    for line in lines {
        let (name, value) = line.split_once('=')?;
        match back_references(name, value) {
            Some(new) => {
                if first.is_none() {
                    first = Some((out.len(), name));
                }
                out.push(format!("{name}={new}"));
            }
            None => out.push(line.clone()),
        }
    }
    let (at, name) = first?;
    out.insert(at, note_line(name));
    let before: usize = bytes(lines);
    let after: usize = bytes(&out);
    (after < before).then_some(out)
}

/// The value with each `=N` replaced by the entry at position N (already expanded).
/// `=` alone, or a position past the entries before it, is an ordinary entry.
fn expand(value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for e in value.split(':') {
        let expanded = match e.strip_prefix('=').and_then(|n| n.parse::<usize>().ok()) {
            Some(n) if n >= 1 && n <= out.len() => out[n - 1].clone(),
            _ => e.to_string(),
        };
        out.push(expanded);
    }
    out.join(":")
}

/// A `KEY=value` line with its back-references expanded. A line without `=` is kept.
fn expand_line(line: &str) -> String {
    match line.split_once('=') {
        Some((key, value)) => format!("{key}={}", expand(value)),
        None => line.to_string(),
    }
}

impl Rewriter for EnvListing {
    type Model = Env;

    fn name(&self) -> &'static str {
        "env_listing"
    }

    /// `env` or `printenv`, alone or with only `KEY=value` arguments (which set
    /// variables and still print the environment): a listing, since no command runs.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().collect();
        match words.split_first() {
            Some((first, rest)) => {
                let base = base_name(first);
                (base == "env" || base == "printenv") && rest.iter().all(|w| w.contains('=') && !w.starts_with('-'))
            }
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Env> {
        if lines.is_empty() {
            return None;
        }
        for l in lines {
            let (key, _) = l.split_once('=')?;
            if !is_key(key) {
                return None;
            }
        }
        Some(Env { lines: lines.to_vec() })
    }

    fn normal(&self, e: &Env) -> Vec<String> {
        back_referenced(&e.lines).unwrap_or_else(|| e.lines.clone())
    }

    fn ultra(&self, e: &Env) -> Vec<String> {
        let keys: Vec<&str> = e.lines.iter().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
        let mut line = format!("{} variables: ", keys.len());
        line.push_str(&keys.iter().take(ULTRA_KEYS).cloned().collect::<Vec<_>>().join(", "));
        if keys.len() > ULTRA_KEYS {
            line.push_str(&format!(", {}", more_marker(keys.len() - ULTRA_KEYS)));
        }
        vec![line]
    }

    /// The facts are the variables with their values expanded, so a rewritten PATH
    /// has the facts of the PATH it came from. The note line is not a fact.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let kept: Vec<String> = cleaned
            .iter()
            .filter(|l| note_name(l).is_none())
            .map(|l| expand_line(l))
            .collect();
        let e = self.parse("env", &kept)?;
        Some(e.lines.into_iter().map(|l| format!("var:{l}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    #[test]
    fn a_value_with_double_spaces_is_kept_byte_for_byte_in_normal() {
        let raw = v(&["FOO=a  b", "PATH=/usr/bin  /bin", "HOME=/home/x"]);
        let e = EnvListing.parse("env", &raw).unwrap();
        assert_eq!(EnvListing.normal(&e), raw);
        assert_eq!(for_command("env").unwrap().render("env", &raw, Level::Normal).unwrap(), raw);
    }

    #[test]
    fn ultra_is_the_count_and_the_keys_only() {
        let raw = v(&["FOO=a  b", "API_TOKEN=abc123", "HOME=/home/x"]);
        let e = EnvListing.parse("env", &raw).unwrap();
        assert_eq!(EnvListing.ultra(&e), v(&["3 variables: FOO, API_TOKEN, HOME"]));
        assert!(!EnvListing.ultra(&e)[0].contains("abc123"));
    }

    #[test]
    fn a_command_to_run_is_not_a_listing_and_other_text_is_not_parsed() {
        assert!(EnvListing.matches("env"));
        assert!(EnvListing.matches("printenv"));
        assert!(!EnvListing.matches("env node app.js"));
        assert!(!EnvListing.matches("env FOO=1 node app.js"));
        assert!(EnvListing.parse("env", &v(&["not a variable line"])).is_none());
    }

    #[test]
    fn repeats_become_the_position_of_the_first_occurrence() {
        assert_eq!(
            back_references("PATH", "/a/long/bin:/b/long/bin:/a/long/bin:/b/long/bin").unwrap(),
            "/a/long/bin:/b/long/bin:=1:=2"
        );
    }

    #[test]
    fn empty_entries_count_as_positions_and_are_never_replaced() {
        assert_eq!(back_references("PATH", ":/x/bin::/x/bin:").unwrap(), ":/x/bin::=2:");
    }

    #[test]
    fn a_value_beginning_an_entry_with_equals_is_left_alone() {
        assert!(back_references("PATH", "/x/bin:=1:/x/bin").is_none());
    }

    #[test]
    fn a_non_path_name_needs_three_repeats() {
        assert!(back_references("URL", "https://example.com:8080/a").is_none());
        assert!(back_references("MODE", "a:b:a").is_none(), "one repeat is not a list");
        assert!(back_references("MODE", "a:b:a:b:a").is_some(), "three repeats is a list");
    }

    #[test]
    fn expand_undoes_back_references() {
        assert_eq!(expand("/a/long/bin:/b:=1::=2:=2"), "/a/long/bin:/b:/a/long/bin::/b:/b");
        let original = "/a/long/bin:/b:/a/long/bin::/b:/b";
        let rewritten = back_references("PATH", original).expect("repeats");
        assert_eq!(rewritten, "/a/long/bin:/b:=1::=2:=2");
        assert_eq!(expand(&rewritten), original);
    }
}
