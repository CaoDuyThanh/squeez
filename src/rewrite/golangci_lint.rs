//! `golangci-lint run` with the default text output.
//!
//! Each issue is `path:line:col: message (linter)`, followed by its source line
//! and a caret line, both starting with a tab (kept verbatim as continuation lines).
//! golangci-lint prints no severity and no footer, so its issues are `findings`.
//! Any line that is neither an issue nor a continuation makes `parse` return `None`.

use crate::rewrite::eslint::{
    command_words, facts_with, is_tool, normal_lines, split_loc, ultra_lines, Diag, Lint, Sev,
};
use crate::rewrite::{Facts, Rewriter};

pub struct GolangciLint;

impl Rewriter for GolangciLint {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "golangci_lint"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words = command_words(cmd);
        is_tool(&words, "golangci-lint") && words.get(1) == Some(&"run")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_golangci(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_golangci)
    }
}

/// `main.go:6:2: ineffectual assignment to x (ineffassign)`.
fn parse_issue(l: &str) -> Option<Diag> {
    let (loc, rest) = l.split_once(": ")?;
    let (file, line, col) = split_loc(loc)?;
    let body = rest.strip_suffix(')')?;
    let open = body.rfind(" (")?;
    let message = &body[..open];
    let linter = &body[open + 2..];
    if linter.is_empty() || linter.contains(' ') || message.is_empty() {
        return None;
    }
    Some(Diag::new(file, line, col, Sev::Finding, linter, message))
}

pub fn parse_golangci(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with('\t') {
            m.diags.last_mut()?.extra.push(l.clone());
            continue;
        }
        m.diags.push(parse_issue(l)?);
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const OUT: &[&str] = &[
        "main.go:6:2: ineffectual assignment to x (ineffassign)",
        "\tx := 1",
        "\t^",
        "util/strs.go:9:1: undefined: strings.Foo (typecheck)",
    ];

    #[test]
    fn parses_issues_with_their_frames() {
        let m = parse_golangci(&v(OUT)).unwrap();
        assert_eq!(m.diags.len(), 2);
        assert_eq!(m.diags[0].rule, "ineffassign");
        assert_eq!(m.diags[0].message, "ineffectual assignment to x");
        assert_eq!(m.diags[0].extra.len(), 2);
        assert_eq!(m.diags[1].sev, Sev::Finding);
        assert_eq!(m.diags[1].col, 1);
    }

    #[test]
    fn an_unknown_line_is_not_parsed() {
        assert!(parse_golangci(&v(&["level=warning msg=\"config\""])).is_none());
        assert!(parse_golangci(&v(&["\tcontinuation without an issue"])).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_golangci(&v(OUT)).unwrap();
        let back = crate::rewrite::eslint::decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(back.diags, m.diags);
    }

    #[test]
    fn matches_golangci_run_only() {
        assert!(GolangciLint.matches("golangci-lint run ./..."));
        assert!(!GolangciLint.matches("golangci-lint version"));
        assert!(!GolangciLint.matches("grep golangci-lint log"));
    }
}
