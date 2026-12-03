//! `npm test`, `npm run test`, `npm t`, `yarn test`, `pnpm test`, `bun run test` (rewrite.md
//! entry 28, T-308). The package manager prints the script it runs before the output: npm and
//! pnpm print a header `> name@version test` (pnpm adds the path) and then `> <script>`; yarn
//! prints `yarn run v1.x` (and maybe a warning) and then `$ <script>`. The output after that
//! goes to the family of the script's runner (`jest`, `vitest run`, `node --test`), as those
//! families read it. Normal keeps the preamble verbatim in front of the runner's Normal; Ultra
//! is `> name@version test | jest` (or `yarn run v1.x | jest`) and then the runner's Ultra.
//! A script with no runner family (`echo ok`, `mocha`) is not this layout: its command keeps
//! its old path (`generic_fallback` is off).

use super::paths::base_name;
use super::{for_command, Facts, Level, Rewriter};

pub struct NpmTest;

/// A parsed run: the preamble verbatim, the Ultra head, and the runner's two renderings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub preamble: Vec<String>,
    pub head: String,
    pub normal: Vec<String>,
    pub ultra: Vec<String>,
    /// npm's own error lines at the end of a failing run (`npm error ...`), verbatim: Normal keeps
    /// them, Ultra keeps the first.
    pub tail: Vec<String>,
}

/// `NODE_ENV=test`: an environment assignment before the program.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    })
}

/// The runner's command: the script without its leading environment assignments
/// (`NODE_ENV=test jest` is `jest`).
fn runner_of(script: &str) -> String {
    script.split_whitespace().skip_while(|w| is_assignment(w)).collect::<Vec<_>>().join(" ")
}

/// The preamble: where the output starts (after the script line and the blank line that follows
/// it), the script the package manager printed, and the head of the Ultra line.
fn preamble(lines: &[String]) -> Option<(usize, String, String)> {
    for s in 1..lines.len() {
        let line = &lines[s];
        // npm and pnpm: `> demo@1.0.0 test` then `> jest`.
        if let Some(script) = line.strip_prefix("> ").filter(|_| lines[s - 1].starts_with("> ") && lines[s - 1].contains('@')) {
            let header = lines[s - 1].split_whitespace().take(3).collect::<Vec<_>>().join(" ");
            let script = script.to_string();
            let mut end = s + 1;
            if lines.get(end).is_some_and(|l| l.trim().is_empty()) {
                end += 1;
            }
            return Some((end, script, header));
        }
        // yarn: `yarn run v1.22.22`, possibly a warning, then `$ jest`.
        if let Some(script) = line.strip_prefix("$ ") {
            if let Some(header) = lines[..s].iter().find(|l| l.starts_with("yarn run v")) {
                return Some((s + 1, script.to_string(), header.trim().to_string()));
            }
        }
    }
    None
}

/// The run of a command's output: its preamble and its runner's rendering. `None` when there is no
/// preamble, the script has no runner family, or the runner's output does not parse.
pub fn read_run(lines: &[String]) -> Option<Run> {
    let (end, script, header) = preamble(lines)?;
    let runner = runner_of(&script);
    let family = for_command(&runner)?;
    let body = &lines[end..];
    let split = body.iter().position(|l| l.starts_with("npm error") || l.starts_with("npm ERR!")).unwrap_or(body.len());
    let (body, tail) = body.split_at(split);
    let normal = family.render(&runner, body, Level::Normal)?;
    let ultra = family.render(&runner, body, Level::Ultra)?;
    Some(Run {
        preamble: lines[..end].to_vec(),
        head: format!("{header} | {script}"),
        normal,
        ultra,
        tail: tail.to_vec(),
    })
}

impl Rewriter for NpmTest {
    type Model = Run;

    fn name(&self) -> &'static str {
        "npm_test"
    }

    /// `npm test`, `npm t`, `npm run test`, `yarn test`, `pnpm test`, `bun run test`, with
    /// environment assignments and arguments after them.
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().filter(|w| !is_assignment(w)).collect();
        match words.as_slice() {
            [pm, "test", ..] => matches!(base_name(pm), "npm" | "yarn" | "pnpm"),
            [pm, "t", ..] => base_name(pm) == "npm",
            [pm, "run", "test", ..] => matches!(base_name(pm), "npm" | "bun"),
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Run> {
        read_run(lines)
    }

    fn normal(&self, m: &Run) -> Vec<String> {
        m.preamble.iter().chain(m.normal.iter()).chain(m.tail.iter()).cloned().collect()
    }

    fn ultra(&self, m: &Run) -> Vec<String> {
        std::iter::once(m.head.clone()).chain(m.ultra.iter().cloned()).chain(m.tail.first().cloned()).collect()
    }

    /// The runner's facts of the output after the preamble, and the preamble lines themselves.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let (end, script, _) = preamble(&cleaned)?;
        let split = cleaned[end..].iter().position(|l| l.starts_with("npm error") || l.starts_with("npm ERR!")).map_or(cleaned.len(), |k| end + k);
        let mut facts = for_command(&runner_of(&script))?.facts(&cleaned[end..split])?;
        facts.extend(cleaned[..end].iter().map(|l| format!("preamble|{l}")));
        facts.extend(cleaned[split..].iter().map(|l| format!("tail|{l}")));
        Some(facts)
    }

    /// An unknown runner's output is not this family's: the command keeps its old path.
    fn generic_fallback(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    const NPM: &str = "\n> demo@1.0.0 test\n> jest\n\nPASS __tests__/list.test.js\n\nTest Suites: 1 passed, 1 total\nTests:       2 passed, 2 total\nSnapshots:   0 total\nTime:        0.2 s\nRan all test suites.\n";

    #[test]
    fn the_runner_is_the_script_the_package_manager_printed() {
        let run = read_run(&text_lines(NPM)).expect("the jest family reads the body");
        assert_eq!(run.preamble, vec!["", "> demo@1.0.0 test", "> jest", ""]);
        assert_eq!(run.head, "> demo@1.0.0 test | jest");
        assert_eq!(NpmTest.normal(&run)[..4], run.preamble[..]);
    }

    #[test]
    fn an_environment_prefix_is_not_the_runner() {
        let text = NPM.replace("> jest", "> NODE_ENV=test jest");
        let run = read_run(&text_lines(&text)).expect("NODE_ENV=test jest runs jest");
        assert_eq!(run.head, "> demo@1.0.0 test | NODE_ENV=test jest");
    }

    #[test]
    fn yarn_prints_its_own_preamble() {
        let text = "yarn run v1.22.22\nwarning package.json: No license field\n$ jest\nPASS __tests__/list.test.js\n\nTest Suites: 1 passed, 1 total\nTests:       2 passed, 2 total\nSnapshots:   0 total\nTime:        0.2 s\nRan all test suites.\n";
        let run = read_run(&text_lines(text)).expect("yarn over jest");
        assert_eq!(run.head, "yarn run v1.22.22 | jest");
        assert_eq!(run.preamble.len(), 3);
    }

    #[test]
    fn a_script_with_no_runner_family_is_not_this_layout() {
        let text = "\n> demo@1.0.0 test\n> echo ok\n\nok\n";
        assert!(read_run(&text_lines(text)).is_none());
        assert!(!NpmTest.generic_fallback(), "the command keeps its old path");
    }

    #[test]
    fn the_matcher_covers_the_entry_commands_and_no_others() {
        for cmd in ["npm test", "npm run test -- --watch=false", "npm t", "yarn test", "pnpm test", "bun run test", "NODE_ENV=test npm test"] {
            assert!(NpmTest.matches(cmd), "{cmd}");
        }
        for cmd in ["npm install", "npm run build", "npx jest", "grep test log"] {
            assert!(!NpmTest.matches(cmd), "{cmd}");
        }
    }
}
