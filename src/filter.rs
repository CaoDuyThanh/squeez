use crate::commands::Handler;
use crate::commands::{
    build::BuildHandler, cloud::CloudHandler, data_tool::DataToolHandler,
    database::DatabaseHandler, docker::DockerHandler, fs::FsHandler, git::GitHandler, network::NetworkHandler, next_build::NextBuildHandler,
    package_mgr::PackageMgrHandler, playwright::PlaywrightHandler, runtime::RuntimeHandler,
    text_proc::TextProcHandler, wrangler::WranglerHandler,
};
use crate::config::Config;
use crate::strategies::normal::bytes;

pub fn compress(cmd: &str, lines: Vec<String>, config: &Config) -> Vec<String> {
    // A chain of echo markers is cut at its markers and each section is rendered for its own
    // command (T-316, `crate::chain`). The sections are kept only when they are no larger than the
    // whole output rendered as one command, in this mode: a per-section Ultra cut can be larger
    // than one cut of the whole (measured on the local transcripts), and when in doubt the output
    // stays as it was. Any other command, or output that does not split, is as before.
    let Some(chained) = crate::chain::compress_chain(cmd, &lines, config) else {
        return compress_whole_command(cmd, lines, config);
    };
    let whole = compress_whole_command(cmd, lines, config);
    if bytes(&chained) <= bytes(&whole) {
        chained
    } else {
        whole
    }
}

/// `cmd`'s output rendered as one command, as before chains were split (T-316): the whole output
/// under the command's own family, handler or generic renderer.
pub fn compress_whole_command(cmd: &str, lines: Vec<String>, config: &Config) -> Vec<String> {
    // Every result passes one guard (docs/command-formats.md section 1): never
    // empty for a non-blank input, never larger than the input. Ultra is kept
    // only when it is no larger than the Normal rendering of the same command.
    let normal = guard(render(cmd, &lines, config, crate::rewrite::Level::Normal), &lines);
    if config.mode != crate::config::Mode::Ultra {
        return normal;
    }
    let ultra = guard(render(cmd, &lines, config, crate::rewrite::Level::Ultra), &lines);
    if bytes(&ultra) <= bytes(&normal) {
        ultra
    } else {
        normal
    }
}

/// One rendering at `level`. A family renders when one matches. Otherwise Normal
/// is the lossless pass, and Ultra is the DSL pack, the legacy handler, or the
/// generic renderer (docs/command-formats.md section 4).
fn render(cmd: &str, lines: &[String], config: &Config, level: crate::rewrite::Level) -> Vec<String> {
    // The family is named by the program that produced the output, as `dispatch_name`
    // names it: `cd pkg && ps aux` is a `ps` listing. A compound has no family (T-336).
    if has_family(cmd) {
        if let Target::Segment(segment) = target(cmd) {
            if let Some(out) = crate::rewrite::render_command(skip_state_prefix(segment), lines, level) {
                return out;
            }
        }
    }
    if level == crate::rewrite::Level::Normal {
        // Normal mode is lossless: no handler, reporter or filter rule runs.
        return crate::strategies::normal::apply(lines.to_vec());
    }
    // E8: a user-declared filter-DSL rule (.squeez/filters.ini or
    // ~/.claude/squeez/filters.ini) for this exact command takes priority
    // over the built-in dispatch table -- that's the whole point of
    // letting a user hand-tune the long tail `discover` surfaces.
    if let Some(def) = crate::filter_dsl::find_for_command(cmd, config.builtin_filters) {
        return crate::filter_dsl::apply(&def, lines.to_vec());
    }
    match detect(cmd) {
        (Some(handler), _) => handler.compress(cmd, lines.to_vec(), config),
        // No handler: the generic renderer of docs/command-formats.md section 4.
        (None, _) => crate::rewrite::generic::render(lines, crate::rewrite::Level::Ultra),
    }
}

/// The guard every result passes: a non-blank input never gives a blank output,
/// and no output is larger than its input. The input is shipped when either fails.
pub(crate) fn guard(out: Vec<String>, raw: &[String]) -> Vec<String> {
    let has_text = raw.iter().any(|l| !l.trim().is_empty());
    let blank = out.iter().all(|l| l.trim().is_empty());
    if (has_text && blank) || bytes(&out) > bytes(raw) {
        return raw.to_vec();
    }
    out
}


/// The dispatch-table handler name for `cmd` (e.g. "git", "generic").
/// Exposed for `discover` (E8) to flag commands routed to the generic renderer as
/// candidates for a custom filter-DSL rule, without needing a downcast on
/// the trait object `detect` otherwise returns.
pub fn handler_name(cmd: &str) -> &'static str {
    detect(cmd).1
}

/// Whether `cmd`'s output has a layout family: its target segment (the program that produced it)
/// has one in the rewrite registry. A compound has none, and so does a segment with no family. Auto
/// mode's "other" category is the commands without one (T-427).
pub fn has_family(cmd: &str) -> bool {
    match target(cmd) {
        Target::Segment(segment) => crate::rewrite::for_command(skip_state_prefix(segment)).is_some(),
        Target::Compound => false,
    }
}

/// Whether `cmd` is in auto mode's "other" category (T-427): it has no layout family, and no
/// filter-DSL rule either. A command that a rule names is a supported command: its rule runs in
/// Ultra, so it keeps its own key and its coin flip.
pub fn is_other(cmd: &str, builtin_filters: bool) -> bool {
    !has_family(cmd) && crate::filter_dsl::find_for_command(cmd, builtin_filters).is_none()
}

/// Tools whose output entirely replaces that of everything upstream of them
/// in a pipeline, so they — not the first token — decide the handler.
/// Deliberately a closed set: `cargo build | tee log` still belongs to the
/// build handler, and only a tool that *transforms* the stream qualifies.
const PIPELINE_FINAL_SAFE: &[&str] = &[
    "grep", "rg", "awk", "sed", "jq", "yq", "sort", "uniq", "head", "tail", "wc", "cut",
];

/// What the output of a command is named for (T-336).
#[derive(Debug, PartialEq, Eq)]
enum Target<'a> {
    /// One statement produced the output. It is named by its last pipeline stage when that stage is in
    /// `PIPELINE_FINAL_SAFE` (`cargo build 2>&1 | grep error` emits grep matches, not a cargo build
    /// log), otherwise by the statement itself.
    Segment(&'a str),
    /// Two or more statements print, or the splitter does not handle the command (`||`, `&`, a
    /// subshell, a heredoc, a loop). Neither statement's family or handler may cut or parse the whole
    /// output: a line-dropping rule for one of them drops the other one's lines.
    Compound,
}

/// The target of `cmd`, from the statements of the shared splitter (`crate::chain::dispatch_statements`).
/// State statements (`cd`, `export`, `NAME=value`) print nothing, and the non-producers (`echo`,
/// `printf`, `true`, `:`, `exit`) print no program's output: none of them decides the program of the output.
fn target(cmd: &str) -> Target<'_> {
    let Some(statements) = crate::chain::dispatch_statements(cmd) else {
        return Target::Compound;
    };
    let live: Vec<&str> = statements
        .iter()
        .map(|(s, _)| s.trim())
        .filter(|s| !s.is_empty() && !is_state_statement(s))
        .collect();
    let producers: Vec<&str> = live
        .iter()
        .copied()
        .filter(|s| !matches!(extract_name(s).as_str(), "echo" | "printf" | "true" | ":" | "exit"))
        .collect();
    let statement = match producers.as_slice() {
        [one] => *one,
        [] => match live.last() {
            Some(s) => *s,
            None => return Target::Segment(cmd.trim()),
        },
        _ => return Target::Compound,
    };
    Target::Segment(pipeline_final(statement))
}

/// `statement`, or its last pipeline stage when that stage is in `PIPELINE_FINAL_SAFE`.
fn pipeline_final(statement: &str) -> &str {
    match crate::chain::last_pipe_stage(statement) {
        Some(last) if PIPELINE_FINAL_SAFE.contains(&extract_name(last).as_str()) => last,
        _ => statement,
    }
}

fn detect(cmd: &str) -> (Option<Box<dyn Handler>>, &'static str) {
    let cmd = match target(cmd) {
        Target::Segment(segment) => segment,
        Target::Compound => return (None, "generic"),
    };
    let name = extract_name(cmd);
    match name.as_str() {
        // Blame, cherry, rev-list and stash show: the status-style handler mangles their
        // lines (T-287), so they take the generic renderer in Ultra.
        "git" if crate::commands::git::generic_in_ultra(cmd) => (None, "generic"),
        "git" => (Some(Box::new(GitHandler)), "git"),
        "docker" | "docker-compose" | "podman" => (Some(Box::new(DockerHandler)), "docker"),
        "npm" | "pnpm" | "yarn" => (Some(Box::new(PackageMgrHandler)), "package_mgr"),
        // Test runners (jest, vitest, pytest, nextest, go test, cargo test) and the
        // typecheck/lint tools are rewriter families now (T-265, T-266): they never
        // reach this table. `bun test` is not covered by a family yet: generic.
        "bun" => {
            let rest = cmd.split_whitespace().skip(1);
            if rest.clone().any(|a| a == "test")
                || rest.clone().any(|a| a == "vitest" || a == "jest" || a == "playwright")
            {
                (None, "generic")
            } else {
                (Some(Box::new(PackageMgrHandler)), "package_mgr")
            }
        }
        "cargo" => (Some(Box::new(PackageMgrHandler)), "package_mgr"),
        "go" => (None, "generic"),
        "playwright" => (Some(Box::new(PlaywrightHandler)), "playwright"),
        "make" | "cmake" | "gradle" | "mvn" | "xcodebuild" => (Some(Box::new(BuildHandler)), "build"),
        "next" => {
            if cmd.contains("build") || cmd.contains("dev") || cmd.contains("start") {
                (Some(Box::new(NextBuildHandler)), "next_build")
            } else {
                (None, "generic")
            }
        }
        "vite" | "turbo" => {
            if cmd.contains("build") {
                (Some(Box::new(BuildHandler)), "build")
            } else {
                (None, "generic")
            }
        }
        "wrangler" => (Some(Box::new(WranglerHandler)), "wrangler"),
        "kubectl" | "gh" | "aws" | "gcloud" | "az" => (Some(Box::new(CloudHandler)), "cloud"),
        "psql" | "prisma" | "mysql" | "drizzle-kit" => (Some(Box::new(DatabaseHandler)), "database"),
        "curl" | "wget" | "http" => (Some(Box::new(NetworkHandler)), "network"),
        "node" | "python" | "python3" | "ruby" => (Some(Box::new(RuntimeHandler)), "runtime"),
        "find" | "ls" | "du" | "ps" | "env" | "lsof" | "netstat"
        | "cat" | "head" | "tail" | "less" | "more" | "bat"
        | "bfs" => (Some(Box::new(FsHandler)), "fs"),
        "ugrep" => (Some(Box::new(TextProcHandler)), "text_proc"),
        "monitor" => (None, "generic"),
        // JSON/YAML/IaC tools
        "jq" | "yq" | "helm" | "pulumi" => {
            (Some(Box::new(DataToolHandler)), "data_tool")
        }
        // Terraform and OpenTofu: plan and apply are a family; every other
        // subcommand is the generic renderer (T-272).
        "terraform" | "tofu" => (None, "generic"),
        // Text-processing tools: grep match output
        "grep" | "rg" | "awk" | "sed" => (Some(Box::new(TextProcHandler)), "text_proc"),
        _ => (None, "generic"),
    }
}

/// The dispatch name of `cmd`: the first real program token, with runner
/// wrappers, `VAR=value` prefixes and any leading path stripped.
///
/// Wrappers are peeled in a loop rather than one pass, because they stack in
/// practice (`sudo npx vitest`, `time pnpm exec tsc`). A wrapper carrying its
/// own flags (`sudo -u alice cmd`) is left alone deliberately: guessing which
/// flags take a value is how you end up dispatching on `alice`.
pub(crate) fn extract_name(cmd: &str) -> String {
    const WRAPPERS: &[&str] =
        &["npx ", "bunx ", "pnpm exec ", "yarn exec ", "sudo ", "time ", "command ", "nice ", "env "];
    let mut s = skip_state_prefix(cmd);
    loop {
        let before = s;
        // `VAR=value cmd …` — strip every leading assignment.
        while let Some(part) = s.split_whitespace().next() {
            if part.contains('=') && !part.starts_with('-') {
                s = s[part.len()..].trim_start();
            } else {
                break;
            }
        }
        for w in WRAPPERS {
            if let Some(rest) = s.strip_prefix(*w) {
                s = rest.trim_start();
                break;
            }
        }
        if s == before {
            break;
        }
    }
    // `(cd pkg && make)`: the closer is glued to the last word.
    let first = s
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches([')', '}', ';']);
    first.rsplit('/').next().unwrap_or(first).to_lowercase()
}

/// The name `cmd` is dispatched and accounted under: the program of the
/// segment that produced the output (see [`target`]).
///
/// A compound (T-336) is named `generic`: it is rendered by the generic renderer in Ultra and
/// losslessly in Normal, so no program of its statements is its name.
pub fn dispatch_name(cmd: &str) -> String {
    match target(cmd) {
        Target::Segment(segment) => extract_name(segment),
        Target::Compound => "generic".to_string(),
    }
}

/// Shell builtins that only set state for the command after them. Agents
/// start commands with these constantly (`cd pkg && cargo test`,
/// `export CI=1; npm test`), and none of them is what produced the output.
const STATE_BUILTINS: &[&str] =
    &["cd", "export", "set", "unset", "source", ".", "pushd", "popd", "alias"];

/// `cmd` without its leading state-setting segments and subshell openers:
/// `(cd pkg && cargo test)` starts, for naming purposes, at `cargo`. A command
/// that is nothing but such a segment (`cd pkg`) is returned trimmed.
fn skip_state_prefix(cmd: &str) -> &str {
    let open = |c: char| c == '(' || c == '{' || c.is_whitespace();
    let mut s = cmd.trim_start_matches(open).trim_end();
    loop {
        // A state statement is a builtin, or a statement made only of
        // `NAME=value` words (`S=/x/y && …`, `A=1; …`). Only a whole statement
        // is skipped: `A=1 cargo test && echo done` is still a cargo command,
        // and the assignment prefix is peeled by `extract_name`.
        let (statement, rest) = split_statement(s);
        match rest {
            Some(rest) if is_state_statement(statement) => s = rest.trim_start_matches(open),
            _ => return s,
        }
    }
}

/// A statement that only sets state for what follows it: a state builtin, or nothing but
/// `NAME=value` words. Shared by the prefix skip above and the chain splitter (`crate::chain`).
pub(crate) fn is_state_statement(statement: &str) -> bool {
    let words: Vec<&str> = statement.split_whitespace().collect();
    words.first().is_some_and(|w| STATE_BUILTINS.contains(w)) || words.iter().all(|w| is_assignment(w))
}

/// `cmd` split at its first `&&` or `;`: the statement, and what follows it.
fn split_statement(s: &str) -> (&str, Option<&str>) {
    let cut = ["&&", ";"]
        .iter()
        .filter_map(|sep| s.find(sep).map(|i| (i, sep.len())))
        .min_by_key(|(i, _)| *i);
    match cut {
        Some((i, len)) => (&s[..i], Some(&s[i + len..])),
        None => (s, None),
    }
}

/// A shell assignment word: an identifier, `=`, then the value.
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::{extract_name, handler_name, has_family, is_other, target, Target};

    #[test]
    fn a_command_with_a_filter_rule_is_not_other() {
        for cmd in ["rsync -a a b", "mypy src", "ping -c 3 x", "prettier --check ."] {
            assert!(!is_other(cmd, true), "{cmd} has a filter-DSL rule");
        }
        for cmd in ["sed -n 1,5p f", "ls | head -30", "python3 x.py", "a && b"] {
            assert!(is_other(cmd, true), "{cmd} is other");
        }
        assert!(!is_other("ls -la d", true), "a family command is not other");
    }

    #[test]
    fn commands_with_a_layout_family_are_not_other() {
        for cmd in ["ls -la d", "cat f", "head -5 f", "cd d && ls -la", "git status"] {
            assert!(has_family(cmd), "{cmd} has a family");
        }
    }

    #[test]
    fn commands_without_a_family_are_other() {
        for cmd in ["sed -n 1,5p f", "ls | head -30", "a && b", "python3 x.py", "unknown-tool --flag"] {
            assert!(!has_family(cmd), "{cmd} has no family");
        }
    }

    #[test]
    fn wrappers_peel_until_stable() {
        assert_eq!(extract_name("sudo npx vitest run"), "vitest");
        assert_eq!(extract_name("time pnpm exec tsc --noEmit"), "tsc");
        assert_eq!(extract_name("env NODE_ENV=test jest"), "jest");
        assert_eq!(extract_name("TF_LOG=debug terraform plan"), "terraform");
        assert_eq!(extract_name("/usr/local/bin/cargo test"), "cargo");
    }

    /// #285: `cd`, `export` and `VAR=1` are not programs — the handler table
    /// filled with them while the commands they prefixed went unaccounted.
    #[test]
    fn state_builtins_and_subshell_openers_are_skipped() {
        assert_eq!(extract_name("cd pkg && cargo test"), "cargo");
        assert_eq!(extract_name("export CI=1; npm test"), "npm");
        assert_eq!(extract_name("(cd pkg && make)"), "make");
        assert_eq!(extract_name("{ cd a; cd b; git status; }"), "git");
        assert_eq!(extract_name("X0=1 echo handler 0"), "echo");
        // Nothing but state: still named after what ran.
        assert_eq!(extract_name("cd pkg"), "cd");
        assert_eq!(extract_name("export CI=1"), "export");
        // `cargo test` is a rewriter family (T-265): the handler table is not consulted.
        assert!(crate::rewrite::for_command("cd pkg && cargo test").is_some());
    }

    /// T-257: a statement of only `NAME=value` words before the command is
    /// state, like `cd`. `[S=/tmp/…]` was the header name for this command.
    #[test]
    fn assignment_statements_before_the_command_are_skipped() {
        assert_eq!(extract_name("S=/x/y && CARGO_TARGET_DIR=$S/t cargo +stable test"), "cargo");
        assert_eq!(extract_name("A=1 B=2 cmd"), "cmd");
        assert_eq!(extract_name("A=1; cmd"), "cmd");
        assert_eq!(extract_name("cd d && A=1 cmd"), "cmd");
        assert_eq!(extract_name("(S=1 && make)"), "make");
        // Only a whole assignment statement is skipped: here the assignment
        // belongs to `cargo`, and `echo` runs after it.
        assert_eq!(extract_name("A=1 cargo test && echo done"), "cargo");
        // A word with `=` that is not a `NAME=value` assignment is a program.
        assert_eq!(extract_name("--x=1 && cmd"), "--x=1");
    }

    /// dispatch_name and handler_name both name the effective segment's program,
    /// so the header, the stats key and the handler table agree (T-257).
    #[test]
    fn dispatch_and_handler_agree_after_an_assignment_statement() {
        let cmd = "S=/x/y && CARGO_TARGET_DIR=$S/t cargo +stable test";
        assert_eq!(super::dispatch_name(cmd), "cargo");
        // `cargo test` is a rewriter family (T-265): the handler table is not consulted.
        assert!(crate::rewrite::for_command(cmd).is_some());
        assert_eq!(super::dispatch_name("A=1; cmd"), "cmd");
    }

    #[test]
    fn dispatch_name_follows_the_effective_segment() {
        assert_eq!(super::dispatch_name("cd pkg && cargo build 2>&1 | grep error"), "grep");
        assert_eq!(super::dispatch_name("cargo build | tee build.log"), "cargo");
    }

    #[test]
    fn wrapper_with_own_flags_is_left_alone() {
        // Documented limitation: we do not guess which wrapper flags take a
        // value, so this dispatches on the flag rather than mis-guessing.
        assert_eq!(extract_name("sudo -u alice vitest"), "-u");
    }

    #[test]
    fn env_prefixed_terraform_reaches_the_terraform_branch() {
        // Regression: data_tool re-derived the name itself and missed these.
        // Plan is a family (T-272), matched past the env prefix; any other
        // terraform subcommand is the generic renderer.
        assert!(crate::rewrite::for_command("TF_LOG=debug terraform plan").is_some());
        assert_eq!(handler_name("TF_LOG=debug terraform version"), "generic");
        assert_eq!(extract_name("npx terraform plan"), "terraform");
    }

    #[test]
    fn pipeline_dispatches_on_a_safe_final_stage() {
        assert_eq!(handler_name("cargo build 2>&1 | grep error"), "text_proc");
        assert_eq!(target("cargo build | grep error"), Target::Segment("grep error"));
    }

    #[test]
    fn pipeline_keeps_the_producer_when_the_tail_is_not_safe() {
        // `tee` does not transform the stream — the build handler still fits.
        assert_eq!(handler_name("cargo build | tee build.log"), "package_mgr");
        // An or-else chain is not a pipeline: which side ran is unknown here.
        let or_else = "cargo build || grep error build.log";
        assert_eq!(target(or_else), Target::Compound);
    }

    /// The config `filter_stdin` builds: the mode, with its caps scaled.
    fn scaled(mode: crate::config::Mode) -> crate::config::Config {
        let c = crate::config::Config { mode, ..Default::default() };
        let level = crate::context::intensity::for_mode(&c);
        crate::context::intensity::scale(&c, level)
    }

    fn numbered(n: usize) -> Vec<String> {
        let mut lines: Vec<String> = (1..n).map(|i| format!("vote line {i} ok")).collect();
        lines.push("next: run in the background: demo hold --event 1".to_string());
        lines
    }

    /// T-336: a pipeline followed by another command is not named for the pipeline's last stage, and
    /// two commands that both print are named for neither: the second command's output was cut as if
    /// the first command's rule had produced it.
    #[test]
    fn output_of_two_statements_gets_no_family_or_handler() {
        for cmd in [
            "demo vote 2>&1 | head -2; demo wait",
            "ls; demo wait",
            "x | head -2; y",
            "x | tail -1 && y",
            "demo vote\ndemo wait",
            "ls | grep x; demo wait",
        ] {
            assert_eq!(handler_name(cmd), "generic", "{cmd}");
            assert_eq!(super::dispatch_name(cmd), "generic", "{cmd}");
        }
    }

    #[test]
    fn the_last_line_of_a_compound_survives_ultra() {
        let out = super::compress("demo vote 2>&1 | head -2; demo wait", numbered(21), &scaled(crate::config::Mode::Ultra));
        assert_eq!(out.last().map(String::as_str), Some("next: run in the background: demo hold --event 1"));
    }

    #[test]
    fn a_compound_is_lossless_in_normal() {
        let out = super::compress("ls; demo wait", numbered(21), &scaled(crate::config::Mode::Normal));
        assert_eq!(out.len(), 21);
        assert_eq!(out.last().map(String::as_str), Some("next: run in the background: demo hold --event 1"));
    }

    /// A `|` inside quotes is text: `'a | head -2'` names the program before it, not `head`.
    #[test]
    fn a_quoted_pipe_is_not_a_pipeline() {
        assert_eq!(super::dispatch_name("demo show 'a | head -2'"), "demo");
        assert_eq!(handler_name("demo show 'a | head -2'"), "generic");
        assert_eq!(super::dispatch_name("demo show \"a | tail -1\""), "demo");
    }

    /// T-336 review: `|| X` where X prints nothing of its own (`true`, `:`, `exit`, `echo`, `printf`),
    /// and a trailing comment, leave one output producer: the command keeps its program.
    #[test]
    fn a_non_producer_after_or_else_or_a_comment_keeps_the_program() {
        for (cmd, name) in [
            ("git status || true", "git"),
            ("git status || echo failed", "git"),
            ("git log -n 20 || exit 0", "git"),
            ("cargo test 2>&1 || echo failed", "cargo"),
            ("git status  # tree", "git"),
            ("git status # tree\ngit status -s", "generic"),
            ("echo 'a # b'; git status", "git"),
            ("cargo test a#b", "cargo"),
        ] {
            assert_eq!(super::dispatch_name(cmd), name, "{cmd}");
        }
    }

    /// A real command after `||` is a second producer: a compound.
    #[test]
    fn a_real_command_after_or_else_is_a_compound() {
        for cmd in ["cargo test || cargo build", "git status || git log"] {
            assert_eq!(super::dispatch_name(cmd), "generic", "{cmd}");
        }
    }

    /// The shapes that must not change: a state statement or a literal `echo` before or after the
    /// one command that prints, and a single pipeline.
    #[test]
    fn one_output_producer_keeps_its_program() {
        for (cmd, name) in [
            ("cd pkg && cargo test", "cargo"),
            ("S=/x && cargo test", "cargo"),
            ("cargo build 2>&1 | grep error", "grep"),
            ("cd pkg && cargo build 2>&1 | grep error", "grep"),
            ("cargo test; echo done", "cargo"),
            ("cargo build | tee build.log", "cargo"),
            ("echo start; cargo test", "cargo"),
        ] {
            assert_eq!(super::dispatch_name(cmd), name, "{cmd}");
        }
    }
}
