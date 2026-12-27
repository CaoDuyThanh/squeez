//! `npm test` (and `yarn test`, `pnpm test`, `npm run test`, `npm t`, `bun run test`) and the
//! `node --test` family (T-308, rewrite.md entry 28, `docs/command-formats.md` section 2.3).
//! The rows are `npmtest_*` in `tests/testcase.csv`: real runs in throw-away projects (a jest
//! project, a `node --test` project, a vitest project, through npm, yarn and pnpm), except
//! `npmtest_npm_error_synthetic` (listed in `tests/testcase_synthetic.txt`).
//!
//! The undo (`restore_tap`) is written here, apart from the family's code. Normal gives each test
//! line its duration (`ok 1 - adds  1.189273ms`), folds a suite's `type` in after it, and drops
//! the YAML frame (`---`, `...`). The undo puts the frame back from the line: `---`, the
//! `duration_ms` (the number before `ms`), the `type`, the fields (kept verbatim), `...`. What it
//! cannot give back is a `# Subtest:` line whose next line repeats its name: Normal drops those,
//! so the expected original is the captured text without them. Trailing blanks are not kept (the
//! shared clean step trims every line), so the comparison is on trimmed lines.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, render_command, Family, Level};

const FAMILY: &str = "npm_test";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("npm test has a family")
}

fn row(name: &str) -> common::testcase::Case {
    load().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no row `{name}`"))
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

fn trimmed(lines: &[String]) -> Vec<String> {
    lines.iter().map(|l| l.trim_end().to_string()).collect()
}

fn indent_len(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// A TAP test line `ok N - name[ # SKIP]` with its Normal duration and suite folds, read from
/// either form: `(indent, ok word, number, name-with-directive, duration, suite)`.
struct TestLine {
    indent: usize,
    word: &'static str,
    number: String,
    head: String,
    duration: Option<String>,
    suite: bool,
}

fn test_line(line: &str) -> Option<TestLine> {
    let t = line.trim_start();
    let (word, rest) = match t.strip_prefix("ok ") {
        Some(r) => ("ok", r),
        None => ("not ok", t.strip_prefix("not ok ")?),
    };
    let (number, rest) = rest.split_once(" - ")?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut parts = rest.split("  ");
    let head = parts.next()?.to_string();
    let mut duration = None;
    let mut suite = false;
    for p in parts {
        if p == "type: 'suite'" {
            suite = true;
        } else {
            duration = Some(p.strip_suffix("ms")?.to_string());
        }
    }
    Some(TestLine { indent: indent_len(line), word, number: number.to_string(), head, duration, suite })
}

/// The name of a test line, without its `# SKIP` directive.
fn name_of(head: &str) -> &str {
    head.split_once(" # ").map_or(head, |(n, _)| n)
}

/// The undo of the Normal layout of a TAP stream (see the module doc).
fn restore_tap(normal: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < normal.len() {
        let Some(t) = test_line(&normal[i]) else {
            out.push(normal[i].clone());
            i += 1;
            continue;
        };
        let pad = " ".repeat(t.indent);
        out.push(format!("{pad}{} {} - {}", t.word, t.number, t.head));
        out.push(format!("{pad}  ---"));
        if let Some(d) = &t.duration {
            out.push(format!("{pad}  duration_ms: {d}"));
        }
        if t.suite {
            out.push(format!("{pad}  type: 'suite'"));
        }
        // The fields: the lines indented past the test line, up to the last non-blank one.
        let mut end = i;
        let mut j = i + 1;
        while j < normal.len() && (normal[j].trim().is_empty() || indent_len(&normal[j]) > t.indent) {
            if !normal[j].trim().is_empty() {
                end = j;
            }
            j += 1;
        }
        out.extend(normal[i + 1..=end].iter().cloned());
        out.push(format!("{pad}  ..."));
        i = end + 1;
    }
    out
}

/// The captured TAP text without the `# Subtest:` lines that Normal drops: those whose next line
/// is a test line of the same name.
fn expected_original(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, line) in raw.iter().enumerate() {
        if let Some(name) = line.trim_start().strip_prefix("# Subtest: ") {
            let next = raw.get(i + 1).and_then(|n| test_line(n));
            if next.is_some_and(|t| name_of(&t.head) == name) {
                continue;
            }
        }
        out.push(line.clone());
    }
    out
}

#[test]
fn every_npm_row_that_renders_keeps_its_facts_and_its_ultra_is_never_larger() {
    for c in load().into_iter().filter(|c| c.name.starts_with("npmtest_")) {
        let name = c.name.clone();
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        if f.render(&c.command, &raw, Level::Normal).is_none() {
            // Not this layout (an unknown runner, a spec reporter): the command keeps its old path.
            assert!(render_command(&c.command, &raw, Level::Normal).is_none(), "{name}: the old path");
            continue;
        }
        assert_normal_lossless(f, &c.command, &raw);
        assert_deterministic(f, &c.command, &raw);
        assert_never_larger(f, &c.command, &raw);
    }
}

#[test]
fn the_undo_of_normal_gives_the_tap_stream_back_apart_from_the_dropped_subtest_lines() {
    for name in ["npmtest_node_fail", "npmtest_node_pass"] {
        let c = row(name);
        let raw = lines_of(&c.original);
        let normal = family(&c.command).render(&c.command, &raw, Level::Normal).expect("a TAP run renders");
        assert_eq!(
            trimmed(&restore_tap(&normal)),
            trimmed(&expected_original(&raw)),
            "{name}: the undo gives the stream back (the dropped `# Subtest:` lines excepted)"
        );
    }
}

#[test]
fn the_node_undo_puts_the_yaml_frame_back_from_the_line() {
    // The duration of a test is the number before `ms` on its Normal line.
    let normal = lines_of("ok 1 - adds  1.189273ms\nnot ok 2 - adds negatives  1.103806ms\n  location: '/x/t.js:5:1'\n    stack: |-\n      at f\n# tests 2\n");
    let back = restore_tap(&normal);
    assert_eq!(
        back,
        lines_of("ok 1 - adds\n  ---\n  duration_ms: 1.189273\n  ...\nnot ok 2 - adds negatives\n  ---\n  duration_ms: 1.103806\n  location: '/x/t.js:5:1'\n    stack: |-\n      at f\n  ...\n# tests 2\n")
    );
}

#[test]
fn ultra_keeps_the_counts_the_failing_test_its_location_and_its_message() {
    let node = row("npmtest_node_fail");
    let raw = lines_of(&node.original);
    let ultra = family(&node.command).render(&node.command, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "> demo@1.0.0 test | node --test");
    assert_eq!(ultra[1], "5 tests | 3 pass | 1 fail | 1 skipped | 56.86 ms");
    assert!(ultra[2].starts_with("FAIL adds negatives  /tmp/njfix/test/math.test.js:6:1"), "{}", ultra[2]);
    assert_eq!(ultra[3], "  Expected values to be strictly equal: -5 !== -6");
    assert_eq!(ultra.len(), 4);

    let jest = row("npmtest_jest_fail");
    let raw = lines_of(&jest.original);
    let ultra = family(&jest.command).render(&jest.command, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "> demo@1.0.0 test | jest");
    assert!(ultra.iter().any(|l| l.contains("adds negatives") && l.starts_with("FAIL ")), "{ultra:?}");
    assert!(ultra.contains(&"  Expected: -6".to_string()));
}

#[test]
fn the_npm_error_tail_is_kept_in_normal_and_its_first_line_in_ultra() {
    let c = row("npmtest_npm_error_synthetic");
    let raw = lines_of(&c.original);
    let f = family(&c.command);
    let normal = f.render(&c.command, &raw, Level::Normal).unwrap();
    let ultra = f.render(&c.command, &raw, Level::Ultra).unwrap();
    assert_eq!(normal.last().unwrap(), "npm error A complete log of this run can be found in: /tmp/npmfix/npm-debug.log");
    assert_eq!(ultra.last().unwrap(), "npm error code 1");
    assert_eq!(ultra.iter().filter(|l| l.starts_with("npm error")).count(), 1);
}

#[test]
fn the_jest_run_golden_and_the_node_run_golden() {
    let jest = raw_case(FAMILY, "jest_fail");
    let f = family("npm test");
    let normal = f.render("npm test", &jest, Level::Normal).expect("parsable");
    let ultra = f.render("npm test", &jest, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "jest_fail", &normal, &ultra);
    assert_normal_lossless(f, "npm test", &jest);
    assert_never_larger(f, "npm test", &jest);

    let node = raw_case(FAMILY, "node_fail");
    let normal = f.render("npm test", &node, Level::Normal).expect("parsable");
    let ultra = f.render("npm test", &node, Level::Ultra).expect("parsable");
    assert_golden(FAMILY, "node_fail", &normal, &ultra);
    // The preamble passes through both ways; the TAP stream is undone.
    let tap = node.iter().position(|l| l.starts_with("TAP version")).expect("a TAP stream");
    let mut expected = node[..tap].to_vec();
    expected.extend(expected_original(&node[tap..]));
    assert_eq!(trimmed(&restore_tap(&normal)), trimmed(&expected), "the node golden undoes");
    assert_normal_lossless(f, "npm test", &node);
}

#[test]
fn both_spellings_and_the_yarn_and_pnpm_forms_route_to_the_family() {
    assert!(for_command("npm test").is_some());
    assert!(for_command("yarn test").is_some());
    assert!(for_command("pnpm test").is_some());
    assert!(for_command("npm run test -- --watch=false").is_some());
    assert!(for_command("NODE_ENV=test npm t").is_some());
    assert!(for_command("node --test").is_some());
}
