//! The net-win gate must account for the header, and the header is the only
//! place a stash key appears.
//!
//! The header is ~15-40 tokens and ships only because compression ran, so it
//! is compression-attributable overhead. A call that saves less than its own
//! header costs ships the original, with no header at all.

use std::process::Command;

fn squeez_bin() -> &'static str {
    env!("CARGO_BIN_EXE_squeez")
}

/// Runs `squeez wrap <cmd>` against an isolated SQUEEZ_DIR so the session
/// cache of one test can't answer another's call.
fn wrap(dir: &str, extra_config: &str, cmd: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        format!("{dir}/config.ini"),
        format!("mode = ultra\nenabled = true\n{extra_config}"),
    )
    .unwrap();
    let out = Command::new(squeez_bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", dir)
        .output()
        .expect("squeez wrap should run");
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// As `wrap`, but in the default mode (Normal): no stash, no header, no key.
fn wrap_normal(dir: &str, cmd: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        format!("{dir}/config.ini"),
        "enabled = true\n",
    )
    .unwrap();
    let out = Command::new(squeez_bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", dir)
        .output()
        .expect("squeez wrap should run");
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn tmp(name: &str) -> String {
    let d = std::env::temp_dir().join(format!("squeez-emission-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&d);
    d.to_string_lossy().to_string()
}

#[test]
fn a_call_with_nothing_to_compress_is_gated_to_verbatim_passthrough() {
    // 60 structurally distinct lines: no repetition for dedup, and the
    // varying field is alphabetic so the log-template stage can't collapse
    // it either. Nothing is saved, so nothing should be claimed.
    let dir = tmp("nothing");
    let cmd = "awk \"BEGIN{for(i=0;i<60;i++){s=\\\"\\\";n=i;\
for(j=0;j<4;j++){s=sprintf(\\\"%c\\\",97+(n%26)) s;n=int(n/26)};\
print \\\"record \\\" s \\\" completed with status ok and no further detail\\\"}}\"";
    let out = wrap_normal(&dir, cmd);

    assert!(
        !out.contains("squeez_retrieve"),
        "a gated call must not ship a key:\n{out}"
    );
    assert!(!out.contains("# squeez"), "a gated call must print no header:\n{out}");
    // Gating is a passthrough, not a drop — the content survives intact.
    assert!(out.contains("record aaaa completed"), "{out}");
    assert!(out.contains("record aacg completed"), "{out}");
}

#[test]
fn a_real_win_ships_a_one_line_header_with_the_key() {
    // 400 distinct progress lines: Ultra keeps the head and tail and stashes the
    // rest, far past the header's cost, so the same code path that gated above
    // must let this through. (Identical lines dedup losslessly and need no stash.)
    let dir = tmp("realwin");
    let cmd = "for i in $(seq 1 400); do echo \"progress item $i of 400 done\"; done";
    let out = wrap(&dir, "", cmd);

    let header = out
        .lines()
        .find(|l| l.starts_with("# squeez ["))
        .unwrap_or_else(|| panic!("a real win must print the header:\n{out}"));
    assert!(header.contains(" tok ("), "{header}");
    assert!(header.contains(" lines) | squeez_retrieve key=\""), "{header}");
    assert!(header.ends_with('"'), "{header}");
}

#[test]
fn the_header_key_is_a_stashed_blob_and_is_the_only_pointer() {
    let dir = tmp("shape");
    let cmd = "for i in $(seq 1 400); do echo \"progress item $i of 400 done\"; done";
    let out = wrap(&dir, "", cmd);
    let header = out
        .lines()
        .find(|l| l.starts_with("# squeez ["))
        .expect("header should be present");
    let key = header
        .split("key=\"")
        .nth(1)
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("header should carry the key");
    assert_eq!(key.len(), 16, "{header}");
    // The old separate marker line is gone.
    assert!(!out.contains("squeez_stash_search"), "{out}");
    assert!(!out.contains("-line output stored"), "{out}");
    // The key names the stashed original.
    let blob = std::path::Path::new(&dir).join("blobs").join(key);
    assert!(blob.exists(), "the key must name a stashed blob at {}", blob.display());
}
