//! The one temp-dir helper for the tests (T-431). The unit tests reach it through `src/lib.rs`
//! (`crate::tmp`, `#[cfg(test)]`), the integration tests through `tests/common` (`common::tmp`).
//! Nothing else under `src` or `tests` makes a test directory of its own.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A new, empty directory under the temp dir, named after `tag` and unique to this call (the process
/// id and a counter), so tests that run in parallel, even in one process, never share one.
pub fn tmp(tag: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("squeez-test-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a test temp dir");
    dir
}

/// `tmp(tag)` with the `sessions` and `memory` directories a squeez data dir has.
pub fn squeez_dir(tag: &str) -> PathBuf {
    let dir = tmp(tag);
    std::fs::create_dir_all(dir.join("sessions")).expect("a sessions dir");
    std::fs::create_dir_all(dir.join("memory")).expect("a memory dir");
    dir
}

/// The `sessions` and `memory` directories of a new squeez data dir, as a pair.
pub fn sessions_and_memory(tag: &str) -> (PathBuf, PathBuf) {
    let dir = squeez_dir(tag);
    (dir.join("sessions"), dir.join("memory"))
}
