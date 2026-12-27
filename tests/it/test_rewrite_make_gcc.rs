//! make / gcc / clang rewriter (T-266, `docs/command-formats.md` section 2.2):
//! golden renderings and the oracles.
//!
//! Captures under `tests/golden/rewrite/make_gcc/`:
//! - `gcc_error`, `make_fail`, `make_warn`: REAL, produced on this machine with
//!   GNU gcc 9.4.0 and GNU make 4.2.1 on small scratch projects.
//! - `synthetic_clang_error`: SYNTHETIC. clang is not installed here; the file
//!   follows clang's documented diagnostic format.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, generic, render_command, Family, Level};

const FAMILY: &str = "make_gcc";
const GCC: &str = "gcc -Wall -c bad.c -o bad.o";
const MAKE: &str = "make";
const CLANG: &str = "clang -Wall -Wextra -c foo.c -o foo.o";

fn family_for(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the command has a family")
}

fn renders(cmd: &str, raw: &[String]) -> (Vec<String>, Vec<String>) {
    let f = family_for(cmd);
    (
        f.render(cmd, raw, Level::Normal).expect("parsable"),
        f.render(cmd, raw, Level::Ultra).expect("parsable"),
    )
}

#[test]
fn gcc_error_golden_and_oracles() {
    let raw = raw_case(FAMILY, "gcc_error");
    let (normal, ultra) = renders(GCC, &raw);
    assert_golden(FAMILY, "gcc_error", &normal, &ultra);

    assert_normal_lossless(family_for(GCC), GCC, &raw);
    assert_ultra_keeps_failures(
        family_for(GCC),
        GCC,
        &raw,
        &[
            "error: 1 | warn: 2",
            "bad.c:5:5 expected ',' or ';' before 'return'",
            "warn -Wunused-variable x1 (bad.c:4:9)",
        ],
    );
    assert_deterministic(family_for(GCC), GCC, &raw);
    assert_never_larger(family_for(GCC), GCC, &raw);
}

#[test]
fn gcc_error_normal_keeps_the_code_frames_verbatim() {
    let raw = raw_case(FAMILY, "gcc_error");
    let (normal, _) = renders(GCC, &raw);
    assert!(normal.contains(&"    5 |     return total;".to_string()));
    assert!(normal.contains(&"      |     ^~~~~~".to_string()));
    assert!(normal.contains(&"bad.c: In function 'add':".to_string()));
}

#[test]
fn make_failure_golden_and_oracles() {
    let raw = raw_case(FAMILY, "make_fail");
    let (normal, ultra) = renders(MAKE, &raw);
    assert_golden(FAMILY, "make_fail", &normal, &ultra);

    assert_normal_lossless(family_for(MAKE), MAKE, &raw);
    assert_ultra_keeps_failures(
        family_for(MAKE),
        MAKE,
        &raw,
        &[
            "error: 1 | warn: 1",
            "util.c:4:16 'factor' undeclared (first use in this function)",
            "make: *** [Makefile:13: util.o] Error 1",
        ],
    );
    assert_deterministic(family_for(MAKE), MAKE, &raw);
    assert_never_larger(family_for(MAKE), MAKE, &raw);
}

#[test]
fn make_success_with_warnings_keeps_the_warnings_and_the_footer_is_not_larger() {
    let raw = raw_case(FAMILY, "make_warn");
    let (normal, ultra) = renders(MAKE, &raw);
    assert_golden(FAMILY, "make_warn", &normal, &ultra);

    // The footer does not make the output shorter, so rule 3 ships the cleaned raw.
    assert_eq!(normal, raw, "Normal is the cleaned raw when the footer is not a saving");
    assert_eq!(
        ultra,
        vec![
            "ok: built | warnings: 2".to_string(),
            "warn -Wunused-parameter x1 (warn.c:3:23)".to_string(),
            "warn -Wunused-variable x1 (warn.c:8:9)".to_string(),
        ]
    );
    assert_normal_lossless(family_for(MAKE), MAKE, &raw);
    assert_deterministic(family_for(MAKE), MAKE, &raw);
    assert_never_larger(family_for(MAKE), MAKE, &raw);
}

#[test]
fn synthetic_clang_error_golden_and_oracles() {
    let raw = raw_case(FAMILY, "synthetic_clang_error");
    let (normal, ultra) = renders(CLANG, &raw);
    assert_golden(FAMILY, "synthetic_clang_error", &normal, &ultra);

    assert_normal_lossless(family_for(CLANG), CLANG, &raw);
    assert_ultra_keeps_failures(
        family_for(CLANG),
        CLANG,
        &raw,
        &[
            "error: 1 | warn: 1",
            "foo.c:6:12 use of undeclared identifier 'totl'",
            "make: *** [Makefile:3: foo.o] Error 1",
        ],
    );
    assert_deterministic(family_for(CLANG), CLANG, &raw);
    assert_never_larger(family_for(CLANG), CLANG, &raw);
}

#[test]
fn cmake_style_progress_without_a_file_is_dropped_in_normal() {
    let raw: Vec<String> = [
        "[ 33%] Built target util",
        "[ 66%] Building C object CMakeFiles/app.dir/main.c.o",
        "gcc -c main.c -o main.o",
        "[100%] Linking C executable app",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (normal, _) = renders("make", &raw);
    assert!(!normal.iter().any(|l| l.contains("Built target util")));
    assert!(!normal.iter().any(|l| l.contains("Linking C executable")));
    assert!(normal.iter().any(|l| l.contains("CMakeFiles/app.dir/main.c.o")), "a progress line that names a file is kept");
    assert_normal_lossless(family_for("make"), "make", &raw);
}

#[test]
fn unknown_shapes_fall_back_to_the_generic_renderer() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(squeez::rewrite::make_gcc::parse_model(&garbage).is_none());
    assert_eq!(render_command(MAKE, &garbage, Level::Normal).unwrap(), generic::render(&garbage, Level::Normal));
    assert_eq!(render_command(MAKE, &garbage, Level::Ultra).unwrap(), generic::render(&garbage, Level::Ultra));

    // `gcc --version` has no compile line and no diagnostic: not a build output.
    let version = vec!["gcc (Ubuntu 9.4.0-1ubuntu1~20.04.2) 9.4.0".to_string()];
    assert!(squeez::rewrite::make_gcc::parse_model(&version).is_none());
}

#[test]
fn the_family_matches_make_and_the_compilers_only() {
    use squeez::rewrite::make_gcc::MakeGcc;
    use squeez::rewrite::Rewriter;
    for cmd in ["make", "make -j8 all", "gcc -c a.c", "g++ -std=c++17 a.cc", "clang a.c", "clang++ a.cc", "cd build && make", "env CC=clang make"] {
        assert!(Rewriter::matches(&MakeGcc, cmd), "{cmd}");
    }
    for cmd in ["grep make log.txt", "cargo build", "gradle build", "xcodebuild build"] {
        assert!(!Rewriter::matches(&MakeGcc, cmd), "{cmd}");
    }
}

#[test]
fn filter_compress_uses_the_family_in_both_levels() {
    use squeez::config::{Config, Mode};
    use squeez::filter;
    let raw = raw_case(FAMILY, "make_fail");
    let normal = filter::compress(MAKE, raw.clone(), &Config { mode: Mode::Normal, ..Config::default() });
    let ultra = filter::compress(MAKE, raw.clone(), &Config { mode: Mode::Ultra, ..Config::default() });
    assert_eq!(normal, renders(MAKE, &raw).0);
    assert_eq!(ultra, renders(MAKE, &raw).1);
}

#[test]
fn gcc_two_warning_flags_are_grouped_by_flag_in_ultra() {
    // Real gcc 9.4.0 run with -Wall -Wextra: two different flags, one warning each.
    let raw = raw_case(FAMILY, "gcc_warn_two_flags");
    let (normal, ultra) = renders(GCC, &raw);
    assert_golden(FAMILY, "gcc_warn_two_flags", &normal, &ultra);

    assert_eq!(ultra[0], "ok: built | warnings: 2");
    assert!(ultra.contains(&"warn -Wsign-compare x1 (warn.c:6:15)".to_string()), "{ultra:?}");
    assert!(ultra.contains(&"warn -Wunused-variable x1 (warn.c:5:9)".to_string()), "{ultra:?}");
    assert!(!ultra.iter().any(|l| l.contains("In function")), "no In function lines in Ultra");
    assert!(!ultra.iter().any(|l| l.contains("^~")), "no code frames in Ultra");
    assert_normal_lossless(family_for(GCC), GCC, &raw);
    assert_deterministic(family_for(GCC), GCC, &raw);
    assert_never_larger(family_for(GCC), GCC, &raw);
}

/// Every error of the raw output keeps its `file:line:col` and its message in Ultra.
#[test]
fn every_error_keeps_its_location_and_message_in_ultra() {
    use squeez::rewrite::make_gcc::{parse_model, Kind};
    for (cmd, case) in [
        (GCC, "gcc_error"),
        (MAKE, "make_fail"),
        (CLANG, "synthetic_clang_error"),
    ] {
        let raw = raw_case(FAMILY, case);
        let model = parse_model(&raw).expect("parsable");
        let (_, ultra) = renders(cmd, &raw);
        let joined = ultra.join("\n");
        let errors: Vec<_> = model.diags.iter().filter(|d| d.kind == Kind::Error).collect();
        assert!(!errors.is_empty(), "{case} has errors");
        for d in errors {
            let line = match &d.loc {
                Some(loc) => format!("{loc} {}", d.message),
                None => d.raw.clone(),
            };
            assert!(joined.contains(&line), "{case}: Ultra dropped {line:?}:\n{joined}");
        }
    }
}
