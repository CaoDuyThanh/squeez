//! `tsc` (`docs/command-formats.md` section 2.2).
//!
//! The raw form is one diagnostic per line, `file(line,col): error TSxxxx: message`,
//! with continuation lines (indented explanations) under it. The model is the shared
//! [`Lint`]; the footer `Found N errors in M files.`, when a tsc version prints it,
//! is checked against the diagnostics and dropped (the header states the same facts).
//!
//! Normal: `errors: N in M files`, then the diagnostics grouped by file with each
//! line and its continuation lines verbatim.
//!
//! Ultra: `error: N in M files`, then per error `file:line TSxxxx message` (first 30),
//! then `+N more codes: TS2322 x5, ...` for the rest.

use super::columns::counted;
use crate::rewrite::eslint::{
    command_words, count_of, decode_normal_header, facts_of, group_by_file, is_tool, Diag, Lint,
    Reported, Sev,
};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// Diagnostics printed in Ultra before the code summary.
const ULTRA_LIMIT: usize = 30;

pub struct Tsc;

impl Rewriter for Tsc {
    type Model = Lint;

    fn name(&self) -> &'static str {
        "tsc"
    }

    fn matches(&self, cmd: &str) -> bool {
        is_tool(&command_words(cmd), "tsc")
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Lint> {
        parse_tsc(lines)
    }

    fn normal(&self, m: &Lint) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Lint) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let model = match cleaned.first().and_then(|l| decode_normal_header(l)) {
            Some(_) => decode_normal(&cleaned)?,
            None => parse_tsc(&cleaned)?,
        };
        Some(facts_of(&model))
    }
}

/// `file(line,col): error TS2322: message`, or `None`.
fn parse_diag_line(l: &str) -> Option<Diag> {
    for (word, sev) in [(": error TS", Sev::Error), (": warning TS", Sev::Warning)] {
        let Some(pos) = l.find(word) else { continue };
        let loc = l[..pos].strip_suffix(')')?;
        let open = loc.rfind('(')?;
        let file = &loc[..open];
        let (line, col) = loc[open + 1..].split_once(',')?;
        let line: u32 = line.parse().ok()?;
        let col: u32 = col.parse().ok()?;
        // `error TS2322` then `: `, then the message.
        let (head, message) = l[pos + 2..].split_once(": ")?;
        let code = head.split_once(' ')?.1;
        if !code.starts_with("TS") || file.is_empty() {
            return None;
        }
        return Some(Diag::new(file, line, col, sev, code, message.trim()));
    }
    None
}

/// `Found 6 errors in 3 files.` or `Found 1 error.`.
fn parse_found(l: &str) -> Option<Reported> {
    let body = l.strip_prefix("Found ")?.strip_suffix('.')?;
    let (errors, files) = match body.split_once(" in ") {
        Some((e, f)) => (e, Some(f)),
        None => (body, None),
    };
    let errors = count_of(errors, "error", "errors")?;
    let files = match files {
        Some(f) => Some(count_of(f, "file", "files")?),
        None => None,
    };
    Some(Reported { errors: Some(errors), files, ..Reported::default() })
}

/// Parses the raw tsc output. `None` for any line that is not a diagnostic, a
/// continuation line, or the footer.
pub fn parse_tsc(lines: &[String]) -> Option<Lint> {
    let mut m = Lint::default();
    let mut footer: Option<Reported> = None;
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with(char::is_whitespace) {
            m.diags.last_mut()?.extra.push(l.clone());
            continue;
        }
        if let Some(d) = parse_diag_line(l) {
            m.diags.push(d);
            continue;
        }
        if footer.is_some() {
            return None;
        }
        footer = Some(parse_found(l)?);
    }
    if let Some(r) = &footer {
        if !m.agrees_with(r) {
            return None;
        }
    }
    Some(m)
}

fn header(m: &Lint) -> String {
    let c = m.counts();
    let mut parts = Vec::new();
    if c.errors > 0 {
        parts.push(format!("errors: {}", c.errors));
    }
    if c.warnings > 0 {
        parts.push(format!("warnings: {}", c.warnings));
    }
    format!("{} in {}", parts.join(" | "), counted(c.files, "file", "files"))
}

fn raw_line(d: &Diag) -> String {
    format!("{}({},{}): {} {}: {}", d.file, d.line, d.col, d.sev.word(), d.rule, d.message)
}

/// `errors: N in M files`, then the diagnostics grouped by file, verbatim.
pub fn normal_lines(m: &Lint) -> Vec<String> {
    if m.diags.is_empty() {
        return Vec::new();
    }
    let mut out = vec![header(m)];
    for (_, diags) in group_by_file(&m.diags) {
        for d in diags {
            out.push(raw_line(d));
            out.extend(d.extra.iter().cloned());
        }
    }
    out
}

/// `error: N in M files`, then the first 30 errors, then a code summary.
pub fn ultra_lines(m: &Lint) -> Vec<String> {
    let c = m.counts();
    if c.errors + c.warnings == 0 {
        return vec!["ok: clean".to_string()];
    }
    let mut head = Vec::new();
    if c.errors > 0 {
        head.push(format!("error: {}", c.errors));
    }
    if c.warnings > 0 {
        head.push(format!("warn: {}", c.warnings));
    }
    let mut out = vec![format!("{} in {}", head.join(" | "), counted(c.files, "file", "files"))];

    let mut ordered: Vec<&Diag> = m.diags.iter().filter(|d| d.sev == Sev::Error).collect();
    ordered.extend(m.diags.iter().filter(|d| d.sev == Sev::Warning));
    for d in ordered.iter().take(ULTRA_LIMIT) {
        out.push(format!("{}:{} {} {}", d.file, d.line, d.rule, d.message));
    }
    if ordered.len() > ULTRA_LIMIT {
        let mut codes: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for d in &ordered[ULTRA_LIMIT..] {
            *codes.entry(d.rule.as_str()).or_default() += 1;
        }
        let mut codes: Vec<(&str, usize)> = codes.into_iter().collect();
        codes.sort_by(|a, b| b.1.cmp(&a.1));
        let list: Vec<String> = codes.iter().map(|(c, n)| format!("{c} x{n}")).collect();
        out.push(format!(
            "+{} more codes: {}",
            ordered.len() - ULTRA_LIMIT,
            list.join(", ")
        ));
    }
    out
}

/// Rebuilds the model from a Normal rendering: the header, then raw tsc lines.
fn decode_normal(lines: &[String]) -> Option<Lint> {
    let (first, rest) = lines.split_first()?;
    let want = decode_normal_header(first)?;
    let m = parse_tsc(rest)?;
    if !m.agrees_with(&want) {
        return None;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const RAW: &[&str] = &[
        "src/a.ts(10,7): error TS2322: Type 'string' is not assignable to type 'number'.",
        "src/a.ts(11,24): error TS2345: Argument of type '{ id: number; }' is not assignable to parameter of type 'User'.",
        "  Property 'name' is missing in type '{ id: number; }' but required in type 'User'.",
        "src/b.ts(9,3): error TS2322: Type 'string' is not assignable to type 'number'.",
        "Found 3 errors in 2 files.",
    ];

    #[test]
    fn parses_diagnostics_with_continuation_lines() {
        let m = parse_tsc(&v(RAW)).unwrap();
        assert_eq!(m.diags.len(), 3);
        assert_eq!(m.diags[1].extra.len(), 1);
        assert_eq!(m.diags[1].rule, "TS2345");
        assert_eq!(m.counts().files, 2);
    }

    #[test]
    fn a_footer_that_disagrees_is_not_parsed() {
        let mut lines = v(RAW);
        lines[4] = "Found 4 errors in 2 files.".to_string();
        assert!(parse_tsc(&lines).is_none());
    }

    #[test]
    fn unknown_shape_is_not_parsed() {
        assert!(parse_tsc(&v(&["info: checking src/index.ts", "x"])).is_none());
        assert!(parse_tsc(&v(&["  orphan continuation"])).is_none());
    }

    #[test]
    fn normal_round_trips_and_keeps_continuations_verbatim() {
        let m = parse_tsc(&v(RAW)).unwrap();
        let normal = normal_lines(&m);
        assert_eq!(normal[0], "errors: 3 in 2 files");
        assert!(normal.contains(&"  Property 'name' is missing in type '{ id: number; }' but required in type 'User'.".to_string()));
        assert_eq!(decode_normal(&normal).unwrap(), m);
    }

    #[test]
    fn ultra_is_one_line_per_error_with_the_first_message_line() {
        let m = parse_tsc(&v(RAW)).unwrap();
        let ultra = ultra_lines(&m);
        assert_eq!(ultra[0], "error: 3 in 2 files");
        assert_eq!(ultra[1], "src/a.ts:10 TS2322 Type 'string' is not assignable to type 'number'.");
        assert_eq!(ultra.len(), 4);
    }

    #[test]
    fn matches_tsc_launchers_only() {
        assert!(Tsc.matches("tsc --noEmit"));
        assert!(Tsc.matches("npx tsc -p ."));
        assert!(Tsc.matches("pnpm tsc"));
        assert!(Tsc.matches("node_modules/.bin/tsc"));
        assert!(!Tsc.matches("grep tsc log"));
    }
}
