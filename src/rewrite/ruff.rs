//! `ruff check` with the default (full) output format.
//!
//! Each violation is a header `CODE [*] message` (`[*]` when fixable), then a
//! ` --> path:line:col` line, then a code frame and optional `help:` / `note:`
//! lines up to the next blank line. The frame and help text are not part of the
//! model. Footers: `Found N errors.` and `[*] N fixable with ...` (checked against
//! the violations), and `All checks passed!` (trailer, verbatim).

use super::columns::is_digits;
use crate::rewrite::eslint::{
    command_words, count_of, decode_normal, facts_of, is_tool, normal_lines, split_loc,
    ultra_lines, Diag, Lint, Reported, Sev,
};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

pub struct Ruff;

impl Rewriter for Ruff {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "ruff"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words = command_words(cmd);
        is_tool(&words, "ruff") && words.get(1) == Some(&"check")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_ruff(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let model = if crate::rewrite::eslint::is_normal_layout(&cleaned) {
            decode_normal(&cleaned)?
        } else {
            parse_ruff(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

/// `F401 [*] `os` imported but unused` as (code, fixable, message).
fn parse_header(l: &str) -> Option<(&str, bool, &str)> {
    let (code, rest) = l.split_once(' ')?;
    let letters = code.bytes().take_while(u8::is_ascii_uppercase).count();
    let digits = &code[letters..];
    let well_formed = (1..=4).contains(&letters)
        && (1..=4).contains(&digits.len())
        && is_digits(digits);
    if !well_formed {
        return None;
    }
    let (fixable, message) = match rest.strip_prefix("[*] ") {
        Some(m) => (true, m),
        None => (false, rest),
    };
    Some((code, fixable, message.trim()))
}

/// `Found 8 errors.` or `Found 1 error.`.
fn parse_found(l: &str) -> Option<Reported> {
    let n = count_of(l.strip_prefix("Found ")?.strip_suffix('.')?, "error", "errors")?;
    Some(Reported { errors: Some(n), ..Reported::default() })
}

/// `[*] 3 fixable with `--fix` (...)`.
fn parse_fixable_footer(l: &str) -> Option<usize> {
    let rest = l.strip_prefix("[*] ")?;
    let (n, tail) = rest.split_once(' ')?;
    if !tail.starts_with("fixable") {
        return None;
    }
    n.parse().ok()
}

pub fn parse_ruff(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut footer = Reported::default();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        i += 1;
        if l.trim().is_empty() {
            continue;
        }
        if let Some((code, fixable, message)) = parse_header(l) {
            let loc = lines.get(i)?.trim_start().strip_prefix("--> ")?;
            let (file, line, col) = split_loc(loc)?;
            let mut d = Diag::new(file, line, col, Sev::Error, code, message);
            d.fixable = fixable;
            m.diags.push(d);
            i += 1;
            // The frame and help lines run to the blank line that ends the block.
            while i < lines.len() && !lines[i].trim().is_empty() && !is_footer(&lines[i]) {
                i += 1;
            }
            continue;
        }
        if let Some(r) = parse_found(l) {
            footer.errors = r.errors;
            continue;
        }
        if let Some(n) = parse_fixable_footer(l) {
            footer.fixable = Some(n);
            continue;
        }
        if l.starts_with("All checks passed!") || l.starts_with("No fixes available") {
            m.tail.push(l.clone());
            continue;
        }
        return None;
    }
    m.fixable = m.diags.iter().filter(|d| d.fixable).count();
    if !m.agrees_with(&footer) {
        return None;
    }
    Some(m)
}

fn is_footer(l: &str) -> bool {
    l.starts_with("Found ") || l.starts_with("[*] ") || l.starts_with("All checks passed!")
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const OUT: &[&str] = &[
        "F401 [*] `os` imported but unused",
        " --> app/models.py:1:8",
        "  |",
        "1 | import os",
        "  |        ^^",
        "  |",
        "help: Remove unused import: `os`",
        "",
        "E722 Do not use bare `except`",
        "  --> app/models.py:18:5",
        "   |",
        "",
        "Found 2 errors.",
        "[*] 1 fixable with `--fix`.",
    ];

    #[test]
    fn parses_violations_with_fixable_marker() {
        let m = parse_ruff(&v(OUT)).unwrap();
        assert_eq!(m.diags.len(), 2);
        assert_eq!(m.diags[0].rule, "F401");
        assert!(m.diags[0].fixable);
        assert_eq!((m.diags[1].line, m.diags[1].col), (18, 5));
        assert_eq!(m.fixable, 1);
    }

    #[test]
    fn a_footer_that_disagrees_is_not_parsed() {
        let mut lines = v(OUT);
        lines[12] = "Found 3 errors.".to_string();
        assert!(parse_ruff(&lines).is_none());
    }

    #[test]
    fn unknown_shape_is_not_parsed() {
        assert!(parse_ruff(&v(&["hello", "world"])).is_none());
        assert!(parse_ruff(&v(&["F401 unused", "not a location line"])).is_none());
    }

    #[test]
    fn passing_run_is_a_trailer_only() {
        let m = parse_ruff(&v(&["All checks passed!"])).unwrap();
        assert!(m.diags.is_empty());
        assert_eq!(ultra_lines(&m), vec!["ok: clean".to_string()]);
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_ruff(&v(OUT)).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(back.diags, m.diags);
        assert_eq!(back.fixable, m.fixable);
    }

    #[test]
    fn matches_ruff_check_only() {
        assert!(Ruff.matches("ruff check app"));
        assert!(Ruff.matches("uv run ruff check ."));
        assert!(!Ruff.matches("ruff format ."));
        assert!(!Ruff.matches("grep ruff log"));
    }
}
