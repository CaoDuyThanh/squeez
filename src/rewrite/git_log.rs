//! `git log`, default (medium) format, `--stat`, `--oneline`, and a custom
//! `--format` (`docs/command-formats.md` section 2.3).
//!
//! Medium output is parsed into commits: the `commit <sha>` line (with its
//! decoration), the header lines between it and `Author:` (`Merge:`, `gpg:`), the
//! author's name and email, the date and time, the timezone, the message (subject,
//! then body lines, blank lines included), and the `--stat` block when asked. A
//! line the parser cannot rebuild byte for byte is not understood: `None`, and the
//! output takes the generic pass. `--oneline` and a custom `--format` have no commit
//! headers to read: their lines are kept as they are, and Ultra caps them.
//!
//! Normal (rewrite.md entry 8, option B): the author and timezone once on the first
//! line (`author <name> <email> | tz <tz>`, taken from the first commit). Each
//! commit then has its `<sha> [(decoration)] <date> <time>` line, a line
//! `author ... | tz ...` only when its author or timezone differs from the first
//! commit's, its header lines (`Merge:`, `gpg:`) verbatim, its message at two
//! spaces (a blank message line is empty), and its `--stat` block verbatim after one
//! blank line. Commits are separated by one blank line. The weekday is dropped: it
//! follows from the date.
//!
//! Why a blank message line cannot be confused with the blank line between commits
//! (the undo relies on it): git strips trailing blank lines from a message, so the
//! last line of a message is never blank. Every message line starts with two spaces,
//! and a blank line is a message line only when the next non-blank line is one. The
//! separator is followed by a commit's hash line, or by the `--stat` block, which
//! starts with one space.
//!
//! With more than one distinct (author, timezone) pair (rewrite.md entry 13), the
//! pairs come first, once each: `a<n> <author> | tz <tz>`, numbered by first
//! appearance. Each commit's hash line then ends with its id (` a<n>`) and carries no
//! author or timezone line. A listing with one pair keeps the layout above.
//!
//! Ultra (entry 13): one header line `<n> commits <oldest>..<newest> | <author> <count>,
//! ...` (counted over every commit), then one row per commit of the newest
//! `ULTRA_COMMITS` (T-302): the short id, ` M` for a merge, the decoration in
//! parentheses, and the subject. Bodies and stats are cut. More than that many commits
//! end with `+N older commit(s)`. Oneline and custom-format lines: at most
//! `ULTRA_COMMITS` lines then `+N older`.

use crate::rewrite::{Facts, Rewriter};
use super::columns::more_counted;
use crate::strategies::normal;

use super::columns::counted;
use super::git_common::{capped, is_hex_id, short};

/// The most rows an Ultra lists: the newest commits of a log, and the lines of a
/// `--oneline` or custom-format listing. Counts are never capped, only rows (T-302).
const ULTRA_COMMITS: usize = 20;

/// One commit of the medium format, as the lossless layout keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogCommit {
    /// The full id as printed.
    pub sha: String,
    /// The text between the parentheses after the id: `HEAD -> main, origin/main`.
    pub decoration: Option<String>,
    /// The header lines between the id and `Author:` (`Merge: a b`, `gpg: ...`), verbatim.
    pub extras: Vec<String>,
    /// The author's name, without the email.
    pub author: String,
    pub email: String,
    /// The day, `2026-11-27`.
    pub date: String,
    /// The time, `10:33:00`.
    pub time: String,
    /// The timezone, `+0700`.
    pub tz: String,
    /// The message lines, dedented from four spaces to none: the subject first, then
    /// the body. A blank line is empty.
    pub message: Vec<String>,
    /// The `--stat` lines, verbatim (each starts with one space); empty without `--stat`.
    pub stat: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Model {
    /// Medium format, with `--stat` when asked.
    Log(Vec<LogCommit>),
    /// `--oneline` or a custom `--format`: the lines, verbatim.
    Lines(Vec<String>),
}

pub struct GitLog;

impl Rewriter for GitLog {
    type Model = Model;

    fn name(&self) -> &'static str {
        "git_log"
    }

    fn matches(&self, cmd: &str) -> bool {
        super::git_common::is_sub(cmd, "log") && !super::git_common::is_patch_log(cmd)
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Model> {
        if has_custom_format(cmd) {
            return Some(Model::Lines(lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect()));
        }
        if lines.first().is_some_and(|l| l.starts_with("commit ")) {
            return parse_log(lines).map(Model::Log);
        }
        if !lines.is_empty() && lines.iter().all(|l| oneline_entry(l)) {
            return Some(Model::Lines(lines.to_vec()));
        }
        None
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        match m {
            Model::Log(cs) => normal_log(cs),
            Model::Lines(ls) => ls.clone(),
        }
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        match m {
            Model::Log(cs) => ultra_log(cs),
            Model::Lines(ls) => {
                let (kept, more) = capped(ls, ULTRA_COMMITS);
                let mut out = kept;
                if more > 0 {
                    out.push(format!("+{more} older"));
                }
                out
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        if cleaned.first().is_some_and(|l| l.starts_with("commit ")) {
            return parse_log(&cleaned).map(|cs| facts_log(&cs));
        }
        if cleaned.first().is_some_and(|l| l.starts_with("author ") || id_line(l).is_some()) {
            return decode_log(&cleaned).map(|cs| facts_log(&cs));
        }
        if !cleaned.is_empty() && cleaned.iter().all(|l| oneline_entry(l)) {
            return Some(cleaned.iter().map(|l| format!("line:{l}")).collect());
        }
        None
    }
}

/// `--format=...` or `--pretty=...` with a value other than the medium, full,
/// fuller, oneline and raw formats: the output has no commit headers.
fn has_custom_format(cmd: &str) -> bool {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    words.iter().enumerate().any(|(i, w)| {
        let value = w
            .strip_prefix("--format=")
            .or_else(|| w.strip_prefix("--pretty="))
            .or_else(|| (matches!(*w, "--format" | "--pretty")).then(|| words.get(i + 1).copied()).flatten());
        value.is_some_and(|v| !matches!(v, "medium" | "full" | "fuller" | "oneline" | "raw"))
    })
}

/// A `--oneline` line: a short id, a space, and the subject (which may be empty).
fn oneline_entry(l: &str) -> bool {
    match l.split_once(' ') {
        Some((id, _)) => is_hex_id(id),
        None => is_hex_id(l),
    }
}

// ── Lossless medium layout (option B) ────────────────────────────────────────

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The weekday of a date (Sakamoto's method), for a date git printed.
fn weekday(year: u32, month: u32, day: u32) -> &'static str {
    const OFFSET: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let w = (y + y / 4 - y / 100 + y / 400 + OFFSET[month as usize - 1] + day) % 7;
    WEEKDAYS[w as usize]
}

fn is_full_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// `Date:   Fri Nov 27 10:35:34 2026 +0700`, from the stored day, time and zone.
/// git prints the day without padding (`Nov 3`).
fn date_line(date: &str, time: &str, tz: &str) -> Option<String> {
    let mut parts = date.split('-');
    let year: u32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let month_name = MONTHS.get(month.checked_sub(1)? as usize)?;
    Some(format!("Date:   {} {month_name} {day} {time} {year} {tz}", weekday(year, month, day)))
}

/// `Name <mail>` → (name, mail).
fn split_author(who: &str) -> Option<(String, String)> {
    let who = who.strip_suffix('>')?;
    let (name, email) = who.rsplit_once(" <")?;
    Some((name.to_string(), email.to_string()))
}

/// A commit's hash line: `<sha> [(decoration)] <date> <time>`.
fn hash_line(c: &LogCommit) -> String {
    match &c.decoration {
        Some(d) => format!("{} ({d}) {} {}", c.sha, c.date, c.time),
        None => format!("{} {} {}", c.sha, c.date, c.time),
    }
}

/// The fields of a hash line, or `None` when it is not one.
fn hash_fields(line: &str) -> Option<(String, Option<String>, String, String)> {
    let (head, time) = line.rsplit_once(' ')?;
    let (head, date) = head.rsplit_once(' ')?;
    let (sha, decoration) = match head.split_once(" (") {
        Some((sha, d)) => (sha, Some(d.strip_suffix(')')?.to_string())),
        None => (head, None),
    };
    let well_formed = is_full_sha(sha) && date.len() == 10 && time.len() == 8;
    well_formed.then(|| (sha.to_string(), decoration, date.to_string(), time.to_string()))
}

fn is_hash_line(line: &str) -> bool {
    line.split(' ').next().is_some_and(is_full_sha)
}

/// A `--stat` line: one leading space and no second one (a message line has two).
fn is_stat_line(l: &str) -> bool {
    l.starts_with(' ') && !l.starts_with("  ")
}

/// The first line of the layout: `author <name> <email> | tz <tz>`.
fn header_parts(line: &str) -> Option<(String, String, String)> {
    let (author, tz) = line.strip_prefix("author ")?.split_once(" | tz ")?;
    let (name, email) = split_author(author)?;
    Some((name, email, tz.to_string()))
}

/// The distinct (author, timezone) pairs in first-appearance order, and each commit's
/// pair as a 1-based id. The author is `Name <email>` as git prints it.
fn pair_ids(cs: &[LogCommit]) -> (Vec<(String, String)>, Vec<usize>) {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut ids = Vec::with_capacity(cs.len());
    for c in cs {
        let key = (format!("{} <{}>", c.author, c.email), c.tz.clone());
        let id = match pairs.iter().position(|p| *p == key) {
            Some(at) => at + 1,
            None => {
                pairs.push(key);
                pairs.len()
            }
        };
        ids.push(id);
    }
    (pairs, ids)
}

/// The layout with ids (rewrite.md entry 13): one line per pair, then the commits. A hash
/// line ends with its commit's id and has no author or timezone line of its own.
fn normal_ids(cs: &[LogCommit], pairs: &[(String, String)], ids: &[usize]) -> Vec<String> {
    let mut out: Vec<String> =
        pairs.iter().enumerate().map(|(k, (who, tz))| format!("a{} {who} | tz {tz}", k + 1)).collect();
    for (i, c) in cs.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.push(format!("{} a{}", hash_line(c), ids[i]));
        out.extend(c.extras.iter().cloned());
        out.extend(c.message.iter().map(|m| if m.is_empty() { String::new() } else { format!("  {m}") }));
        if !c.stat.is_empty() {
            out.push(String::new());
            out.extend(c.stat.iter().cloned());
        }
    }
    out
}

/// The Normal form of a listing (option B; with ids when there is more than one pair).
/// See the module doc.
pub(super) fn normal_log(cs: &[LogCommit]) -> Vec<String> {
    let (pairs, ids) = pair_ids(cs);
    if pairs.len() > 1 {
        return normal_ids(cs, &pairs, &ids);
    }
    let Some(first) = cs.first() else {
        return Vec::new();
    };
    let mut out = vec![format!("author {} <{}> | tz {}", first.author, first.email, first.tz)];
    for (i, c) in cs.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        out.push(hash_line(c));
        let mut own = Vec::new();
        if c.author != first.author || c.email != first.email {
            own.push(format!("author {} <{}>", c.author, c.email));
        }
        if c.tz != first.tz {
            own.push(format!("tz {}", c.tz));
        }
        if !own.is_empty() {
            out.push(own.join(" | "));
        }
        out.extend(c.extras.iter().cloned());
        out.extend(c.message.iter().map(|m| if m.is_empty() { String::new() } else { format!("  {m}") }));
        if !c.stat.is_empty() {
            out.push(String::new());
            out.extend(c.stat.iter().cloned());
        }
    }
    out
}

/// A line of the id table, `a<n> <name> <email> | tz <tz>`: (n, name, email, tz).
fn id_line(l: &str) -> Option<(usize, String, String, String)> {
    let (num, rest) = l.strip_prefix('a')?.split_once(' ')?;
    let n: usize = num.parse().ok()?;
    let (who, tz) = rest.split_once(" | tz ")?;
    let (name, email) = split_author(who)?;
    Some((n, name, email, tz.to_string()))
}

/// Reads a Normal listing back into commits: the T-282 layout (its first line is
/// `author ...`) or the layout with ids (its first lines are the id table). `None` when
/// a line is not one.
pub(super) fn decode_log(lines: &[String]) -> Option<Vec<LogCommit>> {
    if lines.first()?.starts_with("author ") {
        decode_single(lines)
    } else {
        decode_ids(lines)
    }
}

/// Reads the layout with ids (`normal_ids`) back into commits. `None` when a line is not one.
fn decode_ids(lines: &[String]) -> Option<Vec<LogCommit>> {
    let n = lines.len();
    let mut pairs: Vec<(String, String, String)> = Vec::new();
    let mut i = 0;
    while let Some((k, name, email, tz)) = lines.get(i).and_then(|l| id_line(l)) {
        if k != pairs.len() + 1 {
            return None;
        }
        pairs.push((name, email, tz));
        i += 1;
    }
    if pairs.len() < 2 {
        return None;
    }
    let mut commits = Vec::new();
    while i < n {
        if lines[i].is_empty() {
            i += 1;
            continue;
        }
        let (head, id) = lines[i].rsplit_once(' ')?;
        let k: usize = id.strip_prefix('a')?.parse().ok()?;
        let (name, email, tz) = pairs.get(k.checked_sub(1)?)?.clone();
        let (sha, decoration, date, time) = hash_fields(head)?;
        let mut c = LogCommit { sha, decoration, author: name, email, date, time, tz, ..LogCommit::default() };
        i += 1;
        // The layout with ids has no author or timezone line of its own.
        if i < n && (lines[i].starts_with("author ") || lines[i].starts_with("tz ")) {
            return None;
        }
        while i < n && !lines[i].is_empty() && !lines[i].starts_with(' ') && !is_hash_line(&lines[i]) {
            c.extras.push(lines[i].clone());
            i += 1;
        }
        i = read_message(lines, i, "  ", &mut c.message);
        if c.message.is_empty() {
            return None;
        }
        i = read_stat(lines, i, &mut c.stat);
        commits.push(c);
        if i < n && !lines[i].is_empty() {
            return None;
        }
    }
    (!commits.is_empty()).then_some(commits)
}

/// Reads the T-282 layout (option B) back into commits. `None` when a line is not one.
fn decode_single(lines: &[String]) -> Option<Vec<LogCommit>> {
    let n = lines.len();
    let (name, email, tz) = header_parts(lines.first()?)?;
    let mut commits = Vec::new();
    let mut i = 1;
    while i < n {
        if lines[i].is_empty() {
            i += 1;
            continue;
        }
        let (sha, decoration, date, time) = hash_fields(&lines[i])?;
        let mut c = LogCommit {
            sha,
            decoration,
            author: name.clone(),
            email: email.clone(),
            date,
            time,
            tz: tz.clone(),
            ..LogCommit::default()
        };
        i += 1;
        if i < n && (lines[i].starts_with("author ") || lines[i].starts_with("tz ")) {
            for part in lines[i].split(" | ") {
                if let Some(who) = part.strip_prefix("author ") {
                    let (a, e) = split_author(who)?;
                    c.author = a;
                    c.email = e;
                } else if let Some(t) = part.strip_prefix("tz ") {
                    c.tz = t.to_string();
                } else {
                    return None;
                }
            }
            i += 1;
        }
        while i < n && !lines[i].is_empty() && !lines[i].starts_with(' ') && !is_hash_line(&lines[i]) {
            c.extras.push(lines[i].clone());
            i += 1;
        }
        i = read_message(lines, i, "  ", &mut c.message);
        if c.message.is_empty() {
            return None;
        }
        i = read_stat(lines, i, &mut c.stat);
        commits.push(c);
        if i < n && !lines[i].is_empty() {
            return None;
        }
    }
    (!commits.is_empty()).then_some(commits)
}

/// Reads message lines that start with `indent` from `lines[i..]` into `out`. A run
/// of blank lines is part of the message only when an indented line follows it.
/// Returns the index of the first line that is not part of the message.
fn read_message(lines: &[String], mut i: usize, indent: &str, out: &mut Vec<String>) -> usize {
    let n = lines.len();
    while i < n {
        let l = &lines[i];
        if let Some(text) = l.strip_prefix(indent) {
            out.push(text.to_string());
            i += 1;
        } else if l.is_empty() {
            let mut j = i;
            while j < n && lines[j].is_empty() {
                j += 1;
            }
            if j < n && lines[j].starts_with(indent) {
                out.extend((i..j).map(|_| String::new()));
                i = j;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    i
}

/// Reads a `--stat` block from `lines[i..]`, after the one blank line that
/// separates it from the message. Returns the index after the block.
fn read_stat(lines: &[String], mut i: usize, out: &mut Vec<String>) -> usize {
    let n = lines.len();
    if i < n && lines[i].is_empty() {
        let mut j = i;
        while j < n && lines[j].is_empty() {
            j += 1;
        }
        if j < n && is_stat_line(&lines[j]) {
            i = j;
        }
    }
    while i < n && is_stat_line(&lines[i]) {
        out.push(lines[i].clone());
        i += 1;
    }
    i
}

/// Reads medium output into commits, and returns `None` for any line it cannot
/// rebuild byte for byte (the id line, the author and the date line are checked).
pub(super) fn parse_log(lines: &[String]) -> Option<Vec<LogCommit>> {
    let n = lines.len();
    let mut commits = Vec::new();
    let mut i = 0;
    loop {
        while i < n && lines[i].is_empty() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let rest = lines[i].strip_prefix("commit ")?;
        let (sha, decoration) = match rest.split_once(" (") {
            Some((sha, d)) => (sha, Some(d.strip_suffix(')')?.to_string())),
            None => (rest, None),
        };
        if !is_full_sha(sha) {
            return None;
        }
        let mut c = LogCommit { sha: sha.to_string(), decoration, ..LogCommit::default() };
        i += 1;
        let mut author_seen = false;
        while i < n && !lines[i].is_empty() {
            let l = lines[i].as_str();
            if let Some(who) = l.strip_prefix("Author: ") {
                if author_seen {
                    return None;
                }
                let (name, email) = split_author(who)?;
                if format!("Author: {name} <{email}>") != l {
                    return None;
                }
                c.author = name;
                c.email = email;
                author_seen = true;
            } else if let Some(when) = l.strip_prefix("Date:") {
                if !author_seen {
                    return None;
                }
                let parts: Vec<&str> = when.split_whitespace().collect();
                let [wd, mon, day, time, year, tz] = parts.as_slice() else {
                    return None;
                };
                let month = MONTHS.iter().position(|m| m == mon)? as u32 + 1;
                let day: u32 = day.parse().ok()?;
                let year: u32 = year.parse().ok()?;
                let date = format!("{year:04}-{month:02}-{day:02}");
                if weekday(year, month, day) != *wd || date_line(&date, time, tz)? != l {
                    return None;
                }
                c.date = date;
                c.time = time.to_string();
                c.tz = tz.to_string();
            } else {
                if author_seen {
                    return None;
                }
                c.extras.push(l.to_string());
            }
            i += 1;
        }
        if !author_seen || c.date.is_empty() {
            return None;
        }
        // The blank line between the header and the message.
        if i < n && lines[i].is_empty() {
            i += 1;
        }
        i = read_message(lines, i, "    ", &mut c.message);
        if c.message.is_empty() {
            return None;
        }
        i = read_stat(lines, i, &mut c.stat);
        commits.push(c);
        // The next commit follows a blank separator, or the listing ends.
        if i < n && !lines[i].is_empty() {
            return None;
        }
    }
    (!commits.is_empty()).then_some(commits)
}

/// The facts of a listing: every commit field the layout must keep, the full id,
/// the author name and email, the date and time, the timezone, the header lines,
/// the whole message and the `--stat` block. The weekday is not a fact: it follows
/// from the date.
pub(super) fn facts_log(cs: &[LogCommit]) -> Facts {
    cs.iter()
        .map(|c| {
            format!(
                "commit|{}|{:?}|{:?}|{}|{}|{}|{}|{}|{:?}|{:?}",
                c.sha, c.decoration, c.extras, c.author, c.email, c.date, c.time, c.tz, c.message, c.stat
            )
        })
        .collect()
}

/// Ultra (rewrite.md entry 13): one header line, `<n> commits <oldest>..<newest> | <author>
/// <count>, ...` (the authors by name, in first-appearance order), then one row per commit:
/// the short id, ` M` for a merge, the decoration in parentheses, and the subject. The
/// bodies and the stat are cut. The header counts every commit; the rows are the newest
/// `ULTRA_COMMITS` (T-302), and the rest is `+N older commit` / `+N older commits`.
fn ultra_log(cs: &[LogCommit]) -> Vec<String> {
    let mut authors: Vec<(&str, usize)> = Vec::new();
    for c in cs {
        match authors.iter_mut().find(|(name, _)| *name == c.author) {
            Some((_, k)) => *k += 1,
            None => authors.push((c.author.as_str(), 1)),
        }
    }
    let oldest = cs.iter().map(|c| c.date.as_str()).min().unwrap_or("");
    let newest = cs.iter().map(|c| c.date.as_str()).max().unwrap_or("");
    let who: Vec<String> = authors.iter().map(|(name, k)| format!("{name} {k}")).collect();
    let mut out = vec![format!("{} {oldest}..{newest} | {}", counted(cs.len(), "commit", "commits"), who.join(", "))];
    let (shown, more) = capped(cs, ULTRA_COMMITS);
    out.extend(shown.iter().map(ultra_row));
    if more > 0 {
        out.push(more_counted(more, "older commit", "older commits"));
    }
    out
}

/// One commit as an Ultra row: the short id, ` M` for a merge, the decoration in
/// parentheses, and the subject. Shared with `git show` (`git_diff`), which prints its
/// commit the same way.
pub(super) fn ultra_row(c: &LogCommit) -> String {
    let mut row = short(&c.sha).to_string();
    if c.extras.iter().any(|l| l.starts_with("Merge:")) {
        row.push_str(" M");
    }
    if let Some(d) = &c.decoration {
        row.push_str(&format!(" ({d})"));
    }
    row.push(' ');
    row.push_str(c.message.first().map_or("", String::as_str));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const SHA: &str = "836fae05ab6c73aae902647529ce3b6bd45e0e90";

    #[test]
    fn weekday_follows_from_the_date() {
        assert_eq!(weekday(2026, 11, 23), "Mon");
        assert_eq!(weekday(2026, 1, 1), "Thu");
        assert_eq!(weekday(2000, 2, 29), "Tue");
    }

    #[test]
    fn a_commit_round_trips_through_the_layout() {
        let raw = v(&[
            &format!("commit {SHA}"),
            "Author: Thanh Cao <thanh@example.com>",
            "Date:   Mon Nov 23 10:33:00 2026 +0700",
            "",
            "    fix: one",
            "",
            "    Body.",
        ]);
        let cs = parse_log(&raw).unwrap();
        let normal = normal_log(&cs);
        assert_eq!(normal[0], "author Thanh Cao <thanh@example.com> | tz +0700");
        assert_eq!(normal[1], format!("{SHA} 2026-11-23 10:33:00"));
        assert_eq!(normal[2], "  fix: one");
        assert_eq!(normal[3], "");
        assert_eq!(normal[4], "  Body.");
        assert_eq!(decode_log(&normal).unwrap(), cs);
    }

    #[test]
    fn a_day_git_prints_without_padding_is_rebuilt_the_same_way() {
        let raw = v(&[
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Sun Nov 3 10:33:00 2024 +0000",
            "",
            "    s",
        ]);
        assert!(parse_log(&raw).is_some());
        let padded = v(&[
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Sun Nov  3 10:33:00 2024 +0000",
            "",
            "    s",
        ]);
        assert!(parse_log(&padded).is_none(), "a padded day is not rebuilt, so it is not read");
    }

    #[test]
    fn a_wrong_weekday_is_not_read() {
        let raw = v(&[
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Tue Nov 23 10:33:00 2026 +0700",
            "",
            "    s",
        ]);
        assert!(parse_log(&raw).is_none());
    }

    #[test]
    fn a_blank_message_line_before_an_indented_line_is_message_and_a_separator_is_not() {
        let raw = v(&[
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Mon Nov 23 10:33:00 2026 +0700",
            "",
            "    s",
            "",
            "    b",
            "",
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Mon Nov 23 10:33:00 2026 +0700",
            "",
            "    t",
        ]);
        let cs = parse_log(&raw).unwrap();
        assert_eq!(cs[0].message, v(&["s", "", "b"]));
        assert_eq!(cs[1].message, v(&["t"]));
    }

    #[test]
    fn two_pairs_get_ids_and_each_hash_line_ends_with_its_id() {
        // Entry 13: with more than one (author, timezone) pair the pairs are listed once with
        // ids, and each hash line ends with its id (the own-line form is for one pair only).
        let cs = vec![
            LogCommit { sha: SHA.into(), author: "A".into(), email: "a@x".into(), date: "2026-11-23".into(), time: "10:00:00".into(), tz: "+0700".into(), message: vec!["s".into()], ..LogCommit::default() },
            LogCommit { sha: SHA.into(), author: "B".into(), email: "b@x".into(), date: "2026-11-22".into(), time: "10:00:00".into(), tz: "-0300".into(), message: vec!["t".into()], ..LogCommit::default() },
        ];
        let normal = normal_log(&cs);
        assert_eq!(normal[0], "a1 A <a@x> | tz +0700");
        assert_eq!(normal[1], "a2 B <b@x> | tz -0300");
        assert!(normal[2].ends_with(" a1"), "{normal:?}");
        assert!(normal[5].ends_with(" a2"), "{normal:?}");
        assert_eq!(decode_log(&normal).unwrap(), cs);
    }

    #[test]
    fn the_oneline_and_custom_formats_are_not_this_layout() {
        assert!(GitLog.parse("git log --oneline", &v(&["836fae0 fix: one"])).is_some());
        assert!(matches!(GitLog.parse("git log --format='%h %s'", &v(&["x y"])), Some(Model::Lines(_))));
    }

    #[test]
    fn the_shared_facts_hold_for_the_whole_message() {
        let raw = v(&[
            &format!("commit {SHA}"),
            "Author: Dev <d@x>",
            "Date:   Mon Nov 23 10:33:00 2026 +0700",
            "",
            "    s",
            "",
            "    b",
        ]);
        let f = GitLog.facts(&raw).unwrap();
        let normal = GitLog.normal(&GitLog.parse("git log", &raw).unwrap());
        assert_eq!(GitLog.facts(&normal).unwrap(), f);
    }
}
