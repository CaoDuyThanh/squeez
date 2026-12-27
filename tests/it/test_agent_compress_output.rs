use squeez::commands::compress_output;
use crate::common::tmp::tmp;

#[test]
fn agent_small_output_not_rewritten() {
    let dir = tmp("agent-compress-output");
    let cfg = squeez::config::Config { mode: squeez::config::Mode::Ultra, ..squeez::config::Config::default() };
    let json = r#"{"tool_name":"Agent","tool_result":{"content":"Done. Project explored."}}"#;
    assert_eq!(compress_output::run_with(json, "Agent", &dir, &cfg), 0);
    // Small output: no rewrite should occur (exits cleanly)
    let _ = std::fs::remove_dir_all(&dir);
}

