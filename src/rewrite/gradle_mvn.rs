//! gradle (`gradle`, `./gradlew`) and maven (`mvn`, `./mvnw`) builds
//! (`docs/command-formats.md` section 2.2).
//!
//! The parser keeps the output line by line. Pure progress is dropped: gradle
//! task lines that name no file (`> Task :app:compileJava UP-TO-DATE`, a
//! successful task), the daemon notices, and maven's plugin banners, module
//! banners, separators and `Finished at` clock line. Compiler diagnostics are
//! recorded: javac's `path:line: error: msg` (shared with `make_gcc`) and maven's
//! `[ERROR] path:[line,col] msg`. `parse` needs a result line (`BUILD SUCCESSFUL`,
//! `BUILD FAILED`, `BUILD SUCCESS`, `BUILD FAILURE`): anything else is not this
//! family's output.
//!
//! Normal: the kept lines verbatim, then the footer `errors: N | warnings: M`.
//! Ultra, success: `ok: built | warnings: M | <time>` (the zero counter is
//! dropped, the time is the one the tool printed). Ultra, failure: one line per
//! compiler error (`path:line[:col] error: msg`), the failed task lines and the
//! BUILD FAILURE reasons, then the last 10 lines.

use crate::rewrite::make_gcc::{compiler_diag, has_file_name, parse_footer, program, Diag, Kind, ULTRA_TAIL};
use super::paths::{base_name};
use crate::rewrite::{Facts, Rewriter};

const GRADLE: &[&str] = &["gradle", "gradlew"];
const MAVEN: &[&str] = &["mvn", "mvnw"];

pub struct GradleMvn;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    /// Every line kept (progress dropped), in order, verbatim.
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

impl Rewriter for GradleMvn {
    type Model = Model;

    fn name(&self) -> &'static str {
        "gradle_mvn"
    }

    fn matches(&self, cmd: &str) -> bool {
        program(cmd).is_some_and(|p| {
            let base = base_name(p);
            GRADLE.contains(&base) || MAVEN.contains(&base)
        })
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
        let model = if cleaned.last().is_some_and(|l| parse_footer(l).is_some()) {
            decode_normal(&cleaned)?
        } else {
            parse_model(&cleaned)?
        };
        Some(facts_of(&model))
    }
}

/// Gradle's `> Task :x` lines, the daemon notices and maven's `[INFO]` banners
/// and clock lines carry no file name: they are progress.
fn is_progress(line: &str) -> bool {
    let t = line.trim();
    if let Some(task) = t.strip_prefix("> Task ") {
        return !task.ends_with(" FAILED") && !has_file_name(task);
    }
    if t.starts_with("Starting a Gradle Daemon") || t.starts_with("Daemon will be stopped") {
        return true;
    }
    if t == "[INFO]" {
        return true;
    }
    if let Some(info) = t.strip_prefix("[INFO] ") {
        return info.is_empty()
            || info.starts_with("---")
            || info.starts_with("-----")
            || info.starts_with("Scanning for projects")
            || info.starts_with("Finished at:")
            || (info.starts_with("Building ") && !has_file_name(info));
    }
    false
}

/// Maven's `[ERROR] path/File.java:[5,17] message`.
fn maven_diag(line: &str) -> Option<Diag> {
    let rest = line.strip_prefix("[ERROR] ")?;
    let (head, message) = rest.split_once("] ")?;
    let (file, pos) = head.split_once(":[")?;
    let (l, c) = pos.split_once(',')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|ch| ch.is_ascii_digit());
    if file.is_empty() || !digits(l) || !digits(c) {
        return None;
    }
    Some(Diag {
        kind: Kind::Error,
        word: "error".to_string(),
        loc: Some(format!("{file}:{l}:{c}")),
        message: message.to_string(),
        raw: line.to_string(),
    })
}

fn diag_of(line: &str) -> Option<Diag> {
    compiler_diag(line).or_else(|| maven_diag(line))
}

fn is_result(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("BUILD SUCCESSFUL")
        || t.starts_with("BUILD FAILED")
        || t.starts_with("[INFO] BUILD SUCCESS")
        || t.starts_with("[INFO] BUILD FAILURE")
}

/// A line that marks the run as failed: a failed task, a gradle failure header,
/// the BUILD FAILURE reason of maven.
fn is_failure(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("> Task ") && t.ends_with(" FAILED"))
        || t.starts_with("BUILD FAILED")
        || t.starts_with("FAILURE: Build failed")
        || t.starts_with("[INFO] BUILD FAILURE")
        || t.starts_with("[ERROR] Failed to execute goal")
}

fn footer(m: &Model) -> String {
    format!("errors: {} | warnings: {}", m.errors(), m.warnings())
}

pub fn parse_model(lines: &[String]) -> Option<Model> {
    let kept: Vec<String> = lines.iter().filter(|l| !is_progress(l)).cloned().collect();
    if !kept.iter().any(|l| is_result(l)) {
        return None;
    }
    let diags = kept.iter().filter_map(|l| diag_of(l)).collect();
    Some(Model { lines: kept, diags })
}

/// The time the tool printed: `1s` (gradle) or `1.234s` (maven).
fn time_of(lines: &[String]) -> Option<String> {
    lines.iter().find_map(|l| {
        let t = l.trim();
        if let Some((_, time)) = t.split_once("BUILD SUCCESSFUL in ").or_else(|| t.split_once("BUILD FAILED in ")) {
            return Some(time.trim().to_string());
        }
        let maven = t.strip_prefix("[INFO] Total time:")?.trim();
        Some(maven.replace(" s", "s"))
    })
}

fn ultra_lines(m: &Model) -> Vec<String> {
    let failed = m.errors() > 0 || m.lines.iter().any(|l| is_failure(l));
    if !failed {
        let mut parts = vec!["ok: built".to_string()];
        if m.warnings() > 0 {
            parts.push(format!("warnings: {}", m.warnings()));
        }
        parts.extend(time_of(&m.lines));
        return vec![parts.join(" | ")];
    }
    let mut out = Vec::new();
    for d in m.diags.iter().filter(|d| d.kind == Kind::Error) {
        out.push(match &d.loc {
            Some(loc) => format!("{loc} {}: {}", d.word, d.message),
            None => d.raw.clone(),
        });
    }
    for l in m.lines.iter().filter(|l| is_failure(l)) {
        out.push(l.trim().to_string());
    }
    // The tail skips the lines already shown above, raw or shaped.
    let mut shown: Vec<String> = m
        .diags
        .iter()
        .filter(|d| d.kind == Kind::Error)
        .map(|d| d.raw.trim().to_string())
        .collect();
    shown.extend(out.iter().map(|s| s.trim().to_string()));
    let start = m.lines.len().saturating_sub(ULTRA_TAIL);
    out.extend(
        m.lines[start..]
            .iter()
            .filter(|l| !shown.iter().any(|s| *s == l.trim()))
            .cloned(),
    );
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
    let (errors, warnings) = parse_footer(last)?;
    let m = parse_model(body)?;
    (errors == m.errors() && warnings == m.warnings()).then_some(m)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::text_lines;

    const GRADLE_OK: &str = "> Task :compileJava UP-TO-DATE
> Task :build

BUILD SUCCESSFUL in 1s
3 actionable tasks: 3 executed
";

    const MVN_FAIL: &str = "[INFO] Scanning for projects...
[INFO] --- maven-compiler-plugin:3.11.0:compile (default-compile) @ app ---
[ERROR] /p/app/src/main/java/App.java:[5,17] ';' expected
[INFO] -------------------------------------------------------------
[INFO] BUILD FAILURE
[INFO] -------------------------------------------------------------
[ERROR] Failed to execute goal org.apache.maven.plugins:maven-compiler-plugin:3.11.0:compile (default-compile) on project app: Compilation failure
[INFO] Total time:  1.234 s
[INFO] Finished at: 2026-11-27T10:00:00+07:00
";

    #[test]
    fn matches_gradle_and_maven_only() {
        assert!(GradleMvn.matches("gradle build"));
        assert!(GradleMvn.matches("./gradlew test --info"));
        assert!(GradleMvn.matches("mvn -q package"));
        assert!(GradleMvn.matches("./mvnw clean install"));
        assert!(!GradleMvn.matches("make"));
        assert!(!GradleMvn.matches("grep gradle build.log"));
    }

    #[test]
    fn needs_a_result_line() {
        assert!(parse_model(&text_lines("hello\nworld\n")).is_none());
    }

    #[test]
    fn task_progress_is_dropped_and_success_is_one_line_with_the_time() {
        let m = parse_model(&text_lines(GRADLE_OK)).unwrap();
        assert!(!m.lines.iter().any(|l| l.contains("compileJava")));
        assert_eq!(ultra_lines(&m), vec!["ok: built | 1s".to_string()]);
    }

    #[test]
    fn maven_failure_lists_the_error_the_reason_and_the_time() {
        let m = parse_model(&text_lines(MVN_FAIL)).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out[0], "/p/app/src/main/java/App.java:5:17 error: ';' expected");
        assert!(out.iter().any(|l| l == "[INFO] BUILD FAILURE"));
        assert!(out.iter().any(|l| l.starts_with("[ERROR] Failed to execute goal")));
        assert!(!m.lines.iter().any(|l| l.contains("Scanning for projects")));
        assert!(!m.lines.iter().any(|l| l.contains("Finished at")));
        assert!(m.lines.iter().any(|l| l == "[INFO] Total time:  1.234 s"));
    }

    #[test]
    fn gradle_failed_task_is_kept() {
        let text = "> Task :compileJava FAILED
/p/App.java:5: error: ';' expected
1 error

BUILD FAILED in 2s
";
        let m = parse_model(&text_lines(text)).unwrap();
        let out = ultra_lines(&m);
        assert_eq!(out[0], "/p/App.java:5 error: ';' expected");
        assert!(out.contains(&"> Task :compileJava FAILED".to_string()));
        assert_eq!(time_of(&m.lines).as_deref(), Some("2s"));
    }

    #[test]
    fn normal_round_trips_through_the_decoder() {
        for text in [GRADLE_OK, MVN_FAIL] {
            let m = parse_model(&text_lines(text)).unwrap();
            let mut lines = m.lines.clone();
            lines.push(footer(&m));
            let back = decode_normal(&lines).unwrap();
            assert_eq!(facts_of(&back), facts_of(&m));
        }
    }
}
