//! `mypy` text output, with or without `--show-column-numbers`.
//!
//! Each diagnostic is `path:line[:col]: error|warning|note: message  [code]`. A note
//! carries no code. Footers: `Found N errors in M files (checked K source files)`
//! (the count and file total are checked against the diagnostics; the parenthesised
//! part is kept as a trailer) and `Success: no issues found in N source files`
//! (a clean run, trailer verbatim).

use crate::rewrite::eslint::{
    command_words, count_of, facts_with, is_tool, split_loc, ultra_lines, normal_lines, Diag,
    Lint, Reported, Sev,
};
use crate::rewrite::{Facts, Rewriter};

pub struct Mypy;

impl Rewriter for Mypy {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "mypy"
    }

    fn matches(&self, cmd: &str) -> bool {
        is_tool(&command_words(cmd), "mypy")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_mypy(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_mypy)
    }
}

/// `path:line[:col]: error: message  [code]`, or a note.
fn parse_diag_line(l: &str) -> Option<Diag> {
    for (word, sev) in [("error", Sev::Error), ("warning", Sev::Warning), ("note", Sev::Note)] {
        let needle = format!(": {word}: ");
        let Some(pos) = l.find(&needle) else { continue };
        let (file, line, col) = split_loc(&l[..pos])?;
        let mut message = &l[pos + needle.len()..];
        let mut rule = "";
        if message.ends_with(']') {
            if let Some(cut) = message.rfind("  [") {
                rule = &message[cut + 3..message.len() - 1];
                message = &message[..cut];
            }
        }
        return Some(Diag::new(file, line, col, sev, rule, message.trim()));
    }
    None
}

/// `Found 4 errors in 1 file (checked 3 source files)` as (counts, trailer).
fn parse_found(l: &str) -> Option<(Reported, Option<String>)> {
    let body = l.strip_prefix("Found ")?;
    let (errors, rest) = body.split_once(" in ")?;
    let errors = count_of(errors, "error", "errors")?;
    let (files, trailer) = match rest.split_once(" (") {
        Some((files, paren)) => (files, Some(format!("({paren}"))),
        None => (rest, None),
    };
    let files = count_of(files, "file", "files")?;
    let r = Reported { errors: Some(errors), files: Some(files), ..Reported::default() };
    Some((r, trailer))
}

pub fn parse_mypy(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut footer: Option<Reported> = None;
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with(char::is_whitespace) {
            return None;
        }
        if let Some(d) = parse_diag_line(l) {
            m.diags.push(d);
            continue;
        }
        if footer.is_some() {
            return None;
        }
        if let Some((r, trailer)) = parse_found(l) {
            footer = Some(r);
            m.tail.extend(trailer);
            continue;
        }
        if l.starts_with("Success: ") {
            m.tail.push(l.clone());
            continue;
        }
        return None;
    }
    if let Some(r) = &footer {
        if !m.agrees_with(r) {
            return None;
        }
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const OUT: &[&str] = &[
        "services/handler.py:5: error: Incompatible return value type (got \"str\", expected \"int\")  [return-value]",
        "services/handler.py:5: note: See https://mypy.rtfd.io/en/stable/_refs.html#code-return-value",
        "services/other.py:9:4: error: Name \"x\" is not defined  [name-defined]",
        "Found 2 errors in 2 files (checked 3 source files)",
    ];

    #[test]
    fn parses_errors_notes_and_the_footer() {
        let m = parse_mypy(&v(OUT)).unwrap();
        assert_eq!(m.diags.len(), 3);
        assert_eq!(m.diags[0].rule, "return-value");
        assert_eq!(m.diags[0].message, "Incompatible return value type (got \"str\", expected \"int\")");
        assert_eq!(m.diags[1].sev, Sev::Note);
        assert_eq!(m.diags[1].rule, "");
        assert_eq!((m.diags[2].line, m.diags[2].col), (9, 4));
        assert_eq!(m.tail, vec!["(checked 3 source files)".to_string()]);
    }

    #[test]
    fn a_footer_that_disagrees_is_not_parsed() {
        let mut lines = v(OUT);
        lines[3] = "Found 3 errors in 2 files (checked 3 source files)".to_string();
        assert!(parse_mypy(&lines).is_none());
    }

    #[test]
    fn unknown_shape_is_not_parsed() {
        assert!(parse_mypy(&v(&["mypy: can't read file 'x.py'"])).is_none());
        assert!(parse_mypy(&v(&["  indented"])).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_mypy(&v(OUT)).unwrap();
        let back = crate::rewrite::eslint::decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(back.diags, m.diags);
        assert_eq!(back.tail, m.tail);
    }

    #[test]
    fn matches_mypy_only() {
        assert!(Mypy.matches("mypy services"));
        assert!(Mypy.matches("python3 -m mypy --strict ."));
        assert!(!Mypy.matches("grep mypy log"));
    }
}
