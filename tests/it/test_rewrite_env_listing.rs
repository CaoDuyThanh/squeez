//! `env` and `printenv` with no command to run (`docs/command-formats.md` section 2.4).
//!
//! Capture: `env_dump` is the bench fixture (a real `env` dump, committed earlier).
//! env is never column-collapsed: Normal is the capture verbatim.

//! Entry 3 (rewrite.md): `=N` back-references in PATH-like values, the note line
//! `# NAME: =N repeats entry N` above the first rewritten variable.
//!
//! The undo proof (`undo`) drops the note line and expands each `=N` of every
//! rewritten value. It is run on the sample and every `env_*` row of
//! `tests/testcase.csv`, and on the real `env` of this machine. A failure message
//! names a variable, never its value.

use crate::common;

use std::process::Command;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};
use squeez::strategies::normal::bytes;

const FAMILY: &str = "env_listing";
const CMD: &str = "env";

fn family() -> &'static dyn Family {
    for_command(CMD).expect("env has a family")
}

#[test]
fn golden_and_oracles() {
    let raw = raw_case(FAMILY, "env_dump");
    let f = family();
    let normal = f.render(CMD, &raw, Level::Normal).expect("parsable");
    let ultra = f.render(CMD, &raw, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "env_dump", &normal, &ultra);
    assert_normal_lossless(f, CMD, &raw);
    assert_deterministic(f, CMD, &raw);
    assert_never_larger(f, CMD, &raw);
}

#[test]
fn normal_is_the_capture_verbatim_values_included() {
    let raw = raw_case(FAMILY, "env_dump");
    assert_eq!(family().render(CMD, &raw, Level::Normal).unwrap(), raw);
}

#[test]
fn ultra_is_one_line_of_keys_with_no_value_in_it() {
    let raw = raw_case(FAMILY, "env_dump");
    let ultra = family().render(CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 1, "{ultra:?}");
    assert!(ultra[0].starts_with(&format!("{} variables: ", raw.len())), "{ultra:?}");
    assert!(!ultra[0].contains('='), "keys only: {ultra:?}");
    // Forty keys are listed; the rest are counted.
    if raw.len() > 40 {
        assert!(ultra[0].ends_with(&format!(", +{} more", raw.len() - 40)), "{ultra:?}");
    }
    for line in raw.iter().take(40) {
        let (key, _) = line.split_once('=').expect("every line is KEY=value");
        assert!(ultra[0].contains(key), "{key} is listed");
    }
    for line in &raw {
        let (key, value) = line.split_once('=').expect("every line is KEY=value");
        if value.len() >= 8 {
            assert!(!ultra[0].contains(value), "the value of {key} is not shown");
        }
    }
}

#[test]
fn garbage_is_not_a_listing() {
    let garbage = vec!["not a variable line".to_string()];
    assert!(family().render(CMD, &garbage, Level::Normal).is_none());
}

// ── Normal layout (rewrite.md entry 3): the undo proof ────────────────────────

/// The `env_*` rows the family does not rewrite because it does not read them: a
/// `printenv NAME` output (no `NAME=`, no listing), and a listing with a value that
/// spans lines (not `KEY=value`).
const UNRUN_ROWS: &[&str] = &["env_printenv_path", "env_multiline_value"];

fn is_note(line: &str) -> bool {
    line.starts_with("# ") && line.ends_with(": =N repeats entry N")
}


/// Undoes the layout. The note lines go. A line that Normal left as it was is kept
/// as it was. A rewritten line has each `=N` replaced by the entry at position N of
/// the value expanded so far. This is written from the rule, not from the family.
///
/// The original is compared with its trailing blanks removed: Normal's line cleaning
/// drops them on every family (a value such as `HISTTIMEFORMAT=%F %T ` loses its
/// last blank), so that is the byte form Normal can give back.
fn undo(normal: &[String], original: &[String]) -> Vec<String> {
    let kept: Vec<&String> = normal.iter().filter(|l| !is_note(l)).collect();
    assert_eq!(kept.len(), original.len(), "the variables are the same in number");
    kept.iter()
        .zip(original)
        .map(|(n, o)| {
            let o = o.trim_end();
            if *n == o {
                return o.to_string();
            }
            let (key, value) = n.split_once('=').expect("a KEY=value line");
            let mut entries: Vec<String> = Vec::new();
            for e in value.split(':') {
                let back = e.strip_prefix('=').and_then(|d| d.parse::<usize>().ok());
                match back {
                    Some(p) if (1..=entries.len()).contains(&p) => entries.push(entries[p - 1].clone()),
                    _ => entries.push(e.to_string()),
                }
            }
            format!("{key}={}", entries.join(":"))
        })
        .collect()
}

#[test]
fn undoing_the_layout_gives_back_the_original_on_the_sample_and_every_edge_row() {
    let mut checked = 0;
    for case in load().into_iter().filter(|c| c.name.starts_with("env_")) {
        let original: Vec<String> = case.original.lines().map(String::from).collect();
        let family = for_command(&case.command);
        let normal = family.and_then(|f| f.render(&case.command, &original, Level::Normal));
        let Some(normal) = normal else {
            assert!(UNRUN_ROWS.contains(&case.name.as_str()), "{}: not understood but not listed", case.name);
            continue;
        };
        let trimmed: Vec<String> = original.iter().map(|l| l.trim_end().to_string()).collect();
        assert_eq!(undo(&normal, &original), trimmed, "{}", case.name);
        let ultra = family.unwrap().render(&case.command, &original, Level::Ultra).unwrap();
        assert!(bytes(&ultra) <= bytes(&normal), "{}: Ultra is larger than Normal", case.name);
        checked += 1;
    }
    assert!(checked >= 7, "only {checked} rewritable rows checked");
}

#[test]
fn undoing_the_layout_gives_back_the_real_env_of_this_machine() {
    let Ok(out) = Command::new("env").output() else {
        eprintln!("env is not available: skipped");
        return;
    };
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    let Some(normal) = family().render(CMD, &raw, Level::Normal) else {
        eprintln!("the live env is not a KEY=value listing: skipped");
        return;
    };
    let undone = undo(&normal, &raw);
    assert_eq!(undone.len(), raw.len());
    for (i, (u, r)) in undone.iter().zip(&raw).enumerate() {
        if u != r.trim_end() {
            let key = r.split('=').next().unwrap_or("");
            panic!("line {i}: variable {key} is not restored by the undo");
        }
    }
}

#[test]
fn a_repeated_path_gets_the_note_line_above_the_rewritten_path() {
    let case = load().into_iter().find(|c| c.name == "env_first_occurrence_is_position_one").expect("the row is in testcase.csv");
    let original: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family().render(CMD, &original, Level::Normal).unwrap();
    assert_eq!(normal[0], "# PATH: =N repeats entry N");
    assert_eq!(normal.len(), 3, "the note line, the PATH line and HOME");
    assert!(normal[1].starts_with("PATH=") && normal[1].contains(":=1"), "{}", normal[1]);
}

#[test]
fn a_real_path_without_repeats_gets_no_note_line() {
    // `env_path_sample` is a real `env` capture: no entry repeats, so the listing stays as it is.
    let case = load().into_iter().find(|c| c.name == "env_path_sample").expect("the sample is in testcase.csv");
    let original: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family().render(CMD, &original, Level::Normal).unwrap();
    let trimmed: Vec<String> = original.iter().map(|l| l.trim_end().to_string()).collect();
    assert_eq!(normal, trimmed);
}
