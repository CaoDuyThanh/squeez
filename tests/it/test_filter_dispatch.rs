// Verifies that new tool/command names added to filter::detect() route without
// panic and produce reasonable output. We test via filter::compress() since
// detect() is private.
use crate::common;
use squeez::config::Config;
use common::text_lines;
use squeez::filter;

fn cfg() -> Config {
    squeez::config::Config { mode: squeez::config::Mode::Ultra, ..squeez::config::Config::default() }
}


#[test]
fn bfs_routes_without_panic() {
    let out = filter::compress(
        "bfs /tmp -name '*.rs'",
        text_lines("/tmp/src/main.rs\n/tmp/src/lib.rs"),
        &cfg(),
    );
    assert!(!out.is_empty(), "bfs should return output, not panic");
}

#[test]
fn ugrep_routes_without_panic() {
    let out = filter::compress(
        "ugrep -r 'fn main' src/",
        text_lines("src/main.rs:1:fn main() {}\nsrc/lib.rs:5:fn main() {}"),
        &cfg(),
    );
    assert!(!out.is_empty(), "ugrep should return output, not panic");
}

#[test]
fn monitor_routes_without_panic() {
    let out = filter::compress(
        "monitor",
        text_lines("event: heartbeat\nevent: progress\nevent: done"),
        &cfg(),
    );
    assert!(!out.is_empty(), "monitor should return output, not panic");
}

#[test]
fn bfs_output_is_handled_like_find() {
    // bfs uses FsHandler. The file names are the payload, so a listing under
    // the truncation limit passes through verbatim (see #148).
    let many_files: Vec<String> = (0..10)
        .map(|i| format!("/project/src/file{i}.rs"))
        .collect();
    let out = filter::compress("bfs /project/src -name '*.rs'", many_files.clone(), &cfg());
    assert_eq!(out, many_files, "listing under the limit should pass through unchanged");
}

#[test]
fn ls_listing_is_not_collapsed_to_modified_count() {
    // Regression for #148: `ls`/`find` listings must NOT be collapsed to a
    // per-dir "N modified" count. The names are the answer the caller asked
    // for, and nothing was "modified" — that verb is borrowed from git-status.
    let files: Vec<String> = (0..8)
        .map(|i| format!("src/datamodel/Booking/file{i}.rs"))
        .collect();
    let out = filter::compress("ls -1 src/datamodel/Booking/", files.clone(), &cfg());
    assert!(
        !out.iter().any(|l| l.contains("modified")),
        "listing must not be mislabeled as a change-set: {out:?}"
    );
    assert!(
        !out.iter().any(|l| l.contains("[squeez grouped]")),
        "listing must not be collapsed to a count: {out:?}"
    );
    // Every name is still visible (8 < find_max_results default of 50).
    assert_eq!(out, files, "names are the payload and must pass through");
}

#[test]
fn generic_output_is_not_collapsed_to_modified_count() {
    // Regression for #165: the generic handler must not collapse arbitrary
    // non-path output (prose, logs) into a "N modified" count — that destroys
    // the payload and can swallow error lines. An unknown command routes to
    // the generic renderer.
    let mut lines: Vec<String> = (0..10)
        .map(|i| format!("the system processed batch number {i} successfully"))
        .collect();
    lines.push("FATAL: out of memory in batch processor".to_string());
    let out = filter::compress("somecmd --run", lines, &cfg());
    assert!(
        !out.iter().any(|l| l.contains("modified") || l.contains("[squeez grouped]")),
        "generic prose must not be grouped into a count: {out:?}"
    );
    assert!(
        out.iter().any(|l| l.contains("FATAL: out of memory")),
        "the error line must survive: {out:?}"
    );
}

fn cfg_normal() -> Config {
    squeez::config::Config { mode: squeez::config::Mode::Normal, ..squeez::config::Config::default() }
}

#[test]
fn long_find_listing_is_counted_and_bounded_in_ultra() {
    // `find` is a rewrite family (docs/command-formats.md section 2.4): Ultra is the
    // count, the first 30 paths, then the busiest directories. No truncation notice.
    let files: Vec<String> = (0..120).map(|i| format!("deep/dir/f{i}.rs")).collect();
    let out = filter::compress("find deep -type f", files, &cfg());
    assert_eq!(out[0], "120 paths");
    assert_eq!(out[1], "deep/dir/f0.rs");
    assert_eq!(out[31], "+90 more");
    assert_eq!(out.last().unwrap(), "dirs: deep/dir (120)");
    assert!(
        !out.iter().any(|l| l.contains("truncated") || l.contains("modified") || l.contains("[squeez grouped]")),
        "{out:?}"
    );
}

#[test]
fn long_find_listing_is_grouped_under_its_directory_in_normal() {
    // Normal keeps every path, grouped under its directory heading.
    let files: Vec<String> = (0..120).map(|i| format!("deep/dir/f{i}.rs")).collect();
    let out = filter::compress("find deep -type f", files, &cfg_normal());
    assert_eq!(out[0], "deep/dir/");
    assert_eq!(out[1], "  f0.rs");
    assert_eq!(out.len(), 121, "every path is kept");
}

#[test]
fn a_compound_command_is_read_by_the_family_of_its_last_program() {
    // `cd pkg && ps aux` renders as `ps aux` does: the family is named by the
    // segment that produced the output.
    let ps: Vec<String> = include_str!("../golden/rewrite/ps_table/ps_real/raw.txt").lines().map(String::from).collect();
    let plain = filter::compress("ps aux", ps.clone(), &cfg_normal());
    let compound = filter::compress("cd pkg && ps aux", ps.clone(), &cfg_normal());
    assert_eq!(compound, plain);
    assert_ne!(plain, ps, "the ps family rewrote the listing");
}

#[test]
fn a_compound_docker_ps_is_read_by_the_docker_family() {
    let docker: Vec<String> = include_str!("../golden/rewrite/docker_table/docker_ps/raw.txt").lines().map(String::from).collect();
    let plain = filter::compress("docker ps", docker.clone(), &cfg_normal());
    let compound = filter::compress("cd pkg; docker ps", docker.clone(), &cfg_normal());
    assert_eq!(compound, plain);
    assert_ne!(plain, docker, "the docker family rewrote the table");
}

#[test]
fn ugrep_output_handled_like_grep() {
    let grep_output = text_lines(
        "src/main.rs:10:fn run() {}\nsrc/main.rs:20:fn stop() {}\nsrc/lib.rs:5:fn init() {}",
    );
    let out = filter::compress("ugrep -n 'fn ' src/", grep_output, &cfg());
    assert!(!out.is_empty(), "ugrep output should be returned by TextProcHandler");
}

#[test]
fn unknown_command_still_returns_output() {
    let out = filter::compress(
        "some-new-unknown-tool --flag",
        text_lines("line one\nline two"),
        &cfg(),
    );
    assert!(!out.is_empty(), "unknown commands should fall through to the generic renderer");
}


