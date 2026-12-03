//! Marker allowlist: the only squeez-authored text a tool output may carry is
//! the `# squeez` header and the sig-mode `# read a body: sed …` hint. Every
//! advisory, notice or tag is out of tool output. Cross-call pointers
//! (`identical to`, `similar to`) were removed in T-263.
//!
//! Runs a representative set of wrapped calls through the real binary and
//! checks each output line.

use std::process::Command;

fn bin() -> String {
    env!("CARGO_BIN_EXE_squeez").to_string()
}

fn wrap(label: &str, cmd: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "squeez_allowlist_{}_{}",
        label,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.ini"), "net_win_min_tokens = 0\n").unwrap();
    let out = Command::new(bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", &dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// Advisory tags that were removed from tool output and must never reappear.
const FORBIDDEN_PREFIXES: &[&str] = &[
    "[budget:",
    "[agents:",
    "[forced:",
    "[adaptive:",
    "[anchors:",
    "[squeez: full ",
    "[squeez: kept ",
    "[squeez: cache idle",
    "[squeez: HIGH",
    "[squeez: WORKFLOW",
    "[squeez: LOOP",
    "[squeez: POLLING",
    "[squeez: hint",
    "[squeez: original not stashed",
    "[squeez: cmd references",
    "[squeez: sub-agent",
    "[squeez: agent prompt",
    "[squeez: truncated",
];

/// The only bracketed squeez text a tool output may carry.
fn allowed(line: &str) -> bool {
    !line.contains("[squeez")
}

#[test]
fn representative_calls_emit_only_allowlisted_squeez_text() {
    let calls = [
        "for i in $(seq 1 400); do echo 'identical repeated progress line'; done",
        "seq 1 600",
        "seq 1 2000",
        "for i in $(seq 1 500); do echo \"match line $i in src/lib.rs\"; done",
        "yes 'Authorization: Bearer TESTTOKEN012345678901234567890123456789' | head -n 400",
        "echo checking .env now",
        "echo hello",
        "for i in $(seq 1 300); do echo \"error: failure number $i in module x\"; done",
    ];
    for (i, cmd) in calls.iter().enumerate() {
        let out = wrap(&format!("call{i}"), cmd);
        for line in out.lines() {
            assert!(allowed(line), "non-allowlisted squeez text from `{cmd}`: {line}");
            assert!(
                !line.starts_with("[... ") && !line.contains("lines truncated"),
                "truncation notice reappeared from `{cmd}`: {line}"
            );
            assert!(
                !FORBIDDEN_PREFIXES.iter().any(|p| line.starts_with(p)),
                "removed advisory reappeared from `{cmd}`: {line}"
            );
        }
    }
}
