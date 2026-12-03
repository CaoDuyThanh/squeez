//! Normal mode is lossless (`docs/lossless-normal-mode.md`, section 8).
//!
//! Every fixture is run through the Normal path and checked against an
//! independent oracle: the only things removed are ANSI escapes, carriage-return
//! frames (last segment kept), trailing whitespace and spinner-only lines.
//! Repeats are allowed only as `line  [×N]` for consecutive identical lines,
//! and decoding those tags must give back the oracle's lines exactly.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use squeez::config::{Config, Mode};
use squeez::filter;
use squeez::strategies::smart_filter::strip_ansi;
use squeez::strategies::normal::bytes;

const SPINNER: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

fn normal() -> Config {
    Config {
        mode: Mode::Normal,
        ..Config::default()
    }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bench/fixtures")
}

fn fixtures() -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(fixtures_dir()).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".txt") {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).unwrap();
        out.push((name, text.lines().map(String::from).collect()));
    }
    out.sort();
    out
}

/// What Normal is allowed to remove, written out independently of the code
/// under test.
fn oracle(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|raw| {
            let mut s = strip_ansi(raw);
            if s.ends_with('\r') {
                s.pop();
            }
            if let Some(i) = s.rfind('\r') {
                s = s[i + 1..].to_string();
            }
            let s = s.trim_end().to_string();
            let spinner_only = s.chars().any(|c| SPINNER.contains(&c))
                && s.chars().all(|c| SPINNER.contains(&c) || c.is_whitespace());
            (!spinner_only).then_some(s)
        })
        .collect()
}

/// The oracle for a git diff: the lines Normal keeps. For each plain modification
/// (`diff --git a/P b/P` with equal paths) the `--- a/P` and `+++ b/P` lines before
/// its first hunk are dropped, since they repeat the file line (rewrite.md entry 4,
/// T-278). Every other line is kept as printed: the rewriter does not trim a diff's
/// context lines (`GitDiff::clean`), so this oracle does not trim them either.
fn git_diff_oracle(lines: &[String]) -> Vec<String> {
    let lines = lines.to_vec();
    let mut out = Vec::new();
    let mut pair: Option<(String, String)> = None;
    let mut in_header = false;
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            let (old, new) = rest.split_once(" b/").unwrap_or(("", ""));
            pair = (old == new && !old.is_empty())
                .then(|| (format!("--- a/{old}"), format!("+++ b/{new}")));
            in_header = true;
        } else if line.starts_with("@@") {
            in_header = false;
            pair = None;
        }
        let dropped = in_header
            && pair
                .as_ref()
                .is_some_and(|(minus, plus)| line == minus && lines.get(i + 1) == Some(plus));
        if dropped {
            i += 2;
            continue;
        }
        out.push(line.clone());
        i += 1;
    }
    out
}

/// `text  [×N]` → `text` repeated N times. Other lines pass through.
fn decode(out: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    for line in out {
        match parse_tag(line) {
            Some((text, n)) => (0..n).for_each(|_| v.push(text.to_string())),
            None => v.push(line.clone()),
        }
    }
    v
}

fn parse_tag(line: &str) -> Option<(&str, usize)> {
    let body = line.strip_suffix(']')?;
    let marker = "  [×";
    let idx = body.rfind(marker)?;
    let n: usize = body[idx + marker.len()..].parse().ok()?;
    Some((&line[..idx], n))
}


#[test]
fn normal_is_lossless_on_every_fixture() {
    let fixtures = fixtures();
    assert!(fixtures.len() >= 20, "fixtures missing: {}", fixtures.len());
    // The generic pass gives exact lines. `ls -la` also runs the column step of
    // `src/rewrite/columns.rs`, which rewrites padding and nothing
    // else: its lines are compared without whitespace, in order, and the line
    // count must match. The other JSON/table/status steps are checked by their
    // own unit tests; these commands have none.
    for cmd in ["git diff", "cargo build", "npm install", "node run.js", "generic-cmd", "ls -la"] {
        for (name, lines) in &fixtures {
            let out = filter::compress(cmd, lines.clone(), &normal());
            if cmd == "ls -la" {
                let got = decode(&out);
                let want = oracle(lines);
                assert_eq!(got.len(), want.len(), "{name} via `{cmd}`: line count");
                for (g, w) in got.iter().zip(&want) {
                    let strip = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
                    assert_eq!(strip(g), strip(w), "{name} via `{cmd}`");
                }
            } else if cmd == "cargo build" && squeez::rewrite::facts_for(cmd, lines).is_some() {
                // Superseded by T-266: a cargo build output that parses goes through
                // its rewriter, which folds registry `Compiling`/`Downloaded` lines
                // into a count and adds a header and footer (docs/command-formats.md
                // 2.2). Its lossless contract is the family oracle, not verbatim lines.
                assert_eq!(
                    squeez::rewrite::facts_for(cmd, &out),
                    squeez::rewrite::facts_for(cmd, lines),
                    "{name} via `{cmd}`"
                );
            } else if cmd == "git diff" && lines.iter().any(|l| l.starts_with("diff --git ")) {
                // A `diff --git` line is the file header `path  +A -D` (or `path  binary`)
                // in Normal (docs/command-formats.md 2.3); the `---`/`+++` pair of a plain
                // modification is dropped (rewrite.md entry 4, T-278); every other line is
                // unchanged. The undo of that drop is tests/test_git_diff_layout.rs.
                let got = decode(&out);
                let want = git_diff_oracle(lines);
                assert_eq!(got.len(), want.len(), "{name} via `{cmd}`: line count");
                for (g, w) in got.iter().zip(&want) {
                    if w.starts_with("diff --git ") && g != w {
                        assert!(g.contains("  +") || g.ends_with("  binary"), "{name}: not a file header: {g}");
                    } else {
                        assert_eq!(g, w, "{name} via `{cmd}`");
                    }
                }
            } else {
                assert_eq!(decode(&out), oracle(lines), "{name} via `{cmd}`");
            }
        }
    }
}

#[test]
fn normal_output_is_never_larger_than_the_input() {
    for (name, lines) in fixtures() {
        let out = filter::compress("cat x", lines.clone(), &normal());
        assert!(bytes(&out) <= bytes(&lines), "{name} grew: {} > {}", bytes(&out), bytes(&lines));
    }
}

#[test]
fn normal_emits_no_truncation_grouping_or_relevance_tags() {
    const FORBIDDEN: &[&str] = &[
        "lines truncated]",
        "[collapsed]",
        "[grouped]",
        "by relevance",
        "[squeez:",
        "modified",
    ];
    for (name, lines) in fixtures() {
        let out = filter::compress("grep -rn x .", lines.clone(), &normal());
        for tag in FORBIDDEN {
            if lines.iter().any(|l| l.contains(tag)) {
                continue; // the tag text is part of the input, not squeez's
            }
            assert!(
                out.iter().all(|l| !l.contains(tag)),
                "{name}: Normal emitted {tag:?}"
            );
        }
    }
}

/// Acceptance 3: a 14397-line git diff is sent in full, in order, with the pair
/// that repeats the file's path dropped (rewrite.md entry 4, T-278).
fn big_diff() -> Vec<String> {
    let mut v = vec![
        "diff --git a/src/big.rs b/src/big.rs".to_string(),
        "--- a/src/big.rs".to_string(),
        "+++ b/src/big.rs".to_string(),
        "@@ -1,14397 +1,14397 @@".to_string(),
    ];
    v.extend((0..14_393).map(|i| format!("+    let value_{i} = compute({i}, \"path/{i}.rs\");")));
    v
}

#[test]
fn fourteen_thousand_line_diff_is_sent_in_full_by_the_filter() {
    // Normal keeps every line but two: the `diff --git` line becomes the file header
    // `src/big.rs  +14393 -0` (docs/command-formats.md 2.3), and the `---`/`+++` pair
    // that repeats the path is dropped (rewrite.md entry 4, T-278).
    let input = big_diff();
    assert_eq!(input.len(), 14_397);
    let out = filter::compress("git diff", input.clone(), &normal());
    assert_eq!(out.len(), input.len() - 2);
    assert_eq!(out[0], "src/big.rs  +14393 -0");
    assert_eq!(out[1..], input[3..]);
}

#[test]
fn fourteen_thousand_line_diff_is_sent_in_full_through_the_binary() {
    let dir = std::env::temp_dir().join(format!("squeez-normal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = big_diff();
    let mut child = Command::new(env!("CARGO_BIN_EXE_squeez"))
        .args(["filter", "git diff"])
        .env("SQUEEZ_DIR", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("squeez filter should run");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.join("\n").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let got: Vec<&str> = stdout.lines().collect();
    // Two lines fewer: the `---`/`+++` pair of the plain modification (T-278).
    assert_eq!(got.len(), input.len() - 2, "line count changed");
    // The first line is the file header; every other line is unchanged and in place.
    assert_eq!(got[0], "src/big.rs  +14393 -0");
    assert!(got[1..].iter().zip(&input[3..]).all(|(a, b)| a == b), "a line changed or moved");
    let _ = std::fs::remove_dir_all(&dir);
}
