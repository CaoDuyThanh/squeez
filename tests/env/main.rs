//! Integration tests that change the process environment or working directory,
//! or share a file with one that does. Every test takes `common::env_lock()`
//! first.

#[path = "../common/mod.rs"]
mod common;

mod test_hosts_buddy;
mod test_hosts_claude_code;
mod test_hosts_codex;
mod test_hosts_copilot;
mod test_hosts_gemini;
mod test_hosts_memory_golden;
mod test_hosts_opencode;
mod test_hosts_pi;
mod test_hosts_registry;
mod test_init_md_untouched;
mod test_mcp_server;
mod test_memory_file_warn;
mod test_retrieve_cli;
mod test_update_refresh_install;
