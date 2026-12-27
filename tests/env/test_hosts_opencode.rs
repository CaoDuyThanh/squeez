use crate::common;

use std::path::PathBuf;

use squeez::config::Config;
use squeez::hosts::{find, HostCaps, OpenCodeAdapter};
use squeez::hosts::HostAdapter;
use crate::common::tmp::tmp;

fn with_xdg<F: FnOnce(&PathBuf) -> R, R>(f: F) -> R {
    let home = tmp("opencode");
    std::env::set_var("XDG_CONFIG_HOME", &home);
    let r = f(&home);
    std::env::remove_var("XDG_CONFIG_HOME");
    r
}

#[test]
fn opencode_capabilities_full_parity() {
    let _env = common::env_lock();
    let a = find("opencode").expect("opencode adapter");
    let caps = a.capabilities();
    assert!(caps.contains(HostCaps::BASH_WRAP));
    assert!(caps.contains(HostCaps::SESSION_MEM));
    assert!(caps.contains(HostCaps::BUDGET_HARD));
}

/// #270: state lives outside the config tree OpenCode watches.
#[test]
fn opencode_data_dir_is_outside_the_watched_config_tree() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let state = home.join("state");
        std::env::set_var("XDG_STATE_HOME", &state);
        let d = OpenCodeAdapter.data_dir();
        std::env::remove_var("XDG_STATE_HOME");
        assert_eq!(d, state.join("squeez").join("opencode"));
        assert!(!d.starts_with(home.join("opencode")), "data_dir {:?} is in the config tree", d);
    });
}

#[test]
fn opencode_migrate_moves_the_legacy_store_out_of_the_config_tree() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let state = home.join("state");
        std::env::set_var("XDG_STATE_HOME", &state);
        let legacy = home.join("opencode").join("squeez");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("config.ini"), "persona = off\n").unwrap();
        OpenCodeAdapter.migrate_data_dir();
        let d = OpenCodeAdapter.data_dir();
        std::env::remove_var("XDG_STATE_HOME");
        assert!(!legacy.exists());
        assert_eq!(
            std::fs::read_to_string(d.join("config.ini")).unwrap(),
            "persona = off\n"
        );
    });
}

#[test]
fn opencode_install_drops_plugin_file() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let a = OpenCodeAdapter;
        a.install(&PathBuf::from("/usr/local/bin/squeez"))
            .expect("install should succeed");
        let plugin = home.join("opencode/plugins/squeez.js");
        assert!(plugin.exists(), "plugin file missing at {:?}", plugin);
        let body = std::fs::read_to_string(&plugin).unwrap();
        // The plugin must use the PluginModule shape (default export w/ `id`
        // + async `server` returning a handler map). See issue #69.
        assert!(body.contains("export default"));
        assert!(body.contains("id: \"squeez\""));
        assert!(body.contains("server: async"));
        assert!(body.contains("tool.execute.before"));
        assert!(body.contains("tool.execute.after"));
        assert!(body.contains("session.created"));
        // The bash-rewrite path MUST single-quote the command before
        // prepending `squeez wrap`, otherwise multi-line `python3 -c`,
        // `bash -c`, and quoted `git commit -m "..."` are split into
        // separate argv tokens by the host shell and break.
        assert!(
            body.contains("command.replace(/'/g"),
            "plugin must shell-quote the command before wrapping; \
             raw template-literal concat splits multi-line / quoted args"
        );
        // The plugin MUST NOT start a child process synchronously. Inside the
        // OpenCode server on Windows the first sync spawn of a hook invocation
        // fails with a false ETIMEDOUT, which silently drops the read/grep
        // budget (issue #245).
        for sync_spawn in ["execSync(", "execFileSync(", "spawnSync("] {
            assert!(
                !body.contains(sync_spawn),
                "plugin must not call {sync_spawn}; use async execFile"
            );
        }
    });
}

/// The wrapper the plugin builds depends on the platform and on OpenCode's
/// shell (issue #244), which only running the plugin shows. The cases live in
/// `tests/opencode_plugin.test.mjs`; they fake the platform, so every OS runs
/// all of them. Skipped when the machine has no `node`.
#[test]
fn opencode_plugin_wrapper_follows_the_shell() {
    let _env = common::env_lock();
    let node = std::process::Command::new("node")
        .args(["--test", "tests/opencode_plugin.test.mjs"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    let Ok(out) = node else {
        eprintln!("skipped: node is not on PATH");
        return;
    };
    assert!(
        out.status.success(),
        "node --test failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn opencode_inject_memory_writes_marker_block() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let a = OpenCodeAdapter;
        let cfg = Config::default();
        a.inject_memory(&cfg, &[]).expect("inject_memory should succeed");
        let agents = home.join("opencode/AGENTS.md");
        assert!(agents.exists(), "AGENTS.md not created");
        let body = std::fs::read_to_string(&agents).unwrap();
        assert!(body.contains("<!-- squeez:start -->"));
        assert!(body.contains("<!-- squeez:end -->"));
        assert!(body.contains("squeez — session context"));
    });
}

#[test]
fn opencode_inject_memory_is_idempotent() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let a = OpenCodeAdapter;
        let cfg = Config::default();
        a.inject_memory(&cfg, &[]).expect("first run");
        a.inject_memory(&cfg, &[]).expect("second run");
        let agents = home.join("opencode/AGENTS.md");
        let body = std::fs::read_to_string(&agents).unwrap();
        assert_eq!(
            body.matches("<!-- squeez:start -->").count(),
            1,
            "duplicate squeez block after idempotent re-run"
        );
    });
}

#[test]
fn opencode_inject_memory_preserves_existing_content() {
    let _env = common::env_lock();
    with_xdg(|home| {
        std::fs::create_dir_all(home.join("opencode")).unwrap();
        let agents_path = home.join("opencode/AGENTS.md");
        std::fs::write(&agents_path, "# My existing rules\nuse tabs\n").unwrap();
        let a = OpenCodeAdapter;
        let cfg = Config::default();
        a.inject_memory(&cfg, &[]).expect("inject");
        let body = std::fs::read_to_string(&agents_path).unwrap();
        assert!(body.contains("<!-- squeez:start -->"));
        assert!(body.contains("# My existing rules"));
        assert!(body.contains("use tabs"));
    });
}

#[test]
fn opencode_uninstall_strips_marker_block_and_removes_plugin() {
    let _env = common::env_lock();
    with_xdg(|home| {
        let a = OpenCodeAdapter;
        a.install(&PathBuf::from("/usr/local/bin/squeez")).unwrap();
        a.inject_memory(&Config::default(), &[]).unwrap();
        let plugin = home.join("opencode/plugins/squeez.js");
        let agents = home.join("opencode/AGENTS.md");
        assert!(plugin.exists());
        assert!(agents.exists());
        a.uninstall().unwrap();
        assert!(!plugin.exists(), "plugin should be removed");
        let body = std::fs::read_to_string(&agents).unwrap();
        assert!(!body.contains("<!-- squeez:start -->"));
    });
}
