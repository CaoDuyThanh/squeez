//! make, gcc, g++, clang and clang++ builds (`docs/command-formats.md`
//! section 2.2).
//!
//! The parser keeps the output line by line. Pure progress lines are dropped:
//! a `[ NN%]` prefix followed by text that names no file (a cmake-style
//! `[ 50%] Built target app`). Every compiler diagnostic is recorded:
//! `file:line[:col]: error: msg`, `file:line[:col]: warning: msg`,
//! `fatal error:` likewise, and the bare `clang: error: msg` form without a
//! location. `parse` returns `None` unless the output has a diagnostic, a make
//! line or a compiler command echo: anything else is not this family's output.
//!
//! Normal: the kept lines verbatim (compiler diagnostics and their code frames
//! included), then the footer `errors: N | warnings: M`.
//!
//! Ultra, success: `ok: built`, plus `| warnings: M` when there are warnings,
//! then the warnings grouped by flag.
//! Ultra, failure: `error: N | warn: M`, one line per error (`file:line:col
//! message`; a diagnostic without a location is shown as written), the grouped
//! warnings, and the last `make: ***` line. See [`ultra_lines`].

use crate::rewrite::{Facts, Rewriter};
use super::columns::is_digits;
use super::paths::{base_name};

/// Lines from the last 10 of the output are kept in Ultra on failure.
pub(crate) const ULTRA_TAIL: usize = 10;

const TOOLS: &[&str] = &["make", "gcc", "g++", "clang", "clang++"];

pub struct MakeGcc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Error,
    Warning,
}

/// One compiler diagnostic: its header line, verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub kind: Kind,
    /// `error`, `fatal error` or `warning`, as printed.
    pub word: String,
    /// `file:line` or `file:line:col`; `None` for a diagnostic with no location.
    pub loc: Option<String>,
    pub message: String,
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Every line kept (progress dropped), in order, verbatim.
    pub lines: Vec<String>,
    /// The diagnostics among `lines`, in order.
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

impl Rewriter for MakeGcc {
    type Model = Model;

    fn name(&self) -> &'static str {
        "make_gcc"
    }

    /// The first program of the command (after `cd dir &&` and env assignments)
    /// is make, gcc, g++, clang or clang++.
    fn matches(&self, cmd: &str) -> bool {
        program(cmd).is_some_and(|p| {
            let base = base_name(p);
            TOOLS.contains(&base)
        })
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_model(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = crate::strategies::normal::clean_lines(lines);
        let model = if cleaned.last().is_some_and(|l| parse_footer(l).is_some()) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

/// The program a command runs, skipping `cd dir &&`, env assignments and the
/// wrappers `env`, `time`, `nice`.
pub(crate) fn program(cmd: &str) -> Option<&str> {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    program_index(&words).map(|i| words[i])
}

/// The index in `words` of the program: see [`program`].
pub(crate) fn program_index(words: &[&str]) -> Option<usize> {
    let mut skip_cd_arg = false;
    for (i, w) in words.iter().enumerate() {
        if skip_cd_arg {
            skip_cd_arg = false;
            continue;
        }
        match *w {
            "cd" => skip_cd_arg = true,
            "&&" | ";" | "(" | "env" | "time" | "nice" | "exec" => {}
            _ if w.contains('=') => {}
            _ => return Some(i),
        }
    }
    None
}

// ── Lines and diagnostics ────────────────────────────────────────────────────

/// Pure progress: `[ 50%] ...` with no file name in the text after it.
pub(crate) fn is_progress(line: &str) -> bool {
    let t = line.trim_start();
    let Some(rest) = t.strip_prefix('[') else { return false };
    let Some(close) = rest.find("%]") else { return false };
    let pct = rest[..close].trim();
    if !is_digits(pct) {
        return false;
    }
    !has_file_name(&rest[close + 2..])
}

/// A word with a path separator or a `name.ext` shape.
pub(crate) fn has_file_name(text: &str) -> bool {
    text.split_whitespace().any(|w| {
        w.contains('/')
            || w.rsplit_once('.')
                .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()))
    })
}

/// A compiler diagnostic line, or `None` for any other line.
pub(crate) fn compiler_diag(line: &str) -> Option<Diag> {
    const MARKED: &[(&str, Kind, &str)] = &[
        (": fatal error: ", Kind::Error, "fatal error"),
        (": error: ", Kind::Error, "error"),
        (": warning: ", Kind::Warning, "warning"),
    ];
    for (needle, kind, word) in MARKED {
        if let Some(p) = line.find(needle) {
            let head = &line[..p];
            let message = line[p + needle.len()..].to_string();
            return Some(Diag {
                kind: *kind,
                word: word.to_string(),
                loc: location_of(head),
                message,
                raw: line.to_string(),
            });
        }
    }
    const BARE: &[(&str, Kind, &str)] = &[
        ("fatal error: ", Kind::Error, "fatal error"),
        ("error: ", Kind::Error, "error"),
        ("warning: ", Kind::Warning, "warning"),
    ];
    for (prefix, kind, word) in BARE {
        if let Some(message) = line.strip_prefix(prefix) {
            return Some(Diag {
                kind: *kind,
                word: word.to_string(),
                loc: None,
                message: message.to_string(),
                raw: line.to_string(),
            });
        }
    }
    None
}

/// `file:line` or `file:line:col`, when `head` is one.
fn location_of(head: &str) -> Option<String> {
    let parts: Vec<&str> = head.rsplitn(3, ':').collect();
    let ok = match parts.as_slice() {
        [col, line, file] => is_digits(col) && is_digits(line) && !file.is_empty(),
        [line, file] => is_digits(line) && !file.is_empty(),
        _ => false,
    };
    ok.then(|| head.to_string())
}

/// A make line: `make: *** [Makefile:13: all] Error 2`, `make[1]: ...`.
fn is_make_line(line: &str) -> bool {
    line.starts_with("make: ") || line.starts_with("make[")
}

/// The make failure marker, `*** ` after the make prefix.
fn is_failure_marker(line: &str) -> bool {
    is_make_line(line) && line.contains("*** ")
}

/// A compile command echo: a compiler, then a source or object file name. A
/// `gcc --version` banner has no such word and is not one.
fn is_command_echo(line: &str) -> bool {
    const INPUTS: &[&str] = &[".c", ".cc", ".cpp", ".cxx", ".C", ".o", ".a", ".so", ".h", ".hpp", ".m", ".s", ".S"];
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else { return false };
    let base = base_name(first);
    TOOLS.contains(&base) && words.any(|w| INPUTS.iter().any(|ext| w.ends_with(ext)))
}

// ── Parsing and rendering ────────────────────────────────────────────────────

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let kept: Vec<String> = lines.iter().filter(|l| !is_progress(l)).cloned().collect();
    let diags: Vec<Diag> = kept.iter().filter_map(|l| compiler_diag(l)).collect();
    let recognised = !diags.is_empty()
        || kept.iter().any(|l| is_make_line(l) || is_command_echo(l));
    recognised.then_some(Model { lines: kept, diags })
}

/// `errors: N | warnings: M`, the footer of a Normal rendering.
fn footer(m: &Model) -> String {
    format!("errors: {} | warnings: {}", m.errors(), m.warnings())
}

/// The counts of a footer line.
pub(crate) fn parse_footer(line: &str) -> Option<(usize, usize)> {
    let (e, w) = line.strip_prefix("errors: ")?.split_once(" | warnings: ")?;
    Some((e.parse().ok()?, w.parse().ok()?))
}

fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = m.lines.clone();
    out.push(footer(m));
    out
}

/// The `-W` flag of a warning (`... [-Wunused-variable]`), when it has one.
fn flag_of(message: &str) -> Option<String> {
    let inner = message.strip_suffix(']')?;
    let open = inner.rfind('[')?;
    let flag = &inner[open + 1..];
    flag.starts_with('-').then(|| flag.to_string())
}

/// Warnings grouped by flag (or by message when there is none), in first-seen
/// order: `warn -Wunused-variable x1 (bad.c:4:9)`.
fn warning_groups(m: &Model) -> Vec<String> {
    // (key, count, first location)
    let mut groups: Vec<(String, usize, Option<String>)> = Vec::new();
    for d in m.diags.iter().filter(|d| d.kind == Kind::Warning) {
        let key = flag_of(&d.message).unwrap_or_else(|| d.message.clone());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1 += 1,
            None => groups.push((key, 1, d.loc.clone())),
        }
    }
    groups
        .into_iter()
        .map(|(key, n, loc)| {
            let place = loc.map(|l| format!(" ({l})")).unwrap_or_default();
            format!("warn {key} x{n}{place}")
        })
        .collect()
}

/// Ultra. Success: `ok: built`, plus `| warnings: M`, then the grouped warnings.
/// Failure: `error: N | warn: M`, one `file:line:col message` line per error (a
/// diagnostic with no location is shown as written), the grouped warnings, and the
/// last `make: ***` line when the output has one. No code frames, no command echo,
/// no `In function` lines: those stay in Normal.
fn ultra_lines(m: &Model) -> Vec<String> {
    let failed = m.errors() > 0 || m.lines.iter().any(|l| is_failure_marker(l));
    let mut out = Vec::new();
    if failed {
        out.push(format!("error: {} | warn: {}", m.errors(), m.warnings()));
    } else {
        let mut line = "ok: built".to_string();
        if m.warnings() > 0 {
            line.push_str(&format!(" | warnings: {}", m.warnings()));
        }
        out.push(line);
    }
    for d in m.diags.iter().filter(|d| d.kind == Kind::Error) {
        out.push(match &d.loc {
            Some(loc) => format!("{loc} {}", d.message),
            None => d.raw.clone(),
        });
    }
    out.extend(warning_groups(m));
    if failed {
        if let Some(marker) = m.lines.iter().rev().find(|l| is_failure_marker(l)) {
            out.push(marker.clone());
        }
    }
    out
}

// ── Facts and the decoder ────────────────────────────────────────────────────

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

/// Rebuild the model from this family's Normal rendering: the kept lines and
/// the footer, which must agree with the diagnostics.
pub fn decode_normal(lines: &[String]) -> Option<Model> {
    let (last, body) = lines.split_last()?;
    let (errors, warnings) = parse_footer(last)?;
    let m = parse_model(body)?;
    (errors == m.errors() && warnings == m.warnings()).then_some(m)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    #[test]
    fn matches_the_compilers_and_make_behind_a_cd_or_env() {
        assert!(MakeGcc.matches("make"));
        assert!(MakeGcc.matches("make -j8 all"));
        assert!(MakeGcc.matches("gcc -Wall -c foo.c"));
        assert!(MakeGcc.matches("g++ -std=c++17 a.cc"));
        assert!(MakeGcc.matches("clang++ -O2 a.cc -o a"));
        assert!(MakeGcc.matches("cd build && make"));
        assert!(MakeGcc.matches("env CC=clang make"));
        assert!(!MakeGcc.matches("grep make log.txt"));
        assert!(!MakeGcc.matches("cargo build"));
        assert!(!MakeGcc.matches("gradle build"));
    }

    #[test]
    fn parses_diagnostics_with_and_without_a_location() {
        let d = compiler_diag("bad.c:5:5: error: expected ',' or ';' before 'return'").unwrap();
        assert_eq!(d.kind, Kind::Error);
        assert_eq!(d.loc.as_deref(), Some("bad.c:5:5"));
        assert_eq!(d.message, "expected ',' or ';' before 'return'");
        let w = compiler_diag("bad.c:4:9: warning: unused variable 'total' [-Wunused-variable]").unwrap();
        assert_eq!(w.kind, Kind::Warning);
        let bare = compiler_diag("clang: error: no input files").unwrap();
        assert_eq!(bare.loc, None);
        assert_eq!(bare.raw, "clang: error: no input files");
        let fatal = compiler_diag("x.c:1:10: fatal error: missing.h: No such file or directory").unwrap();
        assert_eq!(fatal.word, "fatal error");
        assert!(compiler_diag("util.c: In function 'scale':").is_none());
    }

    #[test]
    fn cmake_progress_without_a_file_is_dropped_and_a_file_is_kept() {
        assert!(is_progress("[ 50%] Built target app"));
        assert!(!is_progress("[ 10%] Building C object CMakeFiles/a.dir/a.c.o"));
        let m = parse_model(&text_lines("gcc -c a.c\n[ 50%] Built target app\n")).unwrap();
        assert_eq!(m.lines, vec!["gcc -c a.c".to_string()]);
    }

    #[test]
    fn plain_text_is_not_parsed() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
    }

    #[test]
    fn the_normal_rendering_round_trips_through_the_decoder() {
        let m = parse_model(&text_lines("gcc -Wall -c a.c\na.c:3:1: warning: w\na.c:4:1: error: e\nmake: *** [all] Error 1\n")).unwrap();
        let back = decode_normal(&normal_lines(&m)).unwrap();
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn a_footer_that_disagrees_with_the_diagnostics_is_not_decoded() {
        let m = parse_model(&text_lines("a.c:4:1: error: e\n")).unwrap();
        let mut lines = normal_lines(&m);
        *lines.last_mut().unwrap() = "errors: 0 | warnings: 0".to_string();
        assert!(decode_normal(&lines).is_none());
    }

    #[test]
    fn ultra_failure_lists_each_error_then_the_make_line_and_no_more() {
        // Surrounding step lines are not failure information: they are not repeated.
        let mut lines: Vec<String> = (0..30).map(|i| format!("step {i}")).collect();
        lines[5] = "a.c:3:1: error: first".to_string();
        lines[7] = "b.c:9: error: second".to_string();
        lines.push("make: *** [all] Error 1".to_string());
        let m = parse_model(&lines).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out[0], "error: 2 | warn: 0");
        assert_eq!(out[1], "a.c:3:1 first");
        assert_eq!(out[2], "b.c:9 second");
        assert_eq!(out.len(), 4);
        assert_eq!(out.last().unwrap(), "make: *** [all] Error 1");
    }

    #[test]
    fn ultra_success_is_one_line_without_warnings() {
        let m = parse_model(&text_lines("gcc -c a.c\n")).unwrap();
        assert_eq!(ultra_lines(&m), vec!["ok: built".to_string()]);
    }

    #[test]
    fn ultra_success_with_warnings_groups_them_and_names_the_location() {
        let w = parse_model(&text_lines("a.c:1:1: warning: w [-Wfoo]\na.c:2:1: warning: w [-Wfoo]\n")).unwrap();
        assert_eq!(
            ultra_lines(&w),
            vec![
                "ok: built | warnings: 2".to_string(),
                "warn -Wfoo x2 (a.c:1:1)".to_string(),
            ]
        );
    }

    #[test]
    fn a_warning_without_a_flag_is_grouped_by_its_message() {
        let w = parse_model(&text_lines("a.c:1:1: warning: careful\n")).unwrap();
        assert_eq!(
            ultra_lines(&w),
            vec!["ok: built | warnings: 1".to_string(), "warn careful x1 (a.c:1:1)".to_string()]
        );
    }
}
