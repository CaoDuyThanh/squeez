//! Formatting environment for wrapped commands.
//!
//! `squeez wrap` never changes the command string it runs: no flag is appended
//! and nothing is rewritten, in Normal or Ultra. The only things that reach the
//! child process are environment variables that every well-behaved CLI already
//! supports disabling (`LC_ALL`, `GIT_PAGER`, `NO_COLOR`, `FORCE_COLOR`), and the
//! `AI_AGENT` convention. These change formatting, never what a command does.
//!
//! The `flag_force` config key is still parsed (tolerant parser). `off` removes
//! the environment; `env` and `full` both set it, because argument injection
//! (`full`) was removed.

/// Env vars always safe to set: disable locale/pager/color quirks without
/// changing what the command does.
pub const ENV_VARS: &[(&str, &str)] = &[
    ("LC_ALL", "C"),
    ("GIT_PAGER", "cat"),
    ("NO_COLOR", "1"),
    ("FORCE_COLOR", "0"),
];

/// The `AI_AGENT` value to give a wrapped command, or `None` to leave the
/// environment alone. `AI_AGENT` / `AGENT` is the emerging convention a CLI
/// reads to pick agent-friendly output (compact tables, no prompts, no
/// progress bars): the agents.md `AGENT` proposal, agenthint, DuckDB's CLI
/// agent mode. An existing value is
/// never overridden; otherwise the host's own signal is forwarded, and a
/// wrapped command is by definition run for an agent.
pub fn agent_signal(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    if get("AI_AGENT").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let agent = get("AGENT").filter(|v| !v.is_empty());
    Some(agent.unwrap_or_else(|| {
        if get("CLAUDECODE").is_some() { "claude-code" } else { "squeez" }.to_string()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_signal_never_overrides_and_forwards_the_host() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        assert_eq!(agent_signal(env(&[("AI_AGENT", "goose")])), None);
        assert_eq!(agent_signal(env(&[("AGENT", "amp")])).as_deref(), Some("amp"));
        assert_eq!(agent_signal(env(&[("CLAUDECODE", "1")])).as_deref(), Some("claude-code"));
        assert_eq!(agent_signal(env(&[])).as_deref(), Some("squeez"));
    }
}
