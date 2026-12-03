use squeez::commands::compress_output;

fn tmp() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(0);
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!(
        "squeez_agent_co_{}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        n
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn agent_small_output_not_rewritten() {
    let dir = tmp();
    let cfg = squeez::config::Config { mode: squeez::config::Mode::Ultra, ..squeez::config::Config::default() };
    let json = r#"{"tool_name":"Agent","tool_result":{"content":"Done. Project explored."}}"#;
    assert_eq!(compress_output::run_with(json, "Agent", &dir, &cfg), 0);
    // Small output: no rewrite should occur (exits cleanly)
    let _ = std::fs::remove_dir_all(&dir);
}

