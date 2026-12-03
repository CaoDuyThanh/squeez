//! xcodebuild (`docs/command-formats.md` section 2.2).
//!
//! The parser keeps the output line by line. The Xcode phase names that stand
//! alone on a line (`Analyze workspace`, `CreateBuildRequest`, ...) are dropped:
//! they carry no file name. Compiler diagnostics (`path:line:col: error: msg`,
//! `error: msg`) are recorded with the shared helpers of `make_gcc`. `parse`
//! needs the result line (`** BUILD SUCCEEDED **` or `** BUILD FAILED **`):
//! anything else is not this family's output.
//!
//! Normal: the kept lines verbatim, then the footer `errors: N | warnings: M`.
//! Ultra, success: `ok: built`, plus `| warnings: M` when there are warnings.
//! Ultra, failure: one line per error (`file:line:col error: message`), then the
//! last 10 lines.

use crate::rewrite::make_gcc::{compiler_diag, Diag, Kind, ULTRA_TAIL};
use super::paths::{is_program};
use crate::rewrite::{Facts, Rewriter};

/// Xcode phase lines that name no file.
const PHASES: &[&str] = &[
    "Analyze workspace",
    "Create build description",
    "ComputePackagePrebuildTargetDependencyGraph",
    "SendPIFToBuildSystem",
    "CreateBuildRequest",
    "note: Planning",
    "note: Build preparation complete",
    "note: Using new build system",
];

pub struct Xcodebuild;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Every line kept (phase lines dropped), in order, verbatim.
    pub lines: Vec<String>,
    /// The compiler diagnostics among `lines`, in order.
    pub diags: Vec<Diag>,
}

impl Model {
    fn errors(&self) -> usize {
        self.diags.iter().filter(|d| d.kind == Kind::Error).count()
    }

    fn warnings(&self) -> usize {
        self.diags.iter().filter(|d| d.kind == Kind::Warning).count()
    }
}

impl Rewriter for Xcodebuild {
    type Model = Model;

    fn name(&self) -> &'static str {
        "xcodebuild"
    }

    fn matches(&self, cmd: &str) -> bool {
        crate::rewrite::make_gcc::program(cmd).is_some_and(|p| is_program(p, "xcodebuild"))
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_model(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        let mut out = m.lines.clone();
        out.push(footer(m));
        out
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let model = if cleaned.last().is_some_and(|l| is_footer(l)) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

fn is_phase(line: &str) -> bool {
    PHASES.contains(&line.trim())
}

fn is_result(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("** BUILD SUCCEEDED **") || t.starts_with("** BUILD FAILED **")
}

fn is_failed(line: &str) -> bool {
    line.trim().starts_with("** BUILD FAILED **")
}

fn is_footer(line: &str) -> bool {
    crate::rewrite::make_gcc::parse_footer(line).is_some()
}

fn footer(m: &Model) -> String {
    format!("errors: {} | warnings: {}", m.errors(), m.warnings())
}

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let kept: Vec<String> = lines.iter().filter(|l| !is_phase(l)).cloned().collect();
    if !kept.iter().any(|l| is_result(l)) {
        return None;
    }
    let diags = kept.iter().filter_map(|l| compiler_diag(l)).collect();
    Some(Model { lines: kept, diags })
}

fn ultra_lines(m: &Model) -> Vec<String> {
    let failed = m.errors() > 0 || m.lines.iter().any(|l| is_failed(l));
    if !failed {
        let mut line = "ok: built".to_string();
        if m.warnings() > 0 {
            line.push_str(&format!(" | warnings: {}", m.warnings()));
        }
        return vec![line];
    }
    let mut out = Vec::new();
    for d in m.diags.iter().filter(|d| d.kind == Kind::Error) {
        out.push(match &d.loc {
            Some(loc) => format!("{loc} {}: {}", d.word, d.message),
            None => d.raw.clone(),
        });
    }
    // The tail skips the diagnostics already shown in their shaped form above.
    let shown: Vec<&str> = m.diags.iter().filter(|d| d.kind == Kind::Error).map(|d| d.raw.as_str()).collect();
    let start = m.lines.len().saturating_sub(ULTRA_TAIL);
    out.extend(m.lines[start..].iter().filter(|l| !shown.contains(&l.as_str())).cloned());
    out
}

pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    for l in &m.lines {
        f.insert(format!("line:{}", l.trim()));
    }
    for d in &m.diags {
        f.insert(format!(
            "diag:{:?}|{}|{}|{}",
            d.kind,
            d.word,
            d.loc.as_deref().unwrap_or(""),
            d.message
        ));
    }
    f.insert(format!("errors:{}", m.errors()));
    f.insert(format!("warnings:{}", m.warnings()));
    f
}

/// Rebuild the model from this family's Normal rendering. The footer must agree
/// with the diagnostics.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let (last, body) = lines.split_last()?;
    let (errors, warnings) = crate::rewrite::make_gcc::parse_footer(last)?;
    let m = parse_model(body)?;
    (errors == m.errors() && warnings == m.warnings()).then_some(m)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const SUCCESS: &str = "Command line invocation:
    /usr/bin/xcodebuild build -scheme MyApp
Analyze workspace
note: Planning
SwiftCompile normal arm64 Compiling\\ 'ContentView.swift' /p/MyApp/ContentView.swift
** BUILD SUCCEEDED **
";

    const FAILURE: &str = "Command line invocation:
    /usr/bin/xcodebuild build -scheme MyApp
Analyze workspace
SwiftCompile normal arm64 /p/MyApp/ContentView.swift
/p/MyApp/ContentView.swift:12:5: error: cannot find 'counter' in scope
    counter += 1
    ^~~~~~~
/p/MyApp/ContentView.swift:20:9: warning: result of call to 'run()' is unused
** BUILD FAILED **
The following build commands failed:
    CompileSwift normal arm64 /p/MyApp/ContentView.swift
(1 failure)
";

    #[test]
    fn matches_xcodebuild_only() {
        assert!(Xcodebuild.matches("xcodebuild build -scheme MyApp"));
        assert!(Xcodebuild.matches("cd app && xcodebuild test"));
        assert!(!Xcodebuild.matches("make build"));
        assert!(!Xcodebuild.matches("grep xcodebuild log"));
    }

    #[test]
    fn needs_the_result_line() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
        assert!(parse_model(&text_lines("Command line invocation:\n")).is_none());
    }

    #[test]
    fn phase_lines_without_a_file_are_dropped() {
        let m = parse_model(&text_lines(SUCCESS)).unwrap();
        assert!(!m.lines.iter().any(|l| l.contains("Analyze workspace")));
        assert!(!m.lines.iter().any(|l| l.contains("Planning")));
        assert!(m.lines.iter().any(|l| l.contains("ContentView.swift")), "file lines are kept");
    }

    #[test]
    fn success_is_one_line_in_ultra() {
        let m = parse_model(&text_lines(SUCCESS)).unwrap();
        assert_eq!(ultra_lines(&m), vec!["ok: built".to_string()]);
    }

    #[test]
    fn failure_lists_the_error_with_its_location() {
        let m = parse_model(&text_lines(FAILURE)).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out[0], "/p/MyApp/ContentView.swift:12:5 error: cannot find 'counter' in scope");
        assert!(out.iter().any(|l| l == "** BUILD FAILED **"));
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        for text in [SUCCESS, FAILURE] {
            let m = parse_model(&text_lines(text)).unwrap();
            let mut lines = m.lines.clone();
            lines.push(footer(&m));
            let back = decode_normal(&lines).unwrap();
            assert_eq!(facts_of(&back), facts_of(&m));
        }
    }
}
