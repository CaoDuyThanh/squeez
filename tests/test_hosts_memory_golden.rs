//! Golden test for the instruction block every host writes into its memory
//! file. The refactor that shares the block builder must not change a byte.
//!
//! Each host runs `inject_memory` twice in a throwaway `HOME`: once on an
//! empty home, then again after user rules are appended to the file it wrote
//! (so the strip-and-rewrite path runs too). The result is compared with
//! `tests/golden/memory/<host>_{fresh,rerun}.txt`. The binary path that the
//! teach line embeds is replaced by `<SQUEEZ_BIN>` on both sides.
//!
//! Regenerate with `SQUEEZ_UPDATE_GOLDEN=1 cargo test --test test_hosts_memory_golden`
//! only when a block change is intended.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use squeez::commands::retrieve_cmd::squeez_bin;
use squeez::config::Config;
use squeez::hosts::all_hosts;
use squeez::memory::Summary;

static ENV_GUARD: Mutex<()> = Mutex::new(());

const SUMMARY_LINE: &str = r#"{"date":"2026-04-07","duration_min":12,"tokens_saved":3400,"files_touched":["src/a.rs"],"files_committed":[],"test_summary":"12 passed","errors_resolved":[],"git_events":[],"ts":555}"#;

const BLOCK_START: &str = "<!-- squeez:start -->";

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/memory")
}

fn fresh_home(host: &str) -> PathBuf {
    let uniq = format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        std::process::id()
    );
    let path = std::env::temp_dir().join(format!("squeez-golden-{host}-{uniq}"));
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Every file under `dir` that carries a squeez block, as (relative path, text).
fn squeez_files(root: &Path) -> Vec<(String, String)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                if text.contains(BLOCK_START) {
                    let rel = path.strip_prefix(root).unwrap().display().to_string();
                    out.push((rel, text));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn render(files: &[(String, String)], bin: &str) -> String {
    files
        .iter()
        .map(|(rel, text)| format!("=== {rel} ===\n{}", text.replace(bin, "<SQUEEZ_BIN>")))
        .collect()
}

/// Compare `actual` with the stored golden, or write it in update mode.
fn check(name: &str, actual: &str, update: bool, failures: &mut Vec<String>) {
    let path = golden_dir().join(format!("{name}.txt"));
    if update {
        std::fs::create_dir_all(golden_dir()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    match std::fs::read_to_string(&path) {
        Ok(expected) if expected == actual => {}
        Ok(expected) => failures.push(format!(
            "{name}: block differs from golden\n--- expected\n{expected}\n--- actual\n{actual}"
        )),
        Err(e) => failures.push(format!("{name}: golden missing ({e}); run with SQUEEZ_UPDATE_GOLDEN=1")),
    }
}

#[test]
fn every_host_writes_the_golden_memory_block() {
    let _guard = ENV_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let update = std::env::var("SQUEEZ_UPDATE_GOLDEN").is_ok();

    let prev_home = std::env::var("HOME").ok();
    let prev_userprofile = std::env::var("USERPROFILE").ok();
    let prev_hermes = std::env::var("HERMES_HOME").ok();
    let prev_squeez_dir = std::env::var("SQUEEZ_DIR").ok();
    std::env::remove_var("USERPROFILE");
    std::env::remove_var("HERMES_HOME");
    std::env::remove_var("SQUEEZ_DIR");

    let bin = squeez_bin();
    let cfg = Config::default();
    let summaries = vec![Summary::from_jsonl_line(SUMMARY_LINE).expect("summary fixture")];
    let mut failures = Vec::new();

    for host in all_hosts() {
        let name = host.name();
        let home = fresh_home(name);
        std::env::set_var("HOME", &home);

        // Hermes injects only where SOUL.md exists; create it empty.
        if name == "hermes" {
            let soul = home.join(".hermes/profiles/default/SOUL.md");
            std::fs::create_dir_all(soul.parent().unwrap()).unwrap();
            std::fs::write(&soul, "").unwrap();
        }

        host.inject_memory(&cfg, &summaries).expect("first inject");
        let fresh = render(&squeez_files(&home), &bin);
        check(&format!("{name}_fresh"), &fresh, update, &mut failures);

        // Append user rules below the block, then inject again.
        for (rel, _) in squeez_files(&home) {
            let path = home.join(rel);
            let mut text = std::fs::read_to_string(&path).unwrap();
            text.push_str("\n# my rules\nuse tabs\n");
            std::fs::write(&path, text).unwrap();
        }
        host.inject_memory(&cfg, &summaries).expect("second inject");
        let rerun = render(&squeez_files(&home), &bin);
        check(&format!("{name}_rerun"), &rerun, update, &mut failures);

        let _ = std::fs::remove_dir_all(&home);
    }

    restore("HOME", prev_home);
    restore("USERPROFILE", prev_userprofile);
    restore("HERMES_HOME", prev_hermes);
    restore("SQUEEZ_DIR", prev_squeez_dir);

    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

fn restore(key: &str, prev: Option<String>) {
    match prev {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
}
