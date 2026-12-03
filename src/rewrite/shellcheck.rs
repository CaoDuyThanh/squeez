//! `shellcheck` with the default (tty-style) output.
//!
//! Each finding starts with `In <file> line <n>:`, then the source line, then a
//! caret line `^-- SCnnnn: message` (an optional `(level)` after the code is kept as
//! part of the message). Lines after the caret (`Did you mean:` blocks) belong to
//! the finding. The source line, caret and suggestions are continuation lines,
//! kept verbatim. Shellcheck prints no footer, so its findings are `findings`.

use super::columns::is_digits;
use crate::rewrite::eslint::{
    command_words, facts_with, is_tool, normal_lines, ultra_lines, Diag, Lint, Sev,
};
use crate::rewrite::{Facts, Rewriter};

pub struct Shellcheck;

impl Rewriter for Shellcheck {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "shellcheck"
    }

    fn matches(&self, cmd: &str) -> bool {
        is_tool(&command_words(cmd), "shellcheck")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_shellcheck(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_shellcheck)
    }
}

/// `In deploy.sh line 7:` as (file, line).
fn parse_header(l: &str) -> Option<(&str, u32)> {
    let body = l.strip_prefix("In ")?.strip_suffix(':')?;
    let (file, line) = body.rsplit_once(" line ")?;
    Some((file, line.parse().ok()?))
}

/// `       ^-- SC2086: message` or `^--^ SC2086 (info): message`, as (code, message).
fn parse_caret(l: &str) -> Option<(&str, String)> {
    let t = l.trim_start();
    if !t.starts_with('^') {
        return None;
    }
    let pos = t.find(" SC")?;
    if !t[..pos].bytes().all(|b| b == b'^' || b == b'-') {
        return None;
    }
    let after = &t[pos + 1..];
    let code_end = after.find(|c: char| !c.is_ascii_alphanumeric())?;
    let code = &after[..code_end];
    if code.len() < 3 || !is_digits(&code[2..]) {
        return None;
    }
    let rest = &after[code_end..];
    let (level, rest) = match rest.strip_prefix(" (") {
        Some(r) => {
            let close = r.find(')')?;
            (Some(&r[..close]), &r[close + 1..])
        }
        None => (None, rest),
    };
    let text = rest.strip_prefix(": ")?.trim();
    let message = match level {
        Some(level) => format!("({level}) {text}"),
        None => text.to_string(),
    };
    Some((code, message))
}

/// A finding under construction: its header, then its frame lines.
struct Pending {
    diag: Diag,
    caret: bool,
}

pub fn parse_shellcheck(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut pending: Option<Pending> = None;
    for l in lines {
        if let Some((file, line)) = parse_header(l) {
            if let Some(p) = pending.take() {
                m.diags.push(finish(p)?);
            }
            pending = Some(Pending {
                diag: Diag::new(file, line, 0, Sev::Finding, "", ""),
                caret: false,
            });
            continue;
        }
        let Some(p) = pending.as_mut() else {
            if l.trim().is_empty() {
                continue;
            }
            return None;
        };
        if !p.caret {
            if let Some((code, message)) = parse_caret(l) {
                p.diag.rule = code.to_string();
                p.diag.message = message;
                p.caret = true;
            }
        }
        p.diag.extra.push(l.clone());
    }
    if let Some(p) = pending.take() {
        m.diags.push(finish(p)?);
    }
    Some(m)
}

/// Trailing blank lines are not part of the finding. A finding without its caret
/// line is not understood.
fn finish(mut p: Pending) -> Option<Diag> {
    if !p.caret {
        return None;
    }
    while p.diag.extra.last().is_some_and(|l| l.trim().is_empty()) {
        p.diag.extra.pop();
    }
    Some(p.diag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::eslint::facts_of;

    use crate::rewrite::testutil::v;

    const OUT: &[&str] = &[
        "In deploy.sh line 7:",
        "rm -rf $BUILD_DIR/artifacts",
        "       ^-- SC2086: Double quote to prevent globbing and word splitting.",
        "",
        "Did you mean:",
        "rm -rf \"$BUILD_DIR\"/artifacts",
        "",
        "In deploy.sh line 14:",
        "rm -rf $BUILD_DIR/artifacts",
        "       ^-- SC2086 (info): Double quote to prevent globbing.",
    ];

    #[test]
    fn parses_findings_with_their_frames() {
        let m = parse_shellcheck(&v(OUT)).unwrap();
        assert_eq!(m.diags.len(), 2);
        assert_eq!(m.diags[0].file, "deploy.sh");
        assert_eq!(m.diags[0].line, 7);
        assert_eq!(m.diags[0].rule, "SC2086");
        assert_eq!(m.diags[0].extra.len(), 5);
        assert_eq!(m.diags[1].message, "(info) Double quote to prevent globbing.");
    }

    #[test]
    fn a_finding_without_a_caret_is_not_parsed() {
        assert!(parse_shellcheck(&v(&["In a.sh line 1:", "echo $x", ""])).is_none());
    }

    #[test]
    fn text_before_the_first_finding_is_not_parsed() {
        assert!(parse_shellcheck(&v(&["hello"])).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_shellcheck(&v(OUT)).unwrap();
        let back = crate::rewrite::eslint::decode_normal(&normal_lines(&m)).unwrap();
        // Blank continuation lines are layout: the facts ignore them, the struct keeps them.
        assert_eq!(facts_of(&back), facts_of(&m));
        assert_eq!(back.diags.len(), m.diags.len());
    }

    #[test]
    fn matches_shellcheck_only() {
        assert!(Shellcheck.matches("shellcheck deploy.sh"));
        assert!(Shellcheck.matches("/usr/bin/shellcheck -x a.sh"));
        assert!(!Shellcheck.matches("grep shellcheck log"));
    }
}
