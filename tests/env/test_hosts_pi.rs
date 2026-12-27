use crate::common;

use std::path::PathBuf;

use squeez::config::Config;
use squeez::hosts::{find, PiAdapter, HostAdapter, HostCaps};
use crate::common::tmp::tmp;

fn with_home<F: FnOnce(&PathBuf) -> R, R>(f: F) -> R {
    let home = tmp("pi");
    let prev_home = std::env::var("HOME").ok();
    let prev_userprofile = std::env::var("USERPROFILE").ok();
    std::env::set_var("HOME", &home);
    std::env::remove_var("USERPROFILE");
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

#[test]
fn pi_capabilities_bash_wrap_session_mem_budget_hard() {
    let _env = common::env_lock();
    let a = find("pi").expect("pi adapter");
    let caps = a.capabilities();
    assert!(caps.contains(HostCaps::BASH_WRAP));
    assert!(caps.contains(HostCaps::SESSION_MEM));
    assert!(caps.contains(HostCaps::BUDGET_HARD));
    assert!(!caps.contains(HostCaps::BUDGET_SOFT));
}

#[test]
fn pi_data_dir_under_home_pi_agent_squeez() {
    let _env = common::env_lock();
    with_home(|home| {
        let a = PiAdapter;
        assert_eq!(a.data_dir(), home.join(".pi/agent/squeez"));
    });
}

#[test]
fn pi_is_installed_when_pi_agent_dir_exists() {
    let _env = common::env_lock();
    with_home(|home| {
        let a = PiAdapter;
        assert!(!a.is_installed(), "should not detect Pi before dir exists");
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        assert!(a.is_installed(), "should detect Pi after dir created");
    });
}

#[test]
fn pi_install_writes_extension_and_skill() {
    let _env = common::env_lock();
    with_home(|home| {
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let a = PiAdapter;
        a.install(&PathBuf::from("/usr/local/bin/squeez"))
            .expect("install");
        let ext = home.join(".pi/agent/extensions/squeez/index.ts");
        assert!(ext.exists(), "extension not written");
        let body = std::fs::read_to_string(&ext).unwrap();
        assert!(body.contains("squeez wrap"), "extension missing wrap logic");
        assert!(body.contains("tool_result"), "extension missing tool_result handler");
        let skill = home.join(".pi/agent/skills/squeez/SKILL.md");
        assert!(skill.exists(), "SKILL.md not written");
        let skill_body = std::fs::read_to_string(&skill).unwrap();
        assert!(skill_body.contains("name: squeez"));
    });
}

#[test]
fn pi_install_is_idempotent() {
    let _env = common::env_lock();
    with_home(|home| {
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let a = PiAdapter;
        a.install(&PathBuf::from("/usr/local/bin/squeez")).unwrap();
        a.install(&PathBuf::from("/usr/local/bin/squeez")).unwrap();
        let ext = home.join(".pi/agent/extensions/squeez/index.ts");
        assert!(ext.exists());
    });
}

#[test]
fn pi_uninstall_removes_extension_and_skill() {
    let _env = common::env_lock();
    with_home(|home| {
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let a = PiAdapter;
        a.install(&PathBuf::from("/usr/local/bin/squeez")).unwrap();
        a.inject_memory(&Config::default(), &[]).unwrap();
        a.uninstall().unwrap();
        assert!(!home.join(".pi/agent/extensions/squeez").exists());
        assert!(!home.join(".pi/agent/skills/squeez").exists());
    });
}

#[test]
fn pi_inject_memory_writes_marker_block() {
    let _env = common::env_lock();
    with_home(|home| {
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let a = PiAdapter;
        a.inject_memory(&Config::default(), &[]).expect("inject");
        let skill = home.join(".pi/agent/skills/squeez/SKILL.md");
        assert!(skill.exists(), "SKILL.md not created");
        let body = std::fs::read_to_string(&skill).unwrap();
        assert!(body.contains("<!-- squeez:start -->"));
        assert!(body.contains("<!-- squeez:end -->"));
        assert!(body.contains("name: squeez"), "frontmatter missing");
    });
}

#[test]
fn pi_inject_memory_is_idempotent() {
    let _env = common::env_lock();
    with_home(|home| {
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let a = PiAdapter;
        a.inject_memory(&Config::default(), &[]).unwrap();
        a.inject_memory(&Config::default(), &[]).unwrap();
        let body = std::fs::read_to_string(
            home.join(".pi/agent/skills/squeez/SKILL.md"),
        )
        .unwrap();
        assert_eq!(
            body.matches("<!-- squeez:start -->").count(),
            1,
            "duplicate squeez block after re-run"
        );
    });
}

#[test]
fn pi_inject_memory_preserves_frontmatter() {
    let _env = common::env_lock();
    with_home(|home| {
        let skill_dir = home.join(".pi/agent/skills/squeez");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: squeez\ndescription: custom\n---\nuser content\n",
        )
        .unwrap();
        let a = PiAdapter;
        a.inject_memory(&Config::default(), &[]).unwrap();
        let body = std::fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
        assert!(body.contains("name: squeez"), "frontmatter not preserved");
        assert!(body.contains("description: custom"), "frontmatter not preserved");
        assert!(body.contains("<!-- squeez:start -->"));
        assert!(body.contains("user content"), "user content dropped");
    });
}
