//! `docker inspect`, `docker container inspect`, `docker network inspect`, `docker volume inspect`,
//! `docker image inspect` (rewrite.md entry 32, T-313, `docs/command-formats.md` section 2.4). The
//! output is JSON that docker indents by four spaces per level.
//!
//! Normal: one space per level, every other byte unchanged (the indentation is the only thing that
//! changes; a line whose indentation is not a multiple of four is not docker's layout). Ultra: the
//! JSON family's Ultra for `jq` on the same text (`json_data`, rendered as it is: routing only).
//!
//! Output that is not JSON (a `-f` template, an error, a `[]` followed by an error) is not this
//! layout: the command keeps its old path. Podman's `inspect` is not routed (docker only).

use super::{for_command, Facts, Level, Rewriter};
use crate::json_util;

pub struct DockerInspect;

/// The two renderings of one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub normal: Vec<String>,
    pub ultra: Vec<String>,
}

/// The text is one JSON document and nothing after it: its first bracket closes at its last
/// character (strings and their escapes are skipped). `parse_value` would read a `[]` followed by
/// an error line as the `[]`, and the error would be lost.
fn is_one_document(text: &str) -> bool {
    let t = text.trim();
    if !(t.starts_with('[') || t.starts_with('{')) {
        return false;
    }
    let (mut depth, mut in_str, mut escaped, mut done) = (0i32, false, false, false);
    for c in t.chars() {
        if done {
            return false;
        }
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth -= 1;
                done = depth == 0;
            }
            _ => {}
        }
    }
    done && !in_str
}

/// The output is one JSON document, nothing else.
fn is_json(lines: &[String]) -> bool {
    let text = lines.join("\n");
    is_one_document(&text) && json_util::parse_value(text.trim()).is_some()
}

/// One space per level: docker's four spaces of indentation, divided by four. A line whose
/// indentation is not a multiple of four is not docker's layout (`None`).
fn one_space_per_level(lines: &[String]) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|l| {
            let indent = l.len() - l.trim_start_matches(' ').len();
            (indent % 4 == 0).then(|| format!("{}{}", " ".repeat(indent / 4), &l[indent..]))
        })
        .collect()
}

impl Rewriter for DockerInspect {
    type Model = Document;

    fn name(&self) -> &'static str {
        "docker_inspect"
    }

    /// `docker inspect` and `docker <kind> inspect` (network, volume, image, container).
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd.split_whitespace().skip_while(|w| w.contains('=')).collect();
        match words.as_slice() {
            [p, "inspect", ..] => super::paths::is_program(p, "docker"),
            [p, "network" | "volume" | "image" | "container", "inspect", ..] => super::paths::is_program(p, "docker"),
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Document> {
        if !is_json(lines) {
            return None;
        }
        let normal = one_space_per_level(lines)?;
        // The JSON family's Ultra for jq, on the same text.
        let ultra = for_command("jq .")?.render("jq .", lines, Level::Ultra)?;
        Some(Document { normal, ultra })
    }

    fn normal(&self, d: &Document) -> Vec<String> {
        d.normal.clone()
    }

    fn ultra(&self, d: &Document) -> Vec<String> {
        d.ultra.clone()
    }

    /// The facts are the lines, in order, without their indentation: the only thing Normal changes
    /// is the indentation, so a document and its Normal form have the same facts.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        if !is_json(&cleaned) {
            return None;
        }
        Some(cleaned.iter().enumerate().map(|(i, l)| format!("{i}|{}", l.trim_start())).collect())
    }

    /// Output that is not docker's JSON keeps its old path.
    fn generic_fallback(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    const DOC: &str = "[\n    {\n        \"Name\": \"bridge\",\n        \"Labels\": {\n            \"note\": \"two  spaces\"\n        }\n    }\n]";

    #[test]
    fn normal_is_one_space_per_level_and_the_strings_are_untouched() {
        let d = parse_document(DOC);
        assert_eq!(d.normal, text_lines("[\n {\n  \"Name\": \"bridge\",\n  \"Labels\": {\n   \"note\": \"two  spaces\"\n  }\n }\n]"));
    }

    #[test]
    fn ultra_is_the_json_family_for_jq() {
        let d = parse_document(DOC);
        assert_eq!(d.ultra[0], "array: 1 item");
    }

    #[test]
    fn a_line_with_an_odd_indentation_or_text_that_is_not_json_is_not_this_layout() {
        assert!(DockerInspect.parse("docker inspect x", &text_lines("[\n   {}\n]")).is_none());
        assert!(DockerInspect.parse("docker inspect x", &text_lines("created")).is_none());
        assert!(DockerInspect.parse("docker inspect x", &text_lines("[]\nError: No such object: x")).is_none());
    }

    #[test]
    fn matches_the_inspect_forms_and_not_the_rest() {
        for cmd in ["docker inspect x", "docker network inspect bridge", "docker volume inspect v", "docker image inspect i", "docker container inspect c"] {
            assert!(DockerInspect.matches(cmd), "{cmd}");
        }
        assert!(!DockerInspect.matches("podman inspect x"), "podman is not routed");
        assert!(!DockerInspect.matches("docker ps"));
    }

    fn parse_document(text: &str) -> Document {
        DockerInspect.parse("docker inspect x", &text_lines(text)).expect("docker's JSON")
    }
}
