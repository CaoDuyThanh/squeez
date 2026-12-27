//! `docker ps` and `docker images` (`docs/command-formats.md` section 2.4).
//!
//! Captures: `docker_ps` and `docker_images` are real `docker` output from this
//! machine (the daemon answered; the containers are the ones running here).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "docker_table";
const CASES: &[(&str, &str)] = &[("docker_ps", "docker ps"), ("docker_images", "docker images")];

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("docker ps and images have a family")
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let f = family(cmd);
        let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, cmd, &raw);
        assert_deterministic(f, cmd, &raw);
        assert_never_larger(f, cmd, &raw);
    }
}

#[test]
fn ultra_counts_the_rows_and_lists_each_one() {
    let raw = raw_case(FAMILY, "docker_ps");
    let ultra = family("docker ps").render("docker ps", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], format!("{} running", raw.len() - 1));
    assert!(!ultra.iter().any(|l| l.starts_with('+')), "under the cap of 20: no `+N more`");
    for row in &raw[1..] {
        let name = row.split_whitespace().last().unwrap();
        assert!(ultra[1..].iter().any(|l| l.starts_with(&format!("{name} "))), "{name} is listed: {ultra:?}");
    }
}

#[test]
fn ultra_for_images_is_the_count_then_repository_and_size() {
    let raw = raw_case(FAMILY, "docker_images");
    let ultra = family("docker images").render("docker images", &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], format!("{} images", raw.len() - 1));
    assert_eq!(ultra.len(), raw.len(), "one line per image, no more");
}

#[test]
fn garbage_is_not_a_table() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(family("docker ps").render("docker ps", &garbage, Level::Normal).is_none());
}

/// A `docker ps` row that ends before its NAMES column is not a real output (docker
/// prints every column), so the table is not understood and it passes through verbatim.
/// Replaces the row dockertab_fewer_cells (T-299).
#[test]
fn a_short_row_keeps_the_table_raw() {
    let lines: Vec<String> = [
        "CONTAINER ID   IMAGE                   COMMAND                  CREATED         STATUS                 PORTS     NAMES",
        "413a263cce6d   drtasks-server:latest   \"drtasks-server\"        8 days ago      Up 6 hours (healthy)",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(squeez::rewrite::render_command("docker ps", &lines, squeez::rewrite::Level::Normal).unwrap_or_else(|| lines.clone()), lines);
    assert_eq!(squeez::rewrite::render_command("docker ps", &lines, squeez::rewrite::Level::Ultra).unwrap_or_else(|| lines.clone()), lines);
}

// ── T-300 #1 and #2: the Ultra cuts cells by character position (as Normal does), and the
// count of a `docker ps -a` names the running containers and the others by their state. ─────

#[test]
fn ultra_cells_are_the_normal_cells_on_a_row_with_wide_characters() {
    use squeez::rewrite::docker_table::DockerTable;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_ellipsis_unicode").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family(&case.command).render(&case.command, &raw, Level::Normal).expect("parsable");
    let model = Rewriter::parse(&DockerTable, &case.command, &raw).expect("parsable");
    let ultra = Rewriter::ultra(&DockerTable, &model);
    for (n, u) in normal[1..].iter().zip(&ultra[1..]) {
        // The Normal row: ID, IMAGE, COMMAND, CREATED, STATUS, PORTS, NAMES (one TAB apart).
        let cells: Vec<&str> = n.split('\t').collect();
        let want = [cells[6], cells[1], cells[4], cells[5]].iter().filter(|c| !c.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        assert_eq!(u, &want, "the Ultra row is cut by characters, as Normal is: {ultra:?}");
    }
}

#[test]
fn a_docker_ps_all_count_names_the_running_and_the_other_states() {
    use squeez::rewrite::docker_table::DockerTable;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_ps_a").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&DockerTable, &case.command, &raw).expect("parsable");
    let ultra = Rewriter::ultra(&DockerTable, &model);
    let running = raw[1..].iter().filter(|l| l.contains(" Up ")).count();
    let other = raw.len() - 1 - running;
    assert!(other >= 1, "the row has a container that is not running");
    assert_eq!(ultra[0], format!("{running} running, {other} exited"), "{ultra:?}");
}

/// T-300 #1: docker aligns its columns by display width (a CJK character takes two columns),
/// so the Ultra cuts `t299-unicode`'s row where its Created and Status cells begin.
#[test]
fn ultra_cuts_a_row_with_cjk_text_by_display_width() {
    use squeez::rewrite::docker_table::DockerTable;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_ps_no_trunc").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&DockerTable, &case.command, &raw).expect("parsable");
    let ultra = Rewriter::ultra(&DockerTable, &model);
    assert_eq!(ultra[0], "5 running", "{ultra:?}");
    assert!(ultra.iter().any(|l| l.starts_with("t299-unicode debian:bookworm-slim ") && l.ends_with(" Up 9 seconds")), "{ultra:?}");
}

// ── T-300 #3: `docker volume ls` is a docker table: the named volumes are always listed, the
// anonymous (64-hex) ones are counted, and Normal is the TAB layout. ─────────────────────────

#[test]
fn docker_volume_ls_lists_every_named_volume_and_counts_the_anonymous_ones() {
    use squeez::rewrite::docker_table::DockerTable;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_volume_ls").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&DockerTable, &case.command, &raw).expect("parsable");
    let ultra = Rewriter::ultra(&DockerTable, &model);
    let named: Vec<&String> = raw[1..].iter().filter(|l| !is_anonymous(l)).collect();
    let anonymous = raw.len() - 1 - named.len();
    assert_eq!(ultra[0], format!("{} volumes", raw.len() - 1), "{ultra:?}");
    assert!(ultra.iter().any(|l| l == "local penpot_penpot_postgres_v15"), "the named volume is listed: {ultra:?}");
    assert!(ultra.iter().any(|l| l.ends_with(&format!("+{anonymous} anonymous volumes"))), "{ultra:?}");
    assert!(ultra.iter().all(|l| !l.contains("{}") && !l.starts_with("[x")), "no template: {ultra:?}");
}

/// A volume line whose name is 64 hex digits (an anonymous volume).
fn is_anonymous(line: &str) -> bool {
    let name = line.split_whitespace().nth(1).unwrap_or("");
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

#[test]
fn docker_volume_ls_normal_is_the_tab_layout() {
    use squeez::rewrite::docker_table::DockerTable;
    use squeez::rewrite::Rewriter;
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_volume_ls").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let model = Rewriter::parse(&DockerTable, &case.command, &raw).expect("parsable");
    let normal = Rewriter::normal(&DockerTable, &model);
    assert_eq!(normal[0], "DRIVER\tVOLUME NAME", "one TAB between the cells: {normal:?}");
}
