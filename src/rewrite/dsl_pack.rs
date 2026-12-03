//! Commands whose Ultra is a shipped DSL rule (`docs/command-formats.md` section 2.5,
//! section 4): `systemctl status`, `rsync` and `ping`. The rules live in
//! `assets/filters_builtin.ini` and run through `filter_dsl::apply`.
//!
//! Normal is the output with ANSI codes removed and nothing else: the DSL pack is
//! Ultra-only. Ultra is the rule's own result. A command with no shipped rule is
//! not this family (it keeps the generic renderer).

use crate::filter_dsl;
use super::paths::{base_name};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// The tools whose shipped DSL rule this family renders.
const TOOLS: [&str; 3] = ["systemctl", "rsync", "ping"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub cmd: String,
    pub lines: Vec<String>,
}

pub struct DslPack;

impl Rewriter for DslPack {
    type Model = Output;

    fn name(&self) -> &'static str {
        "dsl_pack"
    }

    fn matches(&self, cmd: &str) -> bool {
        let first = cmd
            .split_whitespace()
            .find(|w| !w.contains('=') && *w != "env" && *w != "time")
            .unwrap_or("");
        let base = base_name(first);
        TOOLS.contains(&base) && filter_dsl::find_for_command(cmd, true).is_some()
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Output> {
        filter_dsl::find_for_command(cmd, true)?;
        Some(Output { cmd: cmd.to_string(), lines: lines.to_vec() })
    }

    fn normal(&self, o: &Output) -> Vec<String> {
        o.lines.clone()
    }

    fn ultra(&self, o: &Output) -> Vec<String> {
        match filter_dsl::find_for_command(&o.cmd, true) {
            Some(def) => filter_dsl::apply(&def, o.lines.clone()),
            None => o.lines.clone(),
        }
    }

    /// Normal is the output itself: its facts are its lines.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        Some(cleaned.into_iter().map(|l| format!("line:{l}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    #[test]
    fn only_the_three_tools_with_a_shipped_rule_match() {
        assert!(DslPack.matches("systemctl status nginx"));
        assert!(DslPack.matches("rsync -av src/ dst/"));
        assert!(DslPack.matches("ping -c 3 127.0.0.1"));
        assert!(!DslPack.matches("systemctl restart nginx"), "the shipped rule is for status only");
        assert!(!DslPack.matches("helm list"));
        assert!(!DslPack.matches("ls -la"));
    }

    #[test]
    fn normal_is_the_output_and_ultra_is_the_rule() {
        let raw = v(&[
            "● nginx.service - A high performance web server",
            "     Loaded: loaded (/lib/systemd/system/nginx.service; enabled)",
            "     Active: active (running) since Mon 2026-08-10 09:14:02 UTC",
            "   Main PID: 1234 (nginx)",
        ]);
        assert_eq!(for_command("systemctl status nginx").unwrap().render("systemctl status nginx", &raw, Level::Normal).unwrap(), raw);
        let ultra = for_command("systemctl status nginx").unwrap().render("systemctl status nginx", &raw, Level::Ultra).unwrap();
        assert!(ultra.iter().any(|l| l.contains("Active:")), "{ultra:?}");
        assert!(!ultra.iter().any(|l| l.contains("Main PID")), "the rule drops the PID line: {ultra:?}");
    }
}
