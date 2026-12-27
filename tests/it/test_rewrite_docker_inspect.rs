//! `docker inspect` and its network, volume, image and container forms (T-313, rewrite.md entry 32,
//! `docs/command-formats.md` section 2.4). The rows are `dockerinspect_*` in `tests/testcase.csv`:
//! real output of docker 28.0.1 on this machine. The container and the volume were made for the
//! test (a `debian:bookworm-slim` container with two labels, one with two spaces in its value and
//! one with a newline; a volume) and removed afterwards; their environments hold only the image's
//! PATH, and the captures were checked for secrets before they went into the repository.
//!
//! The undo (`restore`) is written here, apart from the family's code: Normal changes only the
//! indentation, one space per level instead of four, so the undo multiplies the leading spaces by
//! four. Trailing blanks are not kept (the shared clean step trims them), so lines are compared
//! with them removed.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, render_command, Family, Level};

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("docker inspect has a family")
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

/// The undo: each line's leading spaces multiplied by four (Normal used one space per level).
fn restore(normal: &[String]) -> Vec<String> {
    normal
        .iter()
        .map(|l| {
            let indent = l.len() - l.trim_start_matches(' ').len();
            format!("{}{}", " ".repeat(indent * 4), &l[indent..])
        })
        .collect()
}

/// The rows that are docker's JSON (the others keep their old path).
const JSON_ROWS: [&str; 5] = ["dockerinspect_sample", "dockerinspect_container", "dockerinspect_volume", "dockerinspect_image", "dockerinspect_empty"];

#[test]
fn normal_undoes_to_the_original_on_every_json_row_and_the_facts_hold() {
    for name in JSON_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        let normal = f.render(&c.command, &raw, Level::Normal).expect("docker's JSON renders in Normal");
        assert_eq!(trimmed(&restore(&normal)), trimmed(&raw), "{name}: the undo gives the original back");
        assert_normal_lossless(f, &c.command, &raw);
        assert_eq!(normal, lines_of(&c.normal), "{name}: the CSV cell is this Normal");
    }
}

#[test]
fn the_sample_is_the_entry_in_both_modes() {
    let c = row("dockerinspect_sample");
    let raw = lines_of(&c.original);
    let f = family(&c.command);
    let normal = f.render(&c.command, &raw, Level::Normal).unwrap();
    let ultra = f.render(&c.command, &raw, Level::Ultra).unwrap();
    assert_eq!(normal.iter().map(|l| l.len() + 1).sum::<usize>(), 900, "the entry's Normal");
    assert_eq!(ultra.iter().map(|l| l.len() + 1).sum::<usize>(), 756, "the entry's Ultra");
    assert_eq!(ultra[0], "array: 1 item", "the JSON family's Ultra");
    assert!(ultra[1].starts_with(r#"{"Name":"bridge","Id":"c2f0f26ece5a"#), "{}", &ultra[1][..60]);
    assert_eq!(normal[1], r#" {"#, "one space at the first level");
    assert_eq!(normal[4], r#"  "Created": "2026-12-01T09:13:12.263242523+07:00","#, "two spaces at the second");
}

#[test]
fn whitespace_inside_strings_is_never_touched() {
    // The container's labels: `two  spaces` (a double space) and `line1\nline2` (an escaped newline).
    let c = row("dockerinspect_container");
    let raw = lines_of(&c.original);
    let normal = family(&c.command).render(&c.command, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l.trim() == r#""note": "two  spaces""#), "the double space is kept");
    assert!(normal.iter().any(|l| l.trim().starts_with(r#""multi": "line1\nline2""#)), "the escaped newline is kept");
    let text = normal.join("\n");
    assert!(text.contains(r#""PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin""#), "the environment value is intact");
}

#[test]
fn ultra_is_the_json_family_for_jq_and_is_never_larger_than_normal() {
    for name in JSON_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family(&c.command);
        let jq = for_command("jq .").unwrap().render("jq .", &raw, Level::Ultra);
        let ultra = f.render(&c.command, &raw, Level::Ultra).unwrap();
        if let Some(jq) = jq {
            assert_eq!(ultra, jq, "{name}: the same Ultra as jq on the same text");
        }
        assert_never_larger(f, &c.command, &raw);
        assert_deterministic(f, &c.command, &raw);
    }
}

#[test]
fn output_that_is_not_docker_json_keeps_its_old_path() {
    for name in ["dockerinspect_format", "dockerinspect_error"] {
        let c = row(name);
        let raw = lines_of(&c.original);
        assert!(family(&c.command).render(&c.command, &raw, Level::Normal).is_none(), "{name}: not JSON");
        assert!(render_command(&c.command, &raw, Level::Normal).is_none(), "{name}: the command keeps its old path");
    }
}

#[test]
fn the_inspect_forms_route_and_podman_does_not() {
    for cmd in ["docker inspect c", "docker container inspect c", "docker network inspect bridge", "docker volume inspect v", "docker image inspect i"] {
        assert!(for_command(cmd).is_some(), "{cmd}");
    }
    assert!(for_command("podman inspect c").is_none(), "podman is not routed");
}
