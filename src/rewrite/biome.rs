//! Biome lint: `biome check` and `biome lint` with the default (pretty) reporter.
//!
//! Each violation is a header `path:line:col lint/group/rule  [FIXABLE]  ━━━`,
//! then a body whose first `  ! message` (warning) or `  × message` (error) line
//! is the message. The code frame and the help lines are not part of the model.
//! Footers: `Checked N files in Xms. No fixes applied.` (trailer, verbatim),
//! `Found N errors.` and `Found N warnings.` (checked against the violations),
//! and the `lint ━━━` summary block that repeats the error count (implied).
//!
//! A header whose rule is not a `group/rule` id is a configuration diagnostic
//! (`deserialize  DEPRECATED`), so `parse` returns `None` for it.

use crate::rewrite::eslint::{
    command_words, count_of, facts_with, ultra_lines, normal_lines, split_loc, Diag, Lint,
    Reported, Sev,
};
use crate::rewrite::{Facts, Rewriter};

pub struct Biome;

impl Rewriter for Biome {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "biome"
    }

    fn matches(&self, cmd: &str) -> bool {
        let words = command_words(cmd);
        words.first().is_some_and(|w| *w == "biome" || w.ends_with("/biome"))
            && matches!(words.get(1), Some(&"check" | &"lint"))
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_biome(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        facts_with(lines, parse_biome)
    }
}

/// `src/a.js:1:5 lint/correctness/noUnusedVariables  FIXABLE  ━━━`.
fn parse_header(l: &str) -> Option<Diag> {
    let idx = l.find(" ━")?;
    let tokens: Vec<&str> = l[..idx].split_whitespace().collect();
    let (loc, rule, fixable) = match tokens.as_slice() {
        [loc, rule] => (*loc, *rule, false),
        [loc, rule, "FIXABLE"] => (*loc, *rule, true),
        _ => return None,
    };
    if !rule.contains('/') {
        return None;
    }
    let (file, line, col) = split_loc(loc)?;
    let mut d = Diag::new(file, line, col, Sev::Error, rule, "");
    d.fixable = fixable;
    Some(d)
}

/// `Found 1 error.` or `Found 5 warnings.`.
fn parse_found(l: &str) -> Option<Reported> {
    let body = l.strip_prefix("Found ")?.strip_suffix('.')?;
    if let Some(n) = count_of(body, "error", "errors") {
        return Some(Reported { errors: Some(n), ..Reported::default() });
    }
    let n = count_of(body, "warning", "warnings")?;
    Some(Reported { warnings: Some(n), ..Reported::default() })
}

pub fn parse_biome(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut footer = Reported::default();
    // The current violation still waiting for its message line.
    let mut waiting = false;
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with(' ') {
            if waiting {
                if let Some(msg) = l.strip_prefix("  ! ") {
                    let d = m.diags.last_mut()?;
                    d.sev = Sev::Warning;
                    d.message = msg.trim().to_string();
                    waiting = false;
                } else if let Some(msg) = l.strip_prefix("  × ") {
                    let d = m.diags.last_mut()?;
                    d.sev = Sev::Error;
                    d.message = msg.trim().to_string();
                    waiting = false;
                }
            }
            continue;
        }
        if l.starts_with("lint ━") {
            // The summary block that repeats the error count: implied by `Found`.
            if waiting {
                return None;
            }
            continue;
        }
        if let Some(d) = parse_header(l) {
            if waiting {
                return None;
            }
            m.diags.push(d);
            waiting = true;
            continue;
        }
        if l.starts_with("Checked ") {
            m.tail.push(l.clone());
            continue;
        }
        let r = parse_found(l)?;
        footer.errors = footer.errors.or(r.errors);
        footer.warnings = footer.warnings.or(r.warnings);
    }
    if waiting {
        return None;
    }
    m.fixable = m.diags.iter().filter(|d| d.fixable).count();
    if !m.agrees_with(&footer) {
        return None;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const OUT: &[&str] = &[
        "src/a.js:1:5 lint/correctness/noUnusedVariables  FIXABLE  ━━━━━━━━━━",
        "",
        "  ! This variable unused is unused.",
        "",
        "  > 1 │ var unused = 1;",
        "      │     ^^^^^^",
        "",
        "src/b.js:6:12 lint/suspicious/noDoubleEquals  FIXABLE  ━━━━━━━━━━",
        "",
        "  × Using == may be unsafe if you are relying on type coercion.",
        "",
        "Checked 2 files in 2ms. No fixes applied.",
        "Found 1 error.",
        "Found 1 warning.",
        "lint ━━━━━━━━━━",
        "",
        "  × Some errors were emitted while running checks.",
    ];

    #[test]
    fn parses_violations_severity_and_fixable() {
        let m = parse_biome(&v(OUT)).unwrap();
        assert_eq!(m.diags.len(), 2);
        assert_eq!(m.diags[0].sev, Sev::Warning);
        assert_eq!(m.diags[1].sev, Sev::Error);
        assert_eq!(m.diags[1].message, "Using == may be unsafe if you are relying on type coercion.");
        assert_eq!(m.fixable, 2);
        assert_eq!(m.tail, vec!["Checked 2 files in 2ms. No fixes applied.".to_string()]);
    }

    #[test]
    fn a_configuration_diagnostic_is_not_parsed() {
        let lines = v(&[
            "biome.json:1:73 deserialize  DEPRECATED  ━━━━━━━━━━",
            "",
            "  i The use of the recommended field has been deprecated.",
        ]);
        assert!(parse_biome(&lines).is_none());
    }

    #[test]
    fn a_footer_that_disagrees_is_not_parsed() {
        let mut lines = v(OUT);
        lines[12] = "Found 3 errors.".to_string();
        assert!(parse_biome(&lines).is_none());
    }

    #[test]
    fn a_header_without_a_message_is_not_parsed() {
        let lines = v(&["src/a.js:1:5 lint/correctness/noVar  ━━━━━━━━━━", "", "Checked 1 file."]);
        assert!(parse_biome(&lines).is_none());
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        let m = parse_biome(&v(OUT)).unwrap();
        let normal = normal_lines(&m);
        let back = crate::rewrite::eslint::decode_normal(&normal).unwrap();
        assert_eq!(back.diags, m.diags);
        assert_eq!(back.tail, m.tail);
    }

    #[test]
    fn matches_biome_check_and_lint_only() {
        assert!(Biome.matches("biome check src"));
        assert!(Biome.matches("npx @biomejs/biome lint ."));
        assert!(Biome.matches("node_modules/.bin/biome check ."));
        assert!(!Biome.matches("biome format ."));
        assert!(!Biome.matches("grep biome log"));
    }
}
