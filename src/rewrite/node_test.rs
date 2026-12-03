//! `node --test` with the TAP reporter, which node prints when its stdout is not a terminal
//! (rewrite.md entry 28, T-308). The stream: `TAP version 13`, then per test `# Subtest: name`,
//! the line `ok N - name` (or `not ok N - name`, a `# SKIP`/`# TODO` directive after the name), and
//! a YAML frame (`---` … `...`) with `duration_ms`, a suite's `type`, and a failure's fields
//! (`location`, `error`, `stack`, …). Suites nest their children, indented by two spaces each.
//! The footer counts (`# tests`, `# pass`, …) and the plan (`1..N`).
//!
//! Normal: one line per test (`ok N - name  DURms`, the suite's `type` folded in after it), the
//! YAML frame dropped (its `---` and `...` are template), the failure fields kept verbatim, a
//! `# Subtest:` line dropped when the next line repeats its name, every other line verbatim.
//! Ultra: `N tests | P pass | F fail | S skipped | T ms`, then per failing test
//! `FAIL <name>  <location>` and its error text on one line. The spec reporter (a terminal,
//! `--test-reporter=spec`) is not TAP: not this layout.

use super::columns::is_digits;
use super::paths::base_name;
use super::{Facts, Rewriter};

pub struct NodeTest;

/// One test or suite line with its frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// The indentation of the `ok` line (nested tests are indented).
    pub indent: String,
    pub ok: bool,
    pub number: String,
    pub name: String,
    /// `# SKIP` or `# TODO` after the name; empty for none.
    pub directive: String,
    /// The frame's `duration_ms`, as printed (`1.129141`).
    pub duration: Option<String>,
    /// The frame's `type: 'suite'`.
    pub suite: bool,
    /// The frame's other fields and their continuation lines, verbatim (indentation kept).
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A line kept verbatim: `TAP version 13`, a plan, the footer, a blank line.
    Other(String),
    /// `# Subtest: name`, verbatim.
    Subtest { line: String, name: String },
    Test(Test),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub items: Vec<Item>,
}

fn indent_len(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The test line `ok 1 - name # SKIP  0.09ms  type: 'suite'` (the Normal form) or the bare
/// `ok 1 - name` of TAP, without its frame. `trimmed` starts at `ok` or `not ok`.
fn test_header(indent: &str, trimmed: &str) -> Option<Test> {
    let (ok, rest) = match trimmed.strip_prefix("ok ") {
        Some(r) => (true, r),
        None => (false, trimmed.strip_prefix("not ok ")?),
    };
    let (number, rest) = rest.split_once(" - ")?;
    if !is_digits(number) {
        return None;
    }
    let mut parts = rest.split("  ");
    let name_part = parts.next()?;
    let (name, directive) = match name_part.split_once(" # ") {
        Some((n, d)) => (n.to_string(), format!("# {d}")),
        None => (name_part.to_string(), String::new()),
    };
    let mut duration = None;
    let mut suite = false;
    for part in parts {
        if part == "type: 'suite'" {
            suite = true;
        } else if let Some(d) = part.strip_suffix("ms").filter(|d| d.parse::<f64>().is_ok()) {
            duration = Some(d.to_string());
        } else {
            return None;
        }
    }
    Some(Test {
        indent: indent.to_string(),
        ok,
        number: number.to_string(),
        name,
        directive,
        duration,
        suite,
        fields: Vec::new(),
    })
}

/// The lines of a TAP stream, read into items. `None` when the stream is not TAP or its footer
/// does not agree with its test lines (fail closed).
pub fn parse_tap(lines: &[String]) -> Option<Model> {
    let mut items: Vec<Item> = Vec::new();
    // The index of the last test, and the indentation of its frame (two more than its own).
    let mut cur: Option<usize> = None;
    let mut frame: Option<usize> = None;
    for line in lines {
        let indent = indent_len(line);
        let trimmed = line.trim();
        let cur_indent = cur.and_then(|c| match &items[c] {
            Item::Test(t) => Some(t.indent.len()),
            _ => None,
        });
        if let (Some(c), Some(fi)) = (cur, frame) {
            // Inside a YAML frame of the last test.
            if trimmed == "..." && indent == fi {
                frame = None;
                continue;
            }
            if let Item::Test(t) = &mut items[c] {
                if trimmed.is_empty() || indent > fi {
                    t.fields.push(line.clone());
                } else if indent == fi {
                    let (key, value) = trimmed.split_once(": ").unwrap_or((trimmed, ""));
                    match key {
                        "duration_ms" => t.duration = Some(value.to_string()),
                        "type" if value == "'suite'" => t.suite = true,
                        _ => t.fields.push(line.clone()),
                    }
                }
            }
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("# Subtest: ") {
            items.push(Item::Subtest { line: line.clone(), name: name.to_string() });
            cur = None;
            continue;
        }
        if trimmed.starts_with("ok ") || trimmed.starts_with("not ok ") {
            if let Some(t) = test_header(&line[..indent], trimmed) {
                items.push(Item::Test(t));
                cur = Some(items.len() - 1);
                continue;
            }
        }
        if let (Some(c), Some(n)) = (cur, cur_indent) {
            if trimmed == "---" && indent == n + 2 {
                frame = Some(indent);
                continue;
            }
            // The Normal form: a test's fields follow its line, indented past it.
            if !trimmed.is_empty() && indent > n {
                if let Item::Test(t) = &mut items[c] {
                    t.fields.push(line.clone());
                }
                continue;
            }
        }
        items.push(Item::Other(line.clone()));
    }
    let model = Model { items };
    check(&model)?;
    Some(model)
}

/// A footer value: `# tests 5` gives `5`.
fn footer_value<'a>(items: &'a [Item], key: &str) -> Option<&'a str> {
    items.iter().find_map(|i| match i {
        Item::Other(l) => l.strip_prefix("# ").and_then(|r| r.strip_prefix(key)).and_then(|r| r.strip_prefix(' ')),
        _ => None,
    })
}

/// The footer must agree with the test lines: tests, failures, passes, skips.
fn check(m: &Model) -> Option<()> {
    let leaves: Vec<&Test> = m
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Test(t) if !t.suite => Some(t),
            _ => None,
        })
        .collect();
    let count = |want: &str| leaves.iter().filter(|t| t.directive.starts_with(want)).count();
    let passed = leaves.iter().filter(|t| t.ok && t.directive.is_empty()).count();
    let failed = leaves.iter().filter(|t| !t.ok).count();
    let want = |key: &str| footer_value(&m.items, key)?.parse::<usize>().ok();
    if want("tests")? != leaves.len()
        || want("pass")? != passed
        || want("fail")? != failed
        || want("skipped")? != count("# SKIP")
    {
        return None;
    }
    footer_value(&m.items, "duration_ms")?.parse::<f64>().ok()?;
    Some(())
}

/// The Normal form of a test line: `ok N - name # SKIP  DURms  type: 'suite'`.
fn normal_header(t: &Test) -> String {
    let mut head = format!("{}{} {} - {}", t.indent, if t.ok { "ok" } else { "not ok" }, t.number, t.name);
    if !t.directive.is_empty() {
        head.push(' ');
        head.push_str(&t.directive);
    }
    if let Some(d) = &t.duration {
        head.push_str(&format!("  {d}ms"));
    }
    if t.suite {
        head.push_str("  type: 'suite'");
    }
    head
}

pub fn normal_lines(m: &Model) -> Vec<String> {
    let mut out = Vec::new();
    for (i, item) in m.items.iter().enumerate() {
        match item {
            Item::Other(l) => out.push(l.clone()),
            Item::Subtest { line, name } => {
                // The next line repeats the name: the comment says nothing new, so it goes.
                let repeated = matches!(m.items.get(i + 1), Some(Item::Test(t)) if t.name == *name);
                if !repeated {
                    out.push(line.clone());
                }
            }
            Item::Test(t) => {
                out.push(normal_header(t));
                out.extend(t.fields.iter().cloned());
            }
        }
    }
    out
}

/// A failure field's value: `location: '/x/a.js:5:1'` gives `/x/a.js:5:1`.
fn field_value(t: &Test, key: &str) -> Option<String> {
    let prefix = format!("{}: ", key);
    let f = t.fields.iter().find(|l| l.trim().starts_with(&prefix))?;
    Some(f.trim()[prefix.len()..].trim_matches('\'').to_string())
}

/// The error text of a failure: the non-empty lines of its `error:` block, joined by a space.
fn error_text(t: &Test) -> Option<String> {
    let frame = t.indent.len() + 2;
    let mut in_error = false;
    let mut parts: Vec<&str> = Vec::new();
    for f in &t.fields {
        let trimmed = f.trim();
        if indent_len(f) == frame && !trimmed.is_empty() {
            in_error = trimmed.starts_with("error:");
        } else if in_error && !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub fn ultra_lines(m: &Model) -> Vec<String> {
    let value = |key: &str| footer_value(&m.items, key).unwrap_or("0");
    let ms: f64 = value("duration_ms").parse().unwrap_or(0.0);
    let mut out = vec![format!(
        "{} tests | {} pass | {} fail | {} skipped | {:.2} ms",
        value("tests"),
        value("pass"),
        value("fail"),
        value("skipped"),
        ms
    )];
    for item in &m.items {
        if let Item::Test(t) = item {
            if t.suite || t.ok {
                continue;
            }
            out.push(match field_value(t, "location") {
                Some(loc) => format!("FAIL {}  {loc}", t.name),
                None => format!("FAIL {}", t.name),
            });
            if let Some(err) = error_text(t) {
                out.push(format!("  {err}"));
            }
        }
    }
    out
}

/// The facts: each test's identity, duration, suite flag and fields; each other line. Blank lines
/// and `# Subtest:` lines are not facts (Normal drops the latter when their name repeats).
pub fn facts_of(m: &Model) -> Facts {
    let mut f = Facts::new();
    for item in &m.items {
        match item {
            Item::Other(l) if !l.trim().is_empty() => {
                f.insert(format!("line|{}", l.trim_end()));
            }
            Item::Other(_) | Item::Subtest { .. } => {}
            Item::Test(t) => {
                f.insert(format!(
                    "test|{}|{}|{}|{}|{}|{}|{}",
                    t.indent.len(),
                    t.ok,
                    t.number,
                    t.name,
                    t.directive,
                    t.duration.as_deref().unwrap_or(""),
                    t.suite
                ));
                for field in t.fields.iter().filter(|l| !l.trim().is_empty()) {
                    f.insert(format!("field|{}|{}", indent_len(field), field.trim()));
                }
            }
        }
    }
    f
}

impl Rewriter for NodeTest {
    type Model = Model;

    fn name(&self) -> &'static str {
        "node_test"
    }

    /// `node --test` (with or without its file arguments and reporter options).
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().skip_while(|w| w.contains('=')).collect();
        matches!(words.as_slice(), [p, rest @ ..] if base_name(p) == "node" && rest.contains(&"--test"))
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Model> {
        parse_tap(lines)
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        normal_lines(m)
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        ultra_lines(m)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        parse_tap(&cleaned).map(|m| facts_of(&m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    const TAP: &str = "TAP version 13
# Subtest: adds
ok 1 - adds
  ---
  duration_ms: 1.5
  ...
# Subtest: adds negatives
not ok 2 - adds negatives
  ---
  duration_ms: 1.25
  location: '/tmp/x/test/math.test.js:5:1'
  failureType: 'testCodeFailure'
  error: |-
    Expected values to be strictly equal:

    -5 !== -6

  code: 'ERR_ASSERTION'
  stack: |-
    TestContext.<anonymous> (/tmp/x/test/math.test.js:5:37)
  ...
# Subtest: parse
    # Subtest: parses a number
    ok 1 - parses a number
      ---
      duration_ms: 0.2
      ...
    1..1
ok 3 - parse
  ---
  duration_ms: 0.9
  type: 'suite'
  ...
1..3
# tests 3
# suites 1
# pass 2
# fail 1
# cancelled 0
# skipped 0
# todo 0
# duration_ms 4.5
";

    #[test]
    fn the_normal_form_drops_the_frame_and_folds_the_duration_and_the_suite_type() {
        let m = parse_tap(&text_lines(TAP)).expect("a TAP stream");
        let normal = normal_lines(&m);
        assert!(!normal.contains(&"# Subtest: adds".to_string()), "the next line repeats the name: dropped");
        assert!(normal.contains(&"# Subtest: parse".to_string()), "the next line is a child, not the name: kept");
        assert!(normal.contains(&"ok 1 - adds  1.5ms".to_string()));
        assert!(normal.contains(&"ok 3 - parse  0.9ms  type: 'suite'".to_string()));
        assert!(normal.contains(&"  location: '/tmp/x/test/math.test.js:5:1'".to_string()));
        assert!(!normal.iter().any(|l| l.trim() == "---" || l.trim() == "..."), "the frame is template");
        assert!(!normal.iter().any(|l| l.contains("# Subtest: adds negatives")), "repeated name: dropped");
    }

    #[test]
    fn the_normal_form_reads_back_to_the_same_facts() {
        let m = parse_tap(&text_lines(TAP)).unwrap();
        let back = parse_tap(&normal_lines(&m)).expect("the Normal text reads");
        assert_eq!(facts_of(&back), facts_of(&m));
    }

    #[test]
    fn ultra_is_the_counts_then_each_failure_with_its_location_and_error() {
        let m = parse_tap(&text_lines(TAP)).unwrap();
        assert_eq!(
            ultra_lines(&m),
            vec![
                "3 tests | 2 pass | 1 fail | 0 skipped | 4.50 ms".to_string(),
                "FAIL adds negatives  /tmp/x/test/math.test.js:5:1".to_string(),
                "  Expected values to be strictly equal: -5 !== -6".to_string(),
            ]
        );
    }

    #[test]
    fn a_footer_that_disagrees_with_the_test_lines_is_not_parsed() {
        assert!(parse_tap(&text_lines(&TAP.replace("# pass 2", "# pass 3"))).is_none());
    }

    #[test]
    fn the_spec_reporter_is_not_tap() {
        assert!(parse_tap(&text_lines("✔ adds (1.4ms)\n✖ adds negatives (1.1ms)\n")).is_none());
    }

    #[test]
    fn matches_node_test_commands() {
        assert!(NodeTest.matches("node --test"));
        assert!(NodeTest.matches("NODE_ENV=test node --test test/"));
        assert!(!NodeTest.matches("node server.js"));
    }
}

