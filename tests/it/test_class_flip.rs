//! Token estimate of a shrunk code window (T-429). `sed -n '1,154p'` of a source file is an "other"
//! call in auto mode: the shrink cuts it, and the net-win gate must see the cut as smaller in tokens.
//! Before the fix the cut was classed on its own (Mixed → Dense) and counted about twice its input, so
//! the wrap shipped the original with no header. Each test runs `squeez wrap` against its own
//! SQUEEZ_DIR, through the child process only (the environment of this process is not changed).

use std::path::{Path, PathBuf};
use std::process::Command;

fn squeez_bin() -> &'static str {
    env!("CARGO_BIN_EXE_squeez")
}

/// A fresh SQUEEZ_DIR whose config.ini is `config` (after `enabled = true`).
fn dir_with(tag: &str, config: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("squeez-class-flip-{tag}-{}", std::process::id()));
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
fn raw(cmd: &str) -> Vec<u8> {
    Command::new("sh").arg("-c").arg(cmd).output().expect("sh runs").stdout
}

/// The `squeez_retrieve key="…"` of a header line.
fn retrieve_key(header: &str) -> String {
    let rest = header.split("key=\"").nth(1).expect("the header names a retrieve key");
    rest.split('"').next().unwrap().to_string()
}

#[test]
fn a_shrunk_code_window_is_wrapped_shorter_and_its_original_comes_back() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/code_class_flip.txt");
    let cmd = format!("sed -n '1,154p' {}", fixture.display());
    let original = raw(&cmd);
    let dir = dir_with("cut", "mode = auto\n");

    let out = wrap(&dir, &cmd);
    let (header, body) = out.split_once('\n').expect("a header line, then the body");
    assert!(header.starts_with("# squeez"), "the window is compressed, so it has a header: {header}");
    assert!(
        body.len() < original.len(),
        "the body {} bytes, the original {} bytes",
        body.len(),
        original.len()
    );
    let key = retrieve_key(header);

    let back = Command::new(squeez_bin())
        .args(["retrieve", &key])
        .env("SQUEEZ_DIR", &dir)
        .output()
        .expect("squeez retrieve runs");
    assert_eq!(back.stdout, original, "squeez retrieve returns the original byte for byte");
    let _ = std::fs::remove_dir_all(&dir);
}
