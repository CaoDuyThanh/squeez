//! `git blame` (rewrite.md entry 19; `docs/command-formats.md`).
//!
//! Raw, one line per source line: `<hash> (<author> <date> <time> <tz> <N>) <code>`. The
//! hash is 7 to 40 hex digits, with a `^` in front for a boundary commit; `00000000` is a
//! line not committed yet. The author is padded to the widest name of the listing, so the
//! text between `(` and the date is the name plus its padding. The date always follows the
//! author, so a name with spaces (`Not Committed Yet`) is read as it is.
//!
//! Normal: a header `<hash> <author> <date> <time> <tz>` whenever the (hash, author, date,
//! time, tz) tuple changes from the line before, then one line per source line: two
//! spaces, the line number, `) `, and the code byte for byte (its indentation too). An
//! empty code line ends at `)`. The padding goes; nothing else does.
//!
//! Ultra: `<N> lines | by author: <name> <count> (<first>..<last>); ...`. The authors are
//! listed by line count, most first (equal counts keep the order of their first line); the
//! dates are the first and last day of that author's lines. The hashes and the code are
//! cut; wrap stashes the full blame.
//!
//! Not this layout, so the generic pass: `-f`, `-e`, `-s`, `--porcelain`, `-t` and
//! `--date` change the columns (`matches` leaves them out), and any output that does not
//! read as the default form is `None` from `parse`.

use super::columns::{counted, is_clock, is_iso_date};
use crate::rewrite::git_common::{is_hex_id, subcommand};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// The options that change the columns of `git blame` (see the module docs).
const OTHER_COLUMNS: [&str; 10] = ["-f", "--show-name", "-e", "--show-email", "-s", "-p", "--porcelain", "--line-porcelain", "--incremental", "-t"];

/// One source line of the blame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The commit id as printed: `^` and the hex digits, or `00000000`.
    pub hash: String,
    /// The author name, its padding removed.
    pub author: String,
    /// `YYYY-MM-DD`, `HH:MM:SS`, and the zone `+HHMM` as printed.
    pub date: String,
    pub time: String,
    pub tz: String,
    /// The line number in the file.
    pub number: usize,
    /// The code of the line, byte for byte.
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub lines: Vec<Line>,
}

pub struct GitBlame;

impl Rewriter for GitBlame {
    type Model = Model;

    fn name(&self) -> &'static str {
        "git_blame"
    }

    fn matches(&self, cmd: &str) -> bool {
        match subcommand(cmd) {
            Some((sub, args)) => {
                sub == "blame" && !args.iter().any(|a| OTHER_COLUMNS.contains(&a.as_str()) || a.starts_with("--date"))
            }
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        Some(Model { lines: raw_lines(lines)? })
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        let mut out = Vec::with_capacity(m.lines.len() * 2);
        let mut header: Option<(&str, &str, &str, &str, &str)> = None;
        for l in &m.lines {
            let key = (l.hash.as_str(), l.author.as_str(), l.date.as_str(), l.time.as_str(), l.tz.as_str());
            if header != Some(key) {
                out.push(format!("{} {} {} {} {}", key.0, key.1, key.2, key.3, key.4));
                header = Some(key);
            }
            if l.code.is_empty() {
                out.push(format!("  {})", l.number));
            } else {
                out.push(format!("  {}) {}", l.number, l.code));
            }
        }
        out
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        let mut authors: Vec<Author> = Vec::new();
        for l in &m.lines {
            match authors.iter_mut().find(|a| a.name == l.author) {
                Some(a) => {
                    a.count += 1;
                    a.first = a.first.min(l.date.as_str());
                    a.last = a.last.max(l.date.as_str());
                }
                None => authors.push(Author { name: &l.author, count: 1, first: &l.date, last: &l.date }),
            }
        }
        // A stable sort: equal counts keep the order of the first line of each author.
        authors.sort_by_key(|a| std::cmp::Reverse(a.count));
        let by: Vec<String> = authors
            .iter()
            .map(|a| format!("{} {} ({}..{})", a.name, a.count, a.first, a.last))
            .collect();
        vec![format!("{} | by author: {}", counted(m.lines.len(), "line", "lines"), by.join("; "))]
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        // The raw listing and its Normal form give the same tuples, so they give the same facts.
        let cleaned = normal::clean_lines(lines);
        let model = raw_lines(&cleaned).or_else(|| normal_lines(&cleaned))?;
        Some(
            model
                .iter()
                .map(|l| format!("blame|{}|{}|{} {} {}|{}|{}", l.hash, l.author, l.date, l.time, l.tz, l.number, l.code))
                .collect(),
        )
    }
}

/// One author of the Ultra summary.
struct Author<'a> {
    name: &'a str,
    count: usize,
    first: &'a str,
    last: &'a str,
}

/// Whether `h` is a commit id as blame prints it: optional `^`, then 7 to 40 hex digits.
fn is_hash(h: &str) -> bool {
    is_hex_id(h.strip_prefix('^').unwrap_or(h))
}

/// `+HHMM` or `-HHMM`.
fn is_zone(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5 && (b[0] == b'+' || b[0] == b'-') && b[1..].iter().all(|c| c.is_ascii_digit())
}

/// The date, time, zone and line number that start `s`, and the length of the text up to
/// and including the `)` after the number.
fn tail_at(s: &str) -> Option<(&str, &str, &str, usize, usize)> {
    let b = s.as_bytes();
    let date = s.get(0..10)?;
    let time = s.get(11..19)?;
    let zone = s.get(20..25)?;
    if !is_iso_date(date) || !is_clock(time) || !is_zone(zone) || b.get(10) != Some(&b' ') || b.get(19) != Some(&b' ') || b.get(25) != Some(&b' ') {
        return None;
    }
    let mut i = 26;
    while b.get(i) == Some(&b' ') {
        i += 1;
    }
    let digits = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if i == digits || b.get(i) != Some(&b')') {
        return None;
    }
    Some((date, time, zone, s[digits..i].parse().ok()?, i + 1))
}

/// One raw line. `None` unless it is `<hash> (<author> <date> <time> <tz> <N>) <code>`.
fn raw_line(line: &str) -> Option<Line> {
    let (hash, rest) = line.split_once(" (")?;
    if !is_hash(hash) {
        return None;
    }
    let (at, (date, time, tz, number, end)) = rest.char_indices().find_map(|(i, _)| tail_at(&rest[i..]).map(|t| (i, t)))?;
    let author = rest[..at].trim_end();
    if author.is_empty() {
        return None;
    }
    let after = &rest[at + end..];
    let code = if after.is_empty() { "" } else { after.strip_prefix(' ')? };
    Some(Line {
        hash: hash.to_string(),
        author: author.to_string(),
        date: date.to_string(),
        time: time.to_string(),
        tz: tz.to_string(),
        number,
        code: code.to_string(),
    })
}

/// Every line of the raw listing, or `None` when one of them is not a blame line.
fn raw_lines(lines: &[String]) -> Option<Vec<Line>> {
    if lines.is_empty() {
        return None;
    }
    lines.iter().map(|l| raw_line(l)).collect()
}

/// The lines of the Normal form, rebuilt from its headers and `  N) code` lines. `None`
/// when a line is in neither form.
fn normal_lines(lines: &[String]) -> Option<Vec<Line>> {
    let mut out = Vec::new();
    let mut header: Option<Line> = None;
    for l in lines {
        if let Some(body) = l.strip_prefix("  ") {
            let current = header.as_ref()?;
            let digits = body.bytes().take_while(u8::is_ascii_digit).count();
            let number = body[..digits].parse().ok()?;
            let after = body[digits..].strip_prefix(')')?;
            let code = match after {
                "" => "",
                s => s.strip_prefix(' ')?,
            };
            out.push(Line { number, code: code.to_string(), ..current.clone() });
        } else {
            // `<hash> <author> <date> <time> <tz>`: the last three words are the date, time
            // and zone, and the first word is the hash.
            let mut words = l.rsplitn(4, ' ');
            let (tz, time, date, front) = (words.next()?, words.next()?, words.next()?, words.next()?);
            let (hash, author) = front.split_once(' ')?;
            if !is_hash(hash) || !is_iso_date(date) || !is_clock(time) || !is_zone(tz) || author.is_empty() {
                return None;
            }
            header = Some(Line {
                hash: hash.to_string(),
                author: author.to_string(),
                date: date.to_string(),
                time: time.to_string(),
                tz: tz.to_string(),
                number: 0,
                code: String::new(),
            });
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}
