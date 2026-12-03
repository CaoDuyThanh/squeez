//! Gemini CLI adapter.
//!
//! Wiring per the Gemini CLI hook system introduced in v0.26.0:
//!   - Config file: `~/.gemini/settings.json`
//!   - Hooks namespace: `hooks.{SessionStart,BeforeTool,AfterTool}` — same
//!     array-of-matcher shape Claude Code uses
//!   - Memory file: `~/.gemini/GEMINI.md` (auto-loaded at session start)
//!
//! Capabilities ship as `BASH_WRAP | SESSION_MEM | BUDGET_SOFT`. The
//! `BeforeTool` docs mention a rewrite capability for tool_input, but the
//! stdout schema is not yet publicly documented, so this adapter treats
//! Read/Grep/Glob budget enforcement as soft (hint in GEMINI.md) until we
//! can empirically confirm the rewrite format. Upstream tracking:
//!   https://github.com/google-gemini/gemini-cli/issues/25629

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::memory::Summary;
use crate::session::home_dir;

use super::memory_file::{self, strip_squeez_block};
use super::{build_memory_block, settings_json, HostAdapter, HostCaps};

const SESSION_START_SCRIPT: &str = include_str!("../../hooks/gemini-session-start.sh");
const BEFORE_TOOL_SCRIPT: &str = include_str!("../../hooks/gemini-before-tool.sh");
const AFTER_TOOL_SCRIPT: &str = include_str!("../../hooks/gemini-after-tool.sh");
const HOOK_SCRIPTS: [(&str, &str); 3] = [
    ("gemini-session-start.sh", SESSION_START_SCRIPT),
    ("gemini-before-tool.sh", BEFORE_TOOL_SCRIPT),
    ("gemini-after-tool.sh", AFTER_TOOL_SCRIPT),
];

/// Events squeez registers under `settings["hooks"]` in the Gemini CLI.
const SQUEEZ_EVENTS: [&str; 3] = ["SessionStart", "BeforeTool", "AfterTool"];

/// Gemini nests its event map under `hooks`, labels each entry, and takes a
/// per-hook timeout.
///
/// Command must be `bash <path>`, not a bare script path — same Windows
/// failure mode as Codex (#209-class): Gemini spawns the command directly,
/// so a bare `.sh` path has no interpreter to run it there.
fn hook_specs(hooks_dir: &Path) -> Vec<settings_json::HookSpec> {
    let spec = |event: &'static str, script: &'static str, timeout_ms: u64| settings_json::HookSpec {
        event,
        matcher: Some(".*"),
        command: format!("bash {}", settings_json::shell_arg(&hooks_dir.join(script))),
        name: Some(format!("squeez-{}", event.to_lowercase())),
        timeout_ms: Some(timeout_ms),
        script,
    };
    vec![
        spec("SessionStart", "gemini-session-start.sh", 5000),
        spec("BeforeTool", "gemini-before-tool.sh", 5000),
        spec("AfterTool", "gemini-after-tool.sh", 3000),
    ]
}

pub struct GeminiCliAdapter;

impl GeminiCliAdapter {
    fn gemini_dir() -> PathBuf {
        PathBuf::from(format!("{}/.gemini", home_dir()))
    }
    fn hooks_dir() -> PathBuf {
        Self::gemini_dir().join("squeez").join("hooks")
    }
    fn settings_path() -> PathBuf {
        Self::gemini_dir().join("settings.json")
    }
    fn memory_path() -> PathBuf {
        Self::gemini_dir().join("GEMINI.md")
    }

    fn registration(&self) -> settings_json::HookRegistration {
        settings_json::HookRegistration {
            path: Self::settings_path(),
            root: settings_json::EventRoot::Nested,
            specs: hook_specs(&Self::hooks_dir()),
        }
    }

    fn write_hook_scripts(hooks_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(hooks_dir)?;
        for (name, body) in HOOK_SCRIPTS {
            let path = hooks_dir.join(name);
            std::fs::write(&path, body)?;
            // Make the hook scripts executable (Gemini invokes them as commands).
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let perms = std::fs::Permissions::from_mode(0o755);
                let _ = std::fs::set_permissions(&path, perms);
            }
        }
        Ok(())
    }

}

impl HostAdapter for GeminiCliAdapter {
    fn name(&self) -> &'static str {
        "gemini"
    }

    fn is_installed(&self) -> bool {
        Self::gemini_dir().exists()
    }

    fn data_dir(&self) -> PathBuf {
        Self::gemini_dir().join("squeez")
    }

    fn hook_scripts(&self) -> Vec<(&'static str, &'static str)> {
        HOOK_SCRIPTS.to_vec()
    }

    fn capabilities(&self) -> HostCaps {
        HostCaps::BASH_WRAP | HostCaps::SESSION_MEM | HostCaps::BUDGET_SOFT
    }

    fn install(&self, _bin_path: &Path) -> std::io::Result<()> {
        Self::write_hook_scripts(&Self::hooks_dir())?;
        settings_json::install_registration(&self.registration())
    }

    fn hook_registration(&self) -> Option<settings_json::HookRegistration> {
        Some(self.registration())
    }

    fn uninstall(&self) -> std::io::Result<()> {
        let hooks_dir = Self::hooks_dir();
        if hooks_dir.exists() {
            let _ = std::fs::remove_dir_all(&hooks_dir);
        }
        let settings = Self::settings_path();
        if settings.exists() {
            settings_json::unpatch_events(
                &settings,
                settings_json::EventRoot::Nested,
                &SQUEEZ_EVENTS,
            )?;
        }
        let memory = Self::memory_path();
        if memory.exists() {
            if let Ok(file) = memory_file::open(&memory) {
                let cleaned = strip_squeez_block(file.existing());
                let _ = file.commit(&cleaned);
            }
        }
        Ok(())
    }

    fn inject_memory(&self, cfg: &Config, summaries: &[Summary]) -> std::io::Result<()> {
        let path = Self::memory_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = memory_file::open(&path)?;
        let existing = file.existing().to_string();

        // Soft-budget hint (Gemini BUDGET_HARD is pending upstream rewrite schema docs).
        let tool_budget = format!(
            "\n## Tool-output budget (soft enforcement)\nWhen using read_file / grep-equivalent tools, cap output to ~{} lines unless the user explicitly asks for more.\n",
            cfg.read_max_lines
        );
        let block = build_memory_block(cfg, summaries, "GEMINI.md", &existing, &tool_budget);

        let cleaned = strip_squeez_block(&existing);
        let contents = format!("{}\n{}", block, cleaned.trim_start());
        file.commit(&contents)
    }
}
