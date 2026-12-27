//! A closed stdout ends the command quietly (T-271, item 8b): `squeez filter ... |
//! head` must not panic with "failed printing to stdout: Broken pipe". The
//! process either exits 0 or is ended by SIGPIPE, the Unix default for a filter.

#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_squeez")
}

/// Run `squeez args` with its stdout already closed, feeding `input` on stdin.
/// Returns the exit status and stderr.
fn run_with_closed_stdout(args: &[&str], input: &[u8]) -> (std::process::ExitStatus, String) {
    let mut child = Command::new(bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn squeez");
    // The reader end goes away before squeez writes anything.
    drop(child.stdout.take());
    let mut stdin = child.stdin.take().expect("stdin");
    let data = input.to_vec();
    // Feeding stdin may fail once squeez exits: that is fine for this test.
    let writer = std::thread::spawn(move || {
        let _ = crate::common::spawn::write_stdin(&mut stdin, &data);
    });
    let out = child.wait_with_output().expect("wait");
    let _ = writer.join();
    (out.status, String::from_utf8_lossy(&out.stderr).into_owned())
}

fn assert_quiet(status: std::process::ExitStatus, stderr: &str) {
    assert!(
        !stderr.contains("panicked") && !stderr.contains("Broken pipe") && !stderr.contains("RUST_BACKTRACE"),
        "a closed stdout must not panic:\n{stderr}"
    );
    let ok = status.success() || status.signal() == Some(libc::SIGPIPE);
    assert!(ok, "expected exit 0 or SIGPIPE, got {status:?} with stderr:\n{stderr}");
}

#[test]
fn filter_with_a_closed_stdout_ends_quietly() {
    // Big enough that squeez is still writing when the reader is gone.
    let input: Vec<u8> = (0..200_000).map(|i| format!("line {i} some text here\n")).collect::<String>().into_bytes();
    let (status, stderr) = run_with_closed_stdout(&["filter", "generic"], &input);
    assert_quiet(status, &stderr);
}

#[test]
fn wrap_with_a_closed_stdout_ends_quietly() {
    let (status, stderr) = run_with_closed_stdout(&["wrap", "seq", "1", "300000"], b"");
    assert_quiet(status, &stderr);
}
