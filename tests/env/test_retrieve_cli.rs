//! `squeez retrieve` / `squeez stash-search` as real processes: the verbatim
//! blob comes back, and the same command run through `squeez wrap` (what the
//! Bash hook does) is not compressed again.

use crate::common;

use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_squeez");

fn sandbox(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("squeez-retrieve-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stash `content` under `dir` and return its retrieval id.
fn stash(dir: &PathBuf, content: &str) -> String {
    std::env::set_var("SQUEEZ_DIR", dir);
    let id = squeez::context::retrieve::store(content).expect("stash");
    std::env::remove_var("SQUEEZ_DIR");
    id
}

fn squeez(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env("SQUEEZ_DIR", dir)
        .output()
        .expect("run squeez")
}

/// A long, compressible output: any compressor would cut it if the retrieval
/// commands were not exempt.
fn long_original() -> String {
    (0..300)
        .map(|i| format!("This is just really basically a simple line {i} that you should basically read."))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[test]
fn retrieve_prints_the_stored_original_verbatim() {
    let _env = common::env_lock();
    let dir = sandbox("retrieve_verbatim");
    let original = long_original();
    let id = stash(&dir, &original);

    let out = squeez(&dir, &["retrieve", &id]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), original);
}

#[test]
fn wrapped_retrieve_is_not_compressed_again() {
    let _env = common::env_lock();
    let dir = sandbox("wrap_retrieve");
    let original = long_original();
    let id = stash(&dir, &original);

    let cmd = format!("{BIN} retrieve {id}");
    let out = squeez(&dir, &["wrap", &cmd]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout, original, "wrap must return the blob byte-for-byte, no header or marker");
}

#[test]
fn retrieve_of_unknown_key_fails_with_a_reason() {
    let _env = common::env_lock();
    let dir = sandbox("retrieve_unknown");
    let out = squeez(&dir, &["retrieve", "0000000000000000"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no stored output"));
}

#[test]
fn stash_search_finds_a_lost_key_by_words() {
    let _env = common::env_lock();
    let dir = sandbox("stash_search");
    let id = stash(&dir, &long_original());

    let out = squeez(&dir, &["stash-search", "basically", "read"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains(&id));
}

#[test]
fn bypassed_retrieval_prints_no_squeez_header() {
    let _env = common::env_lock();
    // `squeez stash-search` is on the bypass list: wrap passes it through, so
    // the output is the raw answer with no `# squeez` header.
    let dir = sandbox("bypass_no_header");
    let cmd = format!("{BIN} stash-search zzz_no_such_term");
    let out = squeez(&dir, &["wrap", &cmd]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("no matches"), "{stdout}");
    assert!(!stdout.contains("# squeez"), "bypassed output must carry no header: {stdout}");
}
