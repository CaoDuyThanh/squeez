//! `journalctl` in its default short format (rewrite.md entry 9, T-283).
//!
//! A row is `<date> <HH:MM:SS> <host> <unit>[pid]: <message>`, the date being the
//! month and day as journalctl prints them (`Thg 12 01`, `Dec 01`, `Dec  1`: whatever
//! sits before the time). Lines that are not rows pass through: the `-- Logs begin
//! ... --` header, `-- Reboot --` and other `-- ` separators, a continuation line of
//! a multi-line message.
//!
//! Normal: when every row shares its date and its host, the listing prints the pair
//! once, as the marker line `# date <date> | host <host>`, right before the first
//! row, and every row starts with its time: `<HH:MM:SS> <unit>[pid]: <message>`. The
//! message stays byte for byte. Run tags and the rest are logs_tail's.
//!
//! Rules that keep the undo exact:
//! - A row is a line whose first `HH:MM:SS` token comes after a non-empty date and
//!   is followed by a host and a non-empty message. Every other line is pass-through.
//! - A listing is not factored (today's layout, logs_tail's Normal) when a row
//!   differs in date or host, when a pass-through line starts with a time (`HH:MM:SS `)
//!   or with `# date ` (it would be read back as a row or as the marker), or when a
//!   date contains ` | host `. The rule is about the output's lines, so a message
//!   starting with `# date ` on a row is not a marker: rows start with the time.
//! - The marker is read only on the line right before the first line that starts with
//!   a time; a listing without that line is not factored.
//!
//! Ultra: logs_tail's Ultra on the raw lines, so the facts Ultra kept before stay.
//!
//! Not this layout (logs_tail's Normal and Ultra, unchanged): `-o` with any format
//! but `short`, `--output=...`, `--no-hostname`.

use crate::rewrite::columns::is_clock;
use super::paths::{is_program};
use crate::rewrite::logs_tail;
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

pub struct JournalCtl;

/// The raw lines, as printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    pub lines: Vec<String>,
}

const MARKER: &str = "# date ";

/// `HH:MM:SS`.
/// A line that starts with `HH:MM:SS ` (a row of the layout, or a pass-through line
/// that must not be factored).
fn starts_with_time(line: &str) -> bool {
    line.get(..8).is_some_and(is_clock) && line.as_bytes().get(8) == Some(&b' ')
}

/// A raw row as `(date, time, host, message)`: the first time token after a non-empty
/// date, then the host, then the message (which must not be empty). `None` when the
/// line is not a row.
fn split_row(line: &str) -> Option<(&str, &str, &str, &str)> {
    // `-- ` lines are headers and separators (`-- Logs begin at ... 16:45:19 ... --`),
    // never rows, whatever times they name.
    if line.starts_with("-- ") {
        return None;
    }
    let mut from = 0;
    loop {
        let end = line[from..].find(' ').map_or(line.len(), |p| from + p);
        let tok = &line[from..end];
        if from > 1 && is_clock(tok) {
            let date = &line[..from - 1];
            let (host, rest) = line.get(end + 1..)?.split_once(' ')?;
            if host.is_empty() || rest.is_empty() {
                return None;
            }
            return Some((date, tok, host, rest));
        }
        if end >= line.len() {
            return None;
        }
        from = end + 1;
    }
}

/// The marker line `# date <date> | host <host>`, read back.
fn parse_marker(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(MARKER)?;
    let (date, host) = rest.split_once(" | host ")?;
    (!date.is_empty() && !host.is_empty() && !host.contains(' ')).then_some((date, host))
}

/// The Normal lines before run tags: the factored listing, or the lines as they are
/// when the listing is not factored.
fn factor(lines: &[String]) -> Vec<String> {
    let mut first: Option<usize> = None;
    let mut shared: Option<(&str, &str)> = None;
    for (i, line) in lines.iter().enumerate() {
        match split_row(line) {
            Some((date, _, host, _)) => {
                first.get_or_insert(i);
                match shared {
                    None => shared = Some((date, host)),
                    Some(s) if s != (date, host) => return lines.to_vec(),
                    Some(_) => {}
                }
            }
            None if starts_with_time(line) || line.starts_with(MARKER) => return lines.to_vec(),
            None => {}
        }
    }
    let (Some(first), Some((date, host))) = (first, shared) else {
        return lines.to_vec();
    };
    if date.contains(" | host ") {
        return lines.to_vec();
    }
    let mut out = Vec::with_capacity(lines.len() + 1);
    for (i, line) in lines.iter().enumerate() {
        if i == first {
            out.push(format!("{MARKER}{date} | host {host}"));
        }
        match split_row(line) {
            Some((_, time, _, rest)) => out.push(format!("{time} {rest}")),
            None => out.push(line.clone()),
        }
    }
    out
}

/// The undo of [`factor`]: the marker's date and host go back onto every row that
/// starts with a time, after the marker. Lines without a marker are returned as they are.
pub fn restore(lines: &[String]) -> Vec<String> {
    let Some(first) = lines.iter().position(|l| starts_with_time(l)) else {
        return lines.to_vec();
    };
    if first == 0 {
        return lines.to_vec();
    }
    let Some((date, host)) = parse_marker(&lines[first - 1]) else {
        return lines.to_vec();
    };
    let mut out: Vec<String> = lines[..first - 1].to_vec();
    for line in &lines[first..] {
        if starts_with_time(line) {
            out.push(format!("{date} {} {host} {}", &line[..8], &line[9..]));
        } else {
            out.push(line.clone());
        }
    }
    out
}

/// `line [xN]` read back as N copies of `line`, as the run tags of Normal.
fn expand_runs(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .flat_map(|l| match l.rsplit_once(" [x") {
            Some((text, n)) if n.ends_with(']') && n[..n.len() - 1].parse::<usize>().is_ok() => {
                let n: usize = n[..n.len() - 1].parse().unwrap_or(1);
                vec![text.to_string(); n]
            }
            _ => vec![l.clone()],
        })
        .collect()
}

impl Rewriter for JournalCtl {
    type Model = Journal;

    fn name(&self) -> &'static str {
        "journalctl"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time")
            .collect();
        let Some(first) = words.first() else {
            return false;
        };
        if !is_program(first, "journalctl") {
            return false;
        }
        // Only the default short format: any other output, and --no-hostname, are not this layout.
        let args = &words[1..];
        let mut i = 0;
        while i < args.len() {
            let w = args[i];
            match w {
                "--no-hostname" => return false,
                "-o" | "--output" => {
                    if args.get(i + 1) != Some(&"short") {
                        return false;
                    }
                    i += 1;
                }
                _ if w.starts_with("--output=") => {
                    if &w["--output=".len()..] != "short" {
                        return false;
                    }
                }
                _ if w.starts_with("-o") && !w.starts_with("--") => {
                    if &w[2..] != "short" {
                        return false;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        true
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Journal> {
        Some(Journal { lines: lines.to_vec() })
    }

    fn normal(&self, m: &Journal) -> Vec<String> {
        logs_tail::normal_lines(&factor(&m.lines))
    }

    fn ultra(&self, m: &Journal) -> Vec<String> {
        logs_tail::ultra_lines(&m.lines)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        // Both the raw lines and the Normal lines are read back to the raw rows: runs
        // expanded, the marker undone. The runs of the result are the fact set.
        let restored = restore(&expand_runs(&normal::clean_lines(lines)));
        Some(
            logs_tail::runs(&restored)
                .into_iter()
                .enumerate()
                .map(|(i, (text, n))| format!("run{i}|{n}|{text}"))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    #[test]
    fn the_date_is_everything_before_the_time_even_with_a_padded_day() {
        assert_eq!(split_row("Dec  1 15:07:21 thanh x: m"), Some(("Dec  1", "15:07:21", "thanh", "x: m")));
        assert_eq!(split_row("Thg 12 01 15:07:21 thanh breaktimer: 15 ›"), Some(("Thg 12 01", "15:07:21", "thanh", "breaktimer: 15 ›")));
        assert_eq!(split_row("15:07:21 thanh x: m"), None, "no date: not a row");
        assert_eq!(split_row("Dec 01 15:07:21 thanh"), None, "no message: not a row");
    }

    #[test]
    fn a_reboot_separator_is_not_a_row_and_passes_through() {
        let raw = v(&["Dec 01 15:07:21 thanh a: one", "-- Reboot --", "Dec 01 15:08:00 thanh a: two"]);
        assert_eq!(
            factor(&raw),
            v(&["# date Dec 01 | host thanh", "15:07:21 a: one", "-- Reboot --", "15:08:00 a: two"])
        );
    }

    #[test]
    fn a_date_or_host_change_keeps_the_whole_listing_as_it_is() {
        let date = v(&["Dec 01 15:07:21 thanh a: one", "Dec 02 15:08:00 thanh a: two"]);
        assert_eq!(factor(&date), date);
        let host = v(&["Dec 01 15:07:21 thanh a: one", "Dec 01 15:08:00 other a: two"]);
        assert_eq!(factor(&host), host);
    }

    #[test]
    fn a_continuation_that_starts_with_a_time_or_a_marker_is_not_factored() {
        let time = v(&["Dec 01 15:07:21 thanh a: one", "15:07:22 continued"]);
        assert_eq!(factor(&time), time);
        let marker = v(&["Dec 01 15:07:21 thanh a: one", "# date x | host y", "Dec 01 15:08:00 thanh a: two"]);
        assert_eq!(factor(&marker), marker);
    }

    #[test]
    fn a_message_that_starts_with_the_marker_text_is_a_row_not_a_marker() {
        let raw = v(&["Dec 01 15:07:21 thanh a: # date x | host y", "Dec 01 15:08:00 thanh a: two"]);
        let normal = factor(&raw);
        assert_eq!(normal, v(&["# date Dec 01 | host thanh", "15:07:21 a: # date x | host y", "15:08:00 a: two"]));
        assert_eq!(restore(&normal), raw);
    }

    #[test]
    fn the_default_format_matches_and_the_other_outputs_do_not() {
        assert!(JournalCtl.matches("journalctl -n 200 --no-pager"));
        assert!(JournalCtl.matches("/usr/bin/journalctl -u nginx -o short"));
        assert!(JournalCtl.matches("journalctl --output=short --no-pager"));
        assert!(!JournalCtl.matches("journalctl -o json"));
        assert!(!JournalCtl.matches("journalctl -ojson"));
        assert!(!JournalCtl.matches("journalctl -o short-iso"));
        assert!(!JournalCtl.matches("journalctl -o cat"));
        assert!(!JournalCtl.matches("journalctl --no-hostname"));
        assert!(!JournalCtl.matches("docker logs web"));
        // Those outputs keep logs_tail's Normal (the same lines, run tags only).
        let lines = v(&["a", "retry", "retry", "retry", "retry", "retry", "b"]);
        let via = for_command("journalctl -o cat").unwrap().render("journalctl -o cat", &lines, Level::Normal);
        assert_eq!(via, Some(logs_tail::normal_lines(&lines)));
    }

    #[test]
    fn an_empty_or_no_row_listing_is_logs_tail_normal() {
        let raw = v(&["-- No entries --"]);
        assert_eq!(JournalCtl.normal(&Journal { lines: raw.clone() }), logs_tail::normal_lines(&raw));
    }
}
