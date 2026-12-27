//! Auto mode's "other" category (T-427): a command with no layout family is cut to one learned share
//! (`shrink_start` first), its original is stashed, and its key learns from the outcome. A command
//! with a family keeps its own key and is unchanged. Each test runs `squeez wrap` against its own
//! SQUEEZ_DIR, through the child process only (the environment of this process is not changed).

use std::path::{Path, PathBuf};
use std::process::Command;

fn squeez_bin() -> &'static str {
    env!("CARGO_BIN_EXE_squeez")
}

/// A fresh SQUEEZ_DIR whose config.ini is `config` (after `enabled = true`).
fn dir_with(tag: &str, config: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("squeez-auto-other-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.ini"), format!("enabled = true\n{config}")).unwrap();
    dir
}

/// `squeez wrap <cmd>` against `dir`: the stdout, header included.
fn wrap(dir: &Path, cmd: &str) -> String {
    let out = Command::new(squeez_bin())
        .args(["wrap", cmd])
        .env("SQUEEZ_DIR", dir)
        .output()
        .expect("squeez wrap runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The command's own stdout, run by the shell directly.
fn raw(cmd: &str) -> String {
    let out = Command::new("sh").arg("-c").arg(cmd).output().expect("sh runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The `squeez_retrieve key="…"` of a header line.
fn retrieve_key(header: &str) -> String {
    let rest = header.split("key=\"").nth(1).expect("the header names a retrieve key");
    rest.split('"').next().unwrap().to_string()
}

/// The learned number of `key` in the dir's auto_mode.tsv (NaN when it has no line).
fn learned(dir: &Path, key: &str) -> f64 {
    let text = std::fs::read_to_string(dir.join("sessions").join("auto_mode.tsv")).unwrap_or_default();
    text.lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.first() == Some(&"K") && f.get(1) == Some(&key)).then(|| f[2].parse().unwrap())
        })
        .unwrap_or(f64::NAN)
}

/// A loop of a few hundred long lines with one error line in the middle. A loop is a compound, so
/// the command has no family: it is the "other" category.
const BIG: &str = r#"for i in $(seq 1 300); do echo "step $i: processing record number $i of the nightly batch, status ok"; if [ $i -eq 150 ]; then echo "error: disk full at step 150"; fi; done"#;

#[test]
fn an_other_command_is_cut_to_shrink_start_keeps_its_edges_and_errors_and_returns_its_original() {
    let dir = dir_with("cut", "mode = auto\n");
    let out = wrap(&dir, BIG);
    let (header, body) = out.split_once('\n').expect("a header line, then the body");
    assert!(header.starts_with("# squeez"), "{header}");
    let key = retrieve_key(header);

    let original = raw(BIG);
    let (raw_lines, body_lines): (Vec<&str>, Vec<&str>) = (original.lines().collect(), body.lines().collect());
    // shrink_start is 0.20: the body is about 80% of the original (within one line).
    assert!(
        (body.len() as f64 - 0.8 * original.len() as f64).abs() <= 100.0,
        "body {} bytes, original {} bytes",
        body.len(),
        original.len()
    );
    assert_eq!(&body_lines[..3], &raw_lines[..3], "the first 3 lines are kept");
    assert_eq!(&body_lines[body_lines.len() - 3..], &raw_lines[raw_lines.len() - 3..], "the last 3 lines are kept");
    assert!(body_lines.contains(&"error: disk full at step 150"), "the error line is kept");

    // The original comes back byte for byte.
    let back = Command::new(squeez_bin())
        .args(["retrieve", &key])
        .env("SQUEEZ_DIR", &dir)
        .output()
        .expect("squeez retrieve runs");
    assert_eq!(back.stdout, original.as_bytes(), "squeez retrieve returns the original");

    // Retrieved inside its window: the shared number decays (0.20 x 0.5).
    assert!((learned(&dir, "other") - 0.1).abs() < 1e-9, "decayed by auto_decay");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn three_more_commands_without_a_retrieve_raise_other_by_one_step() {
    let dir = dir_with("learn", "mode = auto\n");
    let _ = wrap(&dir, BIG);
    assert!((learned(&dir, "other") - 0.2).abs() < 1e-9, "the number starts at shrink_start");
    for _ in 0..3 {
        let _ = wrap(&dir, "echo next");
    }
    assert!((learned(&dir, "other") - 0.3).abs() < 1e-9, "raised by auto_step_up (0.1)");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_command_with_a_family_is_byte_identical_to_normal_mode() {
    let dir = dir_with("family", "mode = auto\n");
    // The key `ls` is pinned at P(ultra) 0: its calls draw Normal every time.
    std::fs::create_dir_all(dir.join("sessions")).unwrap();
    std::fs::write(dir.join("sessions").join("auto_mode.tsv"), "S\t0\nK\tls\t0\t0\t0\t1\n").unwrap();
    // Its parent holds only this directory, so the `..` line of the listing is stable.
    let parent = std::env::temp_dir().join(format!("squeez-auto-other-listing-{}", std::process::id()));
    let listed = parent.join("inner");
    std::fs::create_dir_all(&listed).unwrap();
    std::fs::write(listed.join("a.txt"), "one\n").unwrap();
    let cmd = format!("ls -la {}", listed.display());

    let auto = wrap(&dir, &cmd);
    let normal_dir = dir_with("family-normal", "mode = normal\n");
    assert_eq!(auto, wrap(&normal_dir, &cmd), "ls -la is the family path, as in normal mode");
    assert!(!auto.starts_with("# squeez"), "and unchanged: no header, the listing as it is: {auto}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&normal_dir);
    let _ = std::fs::remove_dir_all(&parent);
}

#[test]
fn normal_mode_is_lossless_and_ultra_mode_keeps_its_generic_cut_for_an_other_command() {
    let normal_dir = dir_with("modes-normal", "mode = normal\n");
    assert_eq!(wrap(&normal_dir, BIG), raw(BIG), "normal mode returns the output as it is");
    let ultra_dir = dir_with("modes-ultra", "mode = ultra\n");
    let ultra = wrap(&ultra_dir, BIG);
    assert!(ultra.contains("... +"), "ultra is the generic cut, not the shrink: {ultra}");
    let _ = std::fs::remove_dir_all(&normal_dir);
    let _ = std::fs::remove_dir_all(&ultra_dir);
}

#[test]
fn a_marker_chain_in_auto_mode_is_no_larger_than_normal_and_keeps_its_layouts() {
    // A chain is a compound, so it is "other". Its sections start from their Normal layout (the
    // `ls` family's), which already fits the share: the output is that layout, as in normal mode.
    let cmd = "echo '== rewrite'; ls -la src/rewrite; echo '== tests'; ls -la tests/it";
    let auto_dir = dir_with("chain-auto", "mode = auto\n");
    let normal_dir = dir_with("chain-normal", "mode = normal\n");
    let auto = wrap(&auto_dir, cmd);
    let normal = wrap(&normal_dir, cmd);
    assert!(auto.len() <= normal.len(), "auto {} bytes, normal {} bytes", auto.len(), normal.len());
    assert!(auto.contains("== rewrite") && auto.contains("== tests"), "the sections are kept");
    assert!(auto.contains("owner "), "the ls layout of the sections is kept: {auto}");
    let _ = std::fs::remove_dir_all(&auto_dir);
    let _ = std::fs::remove_dir_all(&normal_dir);
}
