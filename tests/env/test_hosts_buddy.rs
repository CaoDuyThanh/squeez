//! Vendored pato-buddy: materialization, hook registration, statusLine
//! protection, buddy=off stripping, uninstall.

use crate::common;

use std::path::Path;
use std::path::PathBuf;

use squeez::hosts::{buddy, ClaudeCodeAdapter, HostAdapter};
use crate::common::tmp::tmp;

fn with_home<F: FnOnce(&PathBuf) -> R, R>(f: F) -> R {
    let home = tmp("buddy");
    let prev_home = std::env::var("HOME").ok();
    let prev_userprofile = std::env::var("USERPROFILE").ok();
    std::env::set_var("HOME", &home);
    std::env::remove_var("USERPROFILE");
    std::env::remove_var("SQUEEZ_DIR");
    let r = f(&home);
    if let Some(h) = prev_home {
        std::env::set_var("HOME", h);
    } else {
        std::env::remove_var("HOME");
    }
    if let Some(u) = prev_userprofile {
        std::env::set_var("USERPROFILE", u);
    }
    r
}

fn python3_available() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn settings_str(home: &Path) -> String {
    std::fs::read_to_string(home.join(".claude/settings.json")).unwrap_or_default()
}

fn write_config(home: &Path, body: &str) {
    let dir = home.join(".claude/squeez");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.ini"), body).unwrap();
}

#[test]
fn materialize_writes_tree_version_and_exec_shims() {
    let _env = common::env_lock();
    with_home(|home| {
        let data = home.join(".claude/squeez");
        let root = buddy::materialize(&data).expect("materialize");
        for rel in [
            "lib/state.js",
            "lib/engine.js",
            "lib/art.js",
            "lib/squeez.js",
            "lib/i18n.js",
            "hooks/session-start.js",
            "hooks/post-tool-use.js",
            "hooks/stop.js",
            "statusline/statusline.js",
            "buddy-cli.js",
            "shims/session-start.sh",
            "shims/post-tool-use.sh",
            "shims/stop.sh",
            "shims/statusline.sh",
            "VERSION",
        ] {
            assert!(root.join(rel).exists(), "missing {rel}");
        }
        assert_eq!(
            std::fs::read_to_string(root.join("VERSION")).unwrap(),
            env!("CARGO_PKG_VERSION")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(root.join("shims/stop.sh"))
                .unwrap()
                .permissions()
                .mode();
            assert!(mode & 0o111 != 0, "shim not executable");
        }
        // Shims must exec their own target, not each other's.
        let shim = std::fs::read_to_string(root.join("shims/statusline.sh")).unwrap();
        assert!(shim.contains("statusline/statusline.js"));
        assert!(shim.contains("buddy[[:space:]]*=[[:space:]]*(false|off|0)"));
    });
}

#[test]
fn install_registers_buddy_hooks_and_statusline_when_absent() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let s = settings_str(home);
        assert!(s.contains("buddy/shims/session-start.sh"), "SessionStart shim");
        assert!(s.contains("buddy/shims/post-tool-use.sh"), "PostToolUse shim");
        assert!(s.contains("buddy/shims/stop.sh"), "Stop shim");
        assert!(s.contains("Edit|Write|Bash"), "buddy PostToolUse matcher");
        assert!(s.contains("\"Stop\""), "Stop event registered");
        assert!(s.contains("buddy/shims/statusline.sh"), "statusline claimed");
        // No HUD existed → nothing adopted.
        assert!(!home.join(".claude/squeez/buddy/hud-command").exists());
        // Materialized tree exists.
        assert!(home.join(".claude/squeez/buddy/lib/squeez.js").exists());
        // `/buddy` slash command installed.
        assert!(home.join(".claude/commands/buddy.md").exists());
    });
}

#[test]
fn install_adopts_existing_statusline_into_chain_and_restores_it() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        let dir = home.join(".claude");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"statusLine":{"type":"command","command":"claude-hud"}}"#,
        )
        .unwrap();
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let s = settings_str(home);
        // Adopted: chain shim owns statusLine, original stored for the shim.
        assert!(s.contains("buddy/shims/statusline.sh"), "chain not installed: {s}");
        assert!(!s.contains("claude-hud"), "original must move out of settings");
        let hud = std::fs::read_to_string(home.join(".claude/squeez/buddy/hud-command")).unwrap();
        assert_eq!(hud, "claude-hud");
        // Idempotent: second install must not overwrite hud-command with the chain.
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let hud = std::fs::read_to_string(home.join(".claude/squeez/buddy/hud-command")).unwrap();
        assert_eq!(hud, "claude-hud", "re-adoption corrupted hud-command");
        // buddy=off restores the original HUD verbatim.
        write_config(home, "buddy = false\n");
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let s = settings_str(home);
        assert!(s.contains("claude-hud"), "HUD not restored on buddy=off: {s}");
        assert!(!s.contains("/buddy/"), "chain left behind: {s}");
    });
}

#[test]
fn uninstall_restores_adopted_statusline() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        let dir = home.join(".claude");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"statusLine":{"type":"command","command":"claude-hud"}}"#,
        )
        .unwrap();
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        ClaudeCodeAdapter.uninstall().unwrap();
        let s = settings_str(home);
        assert!(s.contains("claude-hud"), "HUD not restored on uninstall: {s}");
        assert!(!s.contains("/buddy/"), "buddy chain left behind: {s}");
    });
}

#[test]
fn install_is_idempotent_and_core_hooks_survive_buddy_presence() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let s = settings_str(home);
        // One buddy entry per event, not two.
        assert_eq!(s.matches("buddy/shims/stop.sh").count(), 1, "Stop duplicated");
        assert_eq!(
            s.matches("buddy/shims/session-start.sh").count(),
            1,
            "SessionStart duplicated"
        );
        // has_squeez regression: core hooks must still be present alongside
        // buddy entries (buddy paths contain "squeez" but must not satisfy
        // the core idempotency check).
        assert_eq!(s.matches("session-start.sh").count(), 2, "core + buddy session-start");
        assert!(s.contains("hooks/posttooluse.sh"), "core posttooluse");
    });
}

#[test]
fn buddy_off_strips_entries_and_statusline() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        // Default install: buddy on.
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        assert!(settings_str(home).contains("buddy/shims/stop.sh"));
        // Disable and re-run setup.
        write_config(home, "buddy = false\n");
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let s = settings_str(home);
        assert!(!s.contains("/buddy/"), "buddy entries stripped: {s}");
        // Core hooks untouched.
        assert!(s.contains("hooks/posttooluse.sh"));
        // `/buddy` command removed with the toggle.
        assert!(!home.join(".claude/commands/buddy.md").exists());
    });
}

#[test]
fn buddy_command_follows_lang() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        let cmd = home.join(".claude/commands/buddy.md");
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let en = std::fs::read_to_string(&cmd).unwrap();
        assert!(en.contains("The user wants to interact"), "default is English: {en}");

        write_config(home, "lang = pt-BR\n");
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        let pt = std::fs::read_to_string(&cmd).unwrap();
        assert!(pt.contains("O usuário quer interagir"), "pt-BR template: {pt}");
    });
}

#[test]
fn uninstall_removes_buddy_registration() {
    let _env = common::env_lock();
    if !python3_available() {
        return;
    }
    with_home(|home| {
        ClaudeCodeAdapter.install(&home.join("bin/squeez")).unwrap();
        ClaudeCodeAdapter.uninstall().unwrap();
        let s = settings_str(home);
        assert!(!s.contains("/buddy/"), "buddy gone after uninstall: {s}");
        assert!(!s.contains("\"Stop\""), "Stop event cleaned");
        assert!(!home.join(".claude/commands/buddy.md").exists());
    });
}
