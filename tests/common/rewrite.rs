//! Shared helpers for the per-command rewriter tests (T-264,
//! `docs/command-formats.md` section 1, rule 5 and the common rules).
//!
//! Golden files: `tests/golden/rewrite/<family>/<case>/{raw.txt,normal.txt,ultra.txt}`.
//! `raw.txt` is a real capture (or a copy of one); `normal.txt` and `ultra.txt`
//! are the renderings. Regenerate the renderings with
//!
//! ```text
//! SQUEEZ_UPDATE_GOLDEN=1 cargo test --test it test_rewrite_cargo_test::
//! ```
//!
//! only when a rendering change is intended. The raw captures are never
//! rewritten by the harness.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use squeez::rewrite::{Family, Level};
use squeez::strategies::normal::bytes;

pub fn golden_dir(family: &str, case: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/rewrite")
        .join(family)
        .join(case)
}

pub fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .lines()
        .map(str::to_string)
        .collect()
}

/// The raw capture of a case, as lines.
pub fn raw_case(family: &str, case: &str) -> Vec<String> {
    read_lines(&golden_dir(family, case).join("raw.txt"))
}

fn joined(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        lines.join("\n") + "\n"
    }
}

/// Compare the Normal and Ultra renderings with their golden files. With
/// `SQUEEZ_UPDATE_GOLDEN=1` the files are written instead.
pub fn assert_golden(family: &str, case: &str, normal: &[String], ultra: &[String]) {
    let dir = golden_dir(family, case);
    let update = std::env::var("SQUEEZ_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    if update {
        std::fs::create_dir_all(&dir).unwrap();
    }
    for (name, lines) in [("normal.txt", normal), ("ultra.txt", ultra)] {
        let path = dir.join(name);
        let text = joined(lines);
        if update {
            std::fs::write(&path, &text).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "missing golden {}; regenerate with SQUEEZ_UPDATE_GOLDEN=1",
                path.display()
            )
        });
        assert_eq!(text, want, "{family}/{case}/{name} differs from its golden file");
    }
}

/// Section 1, rule 5: the facts of the Normal rendering equal the facts of the
/// raw output. Both sides go through the family's own `facts()` oracle.
pub fn assert_normal_lossless(family: &dyn Family, cmd: &str, raw: &[String]) {
    let raw_facts = family.facts(raw).expect("raw output must be understood by the oracle");
    let normal = family
        .render(cmd, raw, Level::Normal)
        .expect("a parsable output must render in Normal");
    let normal_facts = family
        .facts(&normal)
        .expect("the Normal rendering must be readable by the oracle");
    assert_eq!(
        normal_facts, raw_facts,
        "Normal lost or changed a fact.\nonly in raw: {:?}\nonly in normal: {:?}",
        raw_facts.difference(&normal_facts).collect::<Vec<_>>(),
        normal_facts.difference(&raw_facts).collect::<Vec<_>>(),
    );
}

/// Section 1, rule 5: every failure's id, location and message part appear in
/// the Ultra rendering.
pub fn assert_ultra_keeps_failures(family: &dyn Family, cmd: &str, raw: &[String], needles: &[&str]) {
    let ultra = family
        .render(cmd, raw, Level::Ultra)
        .expect("a parsable output must render in Ultra")
        .join("\n");
    for needle in needles {
        assert!(ultra.contains(needle), "Ultra dropped {needle:?}:\n{ultra}");
    }
}

/// Section 1, rule 4: the same input renders the same lines, twice, at both
/// levels.
pub fn assert_deterministic(family: &dyn Family, cmd: &str, raw: &[String]) {
    for level in [Level::Normal, Level::Ultra] {
        let a = family.render(cmd, raw, level);
        let b = family.render(cmd, raw, level);
        assert_eq!(a, b, "{level:?} rendering is not deterministic");
    }
}

/// Section 1, rule 3: a rendering is never larger than the cleaned input.
pub fn assert_never_larger(family: &dyn Family, cmd: &str, raw: &[String]) {
    let raw_bytes: usize = bytes(raw);
    for level in [Level::Normal, Level::Ultra] {
        let out = family.render(cmd, raw, level).expect("renders");
        let out_bytes: usize = bytes(&out);
        assert!(out_bytes <= raw_bytes, "{level:?} is larger: {out_bytes} > {raw_bytes}");
    }
}
