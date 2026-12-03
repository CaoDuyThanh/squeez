//! Per-command rewriters (T-264, `docs/command-formats.md`).
//!
//! Every command family has ONE parser and TWO renderers:
//!
//! ```text
//! raw output --parse--> Model --normal()--> lossless, restructured
//!                          \--ultra()----> only what is needed to act
//! ```
//!
//! A family is one file under `src/rewrite/` plus one line in [`FAMILIES`].
//!
//! ## Rules every renderer follows
//!
//! 1. A parser fully understands its shape or it returns `None`. A `None` from
//!    `parse` falls back to the generic renderer ([`generic`]), never a guess.
//! 2. Normal keeps every fact (names, counts, paths, messages, timings); it
//!    restructures and drops only what is implied. Ultra keeps only what is
//!    needed to act.
//! 3. Never larger than the input: when the rendered text is not shorter than
//!    the cleaned raw output, the raw (cleaned) lines are shipped.
//! 4. Determinism: same raw output and level give the same lines. No state.
//!
//! The exit code, the one-line header and the stash rules are not touched here:
//! they stay in `wrap/mod.rs`.
//!
//! ## Migration: rewriters and the old handlers
//!
//! Rewriters run first. [`render_command`] is consulted before the old dispatch
//! (`filter::compress`): a command with a rewriter uses it (or the generic
//! fallback when its parse fails). A command with no rewriter takes the old
//! path in `filter::compress`: in Normal, the generic lossless pass; in Ultra, a
//! user DSL rule, then the remaining handler for the command, then the generic
//! renderer. The reporters and the summary step are gone (T-271). A user DSL rule
//! (`filter_dsl`) for a command a rewriter matches is therefore bypassed.

pub mod bundle_install;
pub mod cargo_build;
pub mod cargo_test;
pub mod biome;
pub mod cat_view;
pub mod columns;
pub mod curl;
pub mod docker_build;
pub mod docker_inspect;
pub mod docker_table;
pub mod dsl_pack;
pub mod du_df;
pub mod env_listing;
pub mod eslint;
pub mod find_paths;
pub mod generic;
pub mod git_blame;
pub mod git_common;
pub mod git_diff;
pub mod git_log;
pub mod git_ops;
pub mod git_refs;
pub mod git_status;
pub mod go_test;
pub mod grep;
pub mod journal;
pub mod json_data;
pub mod golangci_lint;
pub mod gradle_mvn;
pub mod jest;
pub mod node_test;
pub mod npm_test;
pub mod key_value;
pub mod kubectl_get;
pub mod logs_tail;
pub mod lsblk;
pub mod lsmod;
pub mod lsof;
pub mod ls_listing;
pub mod make_gcc;
pub mod mount_table;
pub mod mypy;
pub mod npm_install;
pub mod nextest;
pub mod paths;
pub mod pip_install;
pub mod pip_list;
pub mod apt_list;
pub mod dpkg;
pub mod ps_table;
pub mod pytest;
pub mod ruff;
pub mod shellcheck;
pub mod terraform;
pub mod terraform_plan;
pub mod top_batch;
pub mod tree_view;
pub mod wget;
pub mod tsc;
pub mod unittest;
#[cfg(test)]
pub mod testutil;
pub mod vitest;
pub mod xcodebuild;

use std::collections::BTreeSet;

use crate::strategies::normal;
use crate::strategies::normal::bytes;

/// The facts of an output: names, counts, paths, messages, timings. A family's
/// `facts()` oracle returns the same set for raw output and for its Normal
/// rendering, which is what "lossless" means here.
pub type Facts = BTreeSet<String>;

/// Which renderer to use. Auto is resolved to one of these by wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    Ultra,
}

/// One command family: a parser into an owned `Model`, and two renderers.
pub trait Rewriter: Sync {
    /// The family's owned parsed form of one output.
    type Model;

    /// Short family name (golden directory, benchmark scenario prefix).
    fn name(&self) -> &'static str;

    /// Does this command belong to the family? The command text is what the
    /// user ran, with wrappers already peeled by the caller.
    fn matches(&self, cmd: &str) -> bool;

    /// Parse cleaned output lines (ANSI, CR and trailing whitespace removed).
    /// `None` when the shape is not fully understood.
    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Self::Model>;

    /// Lossless, restructured rendering.
    fn normal(&self, model: &Self::Model) -> Vec<String>;

    /// Only what is needed to act.
    fn ultra(&self, model: &Self::Model) -> Vec<String>;

    /// The fact set of raw output, or of this family's Normal rendering. `None`
    /// when the input is in neither shape: that is a failed oracle, never an
    /// empty fact set.
    fn facts(&self, lines: &[String]) -> Option<Facts>;

    /// The lines the family reads. The shared clean (ANSI, last CR segment, trailing
    /// whitespace, spinner-only lines) by default. A family whose output must keep
    /// every line byte for byte (a diff's context spaces) overrides it.
    fn clean(&self, lines: &[String]) -> Vec<String> {
        normal::clean_lines(lines)
    }

    /// Whether an output this family cannot read goes to the generic renderer (the default).
    /// A wrapper whose output belongs to another command (`npm test` over an unknown runner)
    /// returns `false`: the command keeps its old path.
    fn generic_fallback(&self) -> bool {
        true
    }
}

/// Object-safe view of a [`Rewriter`], used by the registry.
pub trait Family: Sync {
    fn matches(&self, cmd: &str) -> bool;
    /// `Some` when the command matches and the output parses; the rendered lines
    /// are never larger than the cleaned raw output.
    fn render(&self, cmd: &str, lines: &[String], level: Level) -> Option<Vec<String>>;
    fn facts(&self, lines: &[String]) -> Option<Facts>;
    fn generic_fallback(&self) -> bool;
}

impl<R: Rewriter> Family for R {
    fn matches(&self, cmd: &str) -> bool {
        Rewriter::matches(self, cmd)
    }

    fn render(&self, cmd: &str, lines: &[String], level: Level) -> Option<Vec<String>> {
        let cleaned = Rewriter::clean(self, lines);
        let model = self.parse(cmd, &cleaned)?;
        let normal_out = usable(self.normal(&model), &cleaned);
        match level {
            Level::Normal => Some(normal_out),
            // Ultra is never larger than this family's own Normal rendering, and
            // never blank for a non-blank input (docs/command-formats.md section 1).
            Level::Ultra => {
                let ultra_out = usable(self.ultra(&model), &cleaned);
                if bytes(&ultra_out) <= bytes(&normal_out) {
                    Some(ultra_out)
                } else {
                    Some(normal_out)
                }
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        Rewriter::facts(self, lines)
    }

    fn generic_fallback(&self) -> bool {
        Rewriter::generic_fallback(self)
    }
}

/// The registry. Adding a family is one file and one line here.
static FAMILIES: &[&dyn Family] = &[
    &cargo_test::CargoTest,
    &pytest::Pytest,
    &unittest::Unittest,
    &go_test::GoTest,
    &nextest::Nextest,
    &jest::Jest,
    &vitest::Vitest,
    &npm_test::NpmTest,
    &node_test::NodeTest,
    // T-266 placeholders (never match until their family lands).
    &cargo_build::CargoBuild,
    &make_gcc::MakeGcc,
    &xcodebuild::Xcodebuild,
    &gradle_mvn::GradleMvn,
    &tsc::Tsc,
    &eslint::Eslint,
    &biome::Biome,
    &ruff::Ruff,
    &mypy::Mypy,
    &golangci_lint::GolangciLint,
    &shellcheck::Shellcheck,
    &npm_install::NpmInstall,
    &pip_install::PipInstall,
    &pip_list::PipList,
    &dpkg::Dpkg,
    &apt_list::AptList,
    &bundle_install::BundleInstall,
    &docker_build::DockerBuild,
    &git_status::GitStatus,
    &git_log::GitLog,
    &git_blame::GitBlame,
    &git_diff::GitDiff,
    &git_refs::GitRefs,
    &git_ops::GitOps,
    &grep::Grep,
    &cat_view::CatView,
    &curl::Curl,
    &json_data::JsonData,
    &terraform::Terraform,
    &dsl_pack::DslPack,
    &wget::Wget,
    &tree_view::TreeView,
    &du_df::DuDf,
    &docker_table::DockerTable,
    &docker_inspect::DockerInspect,
    &env_listing::EnvListing,
    &find_paths::FindPaths,
    &key_value::KeyValue,
    &kubectl_get::KubectlGet,
    // journalctl's default format first; logs_tail keeps the other journalctl outputs.
    &journal::JournalCtl,
    &logs_tail::LogTail,
    &lsblk::Lsblk,
    &lsof::Lsof,
    &lsmod::Lsmod,
    &ls_listing::LsListing,
    &ps_table::PsTable,
    &top_batch::TopBatch,
    &mount_table::MountTable,
];

/// The family for `cmd`, when one matches.
pub fn for_command(cmd: &str) -> Option<&'static dyn Family> {
    FAMILIES.iter().copied().find(|f| f.matches(cmd))
}

/// The rendered output for `cmd` when a family matches: its renderer when the
/// output parses, otherwise the generic renderer. `None` when no family matches
/// (the caller keeps the old path).
pub fn render_command(cmd: &str, lines: &[String], level: Level) -> Option<Vec<String>> {
    let family = for_command(cmd)?;
    match family.render(cmd, lines, level) {
        Some(out) => Some(out),
        None if family.generic_fallback() => Some(generic::render(lines, level)),
        None => None,
    }
}

/// The fact set of an output for the family that matches `cmd`.
pub fn facts_for(cmd: &str, lines: &[String]) -> Option<Facts> {
    for_command(cmd)?.facts(lines)
}

/// Splits a `file:line[:col]` location at its first `:<digit>`: the file, and the
/// `line[:col]` after it.
fn split_loc(loc: &str) -> Option<(&str, &str)> {
    let bytes = loc.as_bytes();
    let at = (0..bytes.len().saturating_sub(1))
        .find(|&i| bytes[i] == b':' && bytes[i + 1].is_ascii_digit())?;
    Some((&loc[..at], &loc[at + 1..]))
}

/// The Ultra head of one failure: `FAIL <id>  <location>`.
///
/// `id_file` is the file part of the id (empty when the id names no file). A
/// location in that same file is printed as `  line N` (or `  line N:C`), so the
/// path is not repeated. A suite-level failure (the id is the file itself, as
/// for a collection error or a test file that failed to load) prints only the
/// id when its line is 1; without a known location it is the id alone. A
/// location in another file keeps the full `file:line:col`.
pub fn ultra_head(id: &str, id_file: &str, loc: Option<&str>) -> String {
    let Some(loc) = loc else {
        return format!("FAIL {id}");
    };
    let suite_level = id == id_file;
    match split_loc(loc) {
        Some((file, line)) if file == id_file => {
            if suite_level && line == "1" {
                format!("FAIL {id}")
            } else {
                format!("FAIL {id}  line {line}")
            }
        }
        _ => format!("FAIL {id}  {loc}"),
    }
}


/// A rendering that is usable for `cleaned`: not blank when the input has text,
/// and smaller than the input. Otherwise the cleaned lines themselves.
fn usable(out: Vec<String>, cleaned: &[String]) -> Vec<String> {
    let has_text = cleaned.iter().any(|l| !l.trim().is_empty());
    let blank = out.iter().all(|l| l.trim().is_empty());
    if (has_text && blank) || bytes(&out) >= bytes(cleaned) {
        return cleaned.to_vec();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn registry_maps_cargo_test_and_cargo_build() {
        assert!(for_command("cargo test").is_some());
        assert!(for_command("cargo +stable test --lib").is_some());
        assert!(for_command("cargo build").is_some(), "cargo build is the cargo_build family (T-266)");
        assert!(for_command("npm test").is_some(), "npm test is the npm_test family (T-308)");
        assert!(for_command("git status").is_some(), "git status is a family since T-267");
        assert!(for_command("git push origin main").is_some());
        assert!(for_command("git status --short").is_some(), "a parse miss falls back, the family still matches");
    }

    #[test]
    fn unmatched_command_has_no_rendering() {
        assert!(render_command("hostname", &v(&["x"]), Level::Ultra).is_none());
    }

    #[test]
    fn unparsable_output_falls_back_to_generic_without_panicking() {
        let out = render_command("cargo test", &v(&["hello", "world"]), Level::Ultra).unwrap();
        assert_eq!(out, v(&["hello", "world"]));
    }

    #[test]
    fn same_file_location_prints_only_the_line() {
        // Pytest: the file is already the id's file part.
        assert_eq!(
            ultra_head("tests/test_math.py::test_add[0-0-1]", "tests/test_math.py", Some("tests/test_math.py:10")),
            "FAIL tests/test_math.py::test_add[0-0-1]  line 10"
        );
        // A column is kept after the line.
        assert_eq!(
            ultra_head("test/math.test.js › add › add(0, 0) is 1", "test/math.test.js", Some("test/math.test.js:5:3")),
            "FAIL test/math.test.js › add › add(0, 0) is 1  line 5:3"
        );
    }

    #[test]
    fn suite_level_failure_drops_a_line_one_or_unknown() {
        assert_eq!(
            ultra_head("tests/test_broken.py", "tests/test_broken.py", Some("tests/test_broken.py:1")),
            "FAIL tests/test_broken.py"
        );
        assert_eq!(ultra_head("tests/test_broken.py", "tests/test_broken.py", None), "FAIL tests/test_broken.py");
        assert_eq!(
            ultra_head("tests/test_broken.py", "tests/test_broken.py", Some("tests/test_broken.py:7")),
            "FAIL tests/test_broken.py  line 7"
        );
    }

    #[test]
    fn other_file_location_keeps_the_full_form() {
        // Cargo test: the id names no file, the location is in src/lib.rs.
        assert_eq!(
            ultra_head("tests::math::adds_wrong", "", Some("src/lib.rs:9:35")),
            "FAIL tests::math::adds_wrong  src/lib.rs:9:35"
        );
        // Pytest: a traceback frame in another module.
        assert_eq!(
            ultra_head("tests/test_m.py::test_x", "tests/test_m.py", Some("tests/helpers.py:3")),
            "FAIL tests/test_m.py::test_x  tests/helpers.py:3"
        );
        assert_eq!(ultra_head("tests::t", "", None), "FAIL tests::t");
    }

    #[test]
    fn rendering_is_never_larger_than_the_cleaned_input() {
        // A real passing run: the rendering is shorter than the raw output. The
        // size rule is exercised by the family's own fallback to the cleaned
        // lines, asserted through `bytes` on both levels.
        let input = v(&[
            "     Running unittests src/lib.rs (target/debug/deps/x-1)",
            "",
            "running 1 tests",
            "test a ... ok",
            "",
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
        ]);
        for level in [Level::Normal, Level::Ultra] {
            let out = render_command("cargo test", &input, level).unwrap();
            assert!(bytes(&out) <= bytes(&input), "{level:?} grew");
        }
    }
}
