//! `squeez init` no longer compresses instruction files at session start.
//!
//! Lives in its own integration-test binary because it changes the process
//! working directory; sharing a binary with tests that depend on the repo as
//! cwd would race.

use std::path::PathBuf;

fn tmp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "squeez_init_md_{}_{}",
        label,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A markdown file in the working directory (not git-tracked, compressible
/// prose) stays byte-identical after a session starts.
#[test]
fn init_leaves_markdown_fixture_byte_identical() {
    let base = tmp_dir("untouched");
    let sessions = base.join("sessions");
    let memory = base.join("memory");
    let work = base.join("work");
    for d in [&sessions, &memory, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let fixture = work.join("CLAUDE.md");
    let original = "# Notes\n\nThis is just really basically a simple paragraph that you should basically read carefully.\n";
    std::fs::write(&fixture, original).unwrap();

    let prev = std::env::current_dir().unwrap();
    std::env::set_current_dir(&work).unwrap();
    let cfg = squeez::config::Config::default();
    squeez::commands::init::run_with_dirs(&sessions, &memory, &cfg);
    std::env::set_current_dir(prev).unwrap();

    assert_eq!(std::fs::read_to_string(&fixture).unwrap(), original);
    let _ = std::fs::remove_dir_all(&base);
}
