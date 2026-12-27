//! `top -b` (rewrite.md entry 17).
//!
//! The rows are the `top_*` rows of tests/testcase.csv plus a live `top -b -n1`. The
//! Normal layout keeps the five summary lines and the blank line byte for byte, and in
//! the table every cell before COMMAND and COMMAND itself are recovered exactly: the
//! only thing lost is the run length of the spaces between the cells (alignment
//! padding). The Ultra kept facts are computed here from the raw text, independently of
//! the family, and Ultra is never larger than Normal.

use crate::common;

use common::testcase::load;
use common::text_lines;
use squeez::rewrite::{facts_for, for_command, Family, Level};
use squeez::strategies::normal::bytes;

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("top -b has a family")
}



/// The 11 cells before COMMAND and COMMAND as printed (its inner spacing kept).
fn cells(line: &str) -> Option<(Vec<&str>, &str)> {
    let mut rest = line;
    let mut out = Vec::new();
    for _ in 0..11 {
        let t = rest.trim_start();
        let end = t.find(char::is_whitespace)?;
        out.push(&t[..end]);
        rest = &t[end..];
    }
    let command = rest.trim_start();
    (!command.is_empty()).then_some((out, command))
}

/// Every `top_*` row of the case table, with its raw output.
fn top_rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("top_"))
        .map(|c| (c.name.clone(), c.command.clone(), text_lines(&c.original)))
        .collect()
}

/// The rows where the family takes the Normal layout (not the refused ones).
fn layout_rows() -> Vec<(String, String, Vec<String>)> {
    top_rows()
        .into_iter()
        .filter(|(_, cmd, raw)| for_command(cmd).and_then(|f| f.render(cmd, raw, Level::Normal)).is_some())
        .collect()
}

#[test]
fn the_normal_layout_gives_back_the_summary_and_every_cell_and_command() {
    let rows = layout_rows();
    // Five rows take the layout; the two-frame and thread rows are refused, and the
    // interactive row is not `top -b`.
    assert_eq!(rows.len(), 5, "the layout rows: {:?}", rows.iter().map(|r| &r.0).collect::<Vec<_>>());
    for (name, cmd, raw) in rows {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
        assert_eq!(normal.len(), raw.len(), "{name}: the line count is kept");
        // The summary and the blank line are byte for byte, trailing spaces included.
        assert_eq!(normal[..6], raw[..6], "{name}: the summary is byte for byte");
        for i in 6..raw.len() {
            let (want_cells, want_command) = cells(&raw[i]).unwrap_or_else(|| panic!("{name}: row {i} parses"));
            let (got_cells, got_command) = cells(&normal[i]).unwrap_or_else(|| panic!("{name}: normal row {i} parses"));
            assert_eq!(got_cells, want_cells, "{name}: row {i}: the 11 cells are the same");
            assert_eq!(got_command, want_command, "{name}: row {i}: COMMAND is byte for byte");
            // The one-space form: the cells joined by one space, then COMMAND.
            assert_eq!(normal[i], format!("{} {want_command}", want_cells.join(" ")), "{name}: row {i}");
        }
    }
}

#[test]
fn the_facts_of_the_normal_layout_are_the_facts_of_the_original() {
    // The facts oracle: the facts carry the non-blank content of each line, so the padding
    // is not one of them, and the layout must not change any of them.
    for (name, cmd, raw) in layout_rows() {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
        let want = facts_for(&cmd, &raw).unwrap_or_else(|| panic!("{name}: facts"));
        let got = facts_for(&cmd, &normal).unwrap_or_else(|| panic!("{name}: facts of the Normal layout"));
        assert_eq!(got, want, "{name}: the facts are the same");
    }
}

/// The Ultra header, computed from the raw summary lines: time, uptime, the three load
/// values, the task counts (zero counts left out), CPU idle, memory and swap used/total.
fn expected_header(raw: &[String]) -> String {
    let top = raw[0].strip_prefix("top - ").expect("top line");
    let time = top.split(' ').next().expect("time");
    let (_, after_up) = top.split_once(" up ").expect("up");
    let (before_load, load) = after_up.split_once("load average:").expect("load");
    let (uptime, _users) = before_load.trim().trim_end_matches(',').rsplit_once(',').expect("users");
    let load: Vec<&str> = load.split(", ").map(str::trim).collect();

    let tasks = raw[1].strip_prefix("Tasks:").expect("tasks");
    let mut counts = tasks.split(',').map(|i| i.trim().split_once(' ').expect("count label"));
    let (total, _) = counts.next().expect("total");
    let mut task_text = format!("{total} tasks");
    for (count, label) in counts {
        if count != "0" {
            task_text.push_str(&format!(", {count} {label}"));
        }
    }

    let token_before = |text: &str, label: &str| -> String {
        let words: Vec<&str> = text.split_whitespace().collect();
        let at = words
            .iter()
            .position(|w| w.trim_end_matches(['.', ',']) == label)
            .expect("label");
        words[at - 1].to_string()
    };
    let idle = token_before(raw[2].strip_prefix("%Cpu(s):").expect("cpu"), "id");
    let mem_unit = raw[3].split(' ').next().expect("unit");
    let mem = format!("{}/{}", token_before(&raw[3], "used"), token_before(&raw[3], "total"));
    let swap_unit = raw[4].split(' ').next().expect("unit");
    let swap = format!("{}/{}", token_before(&raw[4], "used"), token_before(&raw[4], "total"));

    format!(
        "{time} up {uptime} | load {} {} {} | {task_text} | cpu {idle}% idle | mem {mem} {mem_unit} | swap {swap} {swap_unit}",
        load[0], load[1], load[2]
    )
}

/// The Ultra process lines: the first eight processes above 0.1% CPU, in the order top
/// printed them, as `pid user %cpu %mem command`; or the none line.
fn expected_processes(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for line in &raw[7..] {
        let (fields, command) = cells(line).expect("process row");
        let cpu: f64 = fields[8].replace(',', ".").parse().expect("cpu");
        if cpu > 0.1 && out.len() < 8 {
            out.push(format!("{} {} {} {} {command}", fields[0], fields[1], fields[8], fields[9]));
        }
    }
    if out.is_empty() {
        out.push("no process above 0.1% cpu".to_string());
    }
    out
}

fn assert_ultra_keeps_the_facts(name: &str, cmd: &str, raw: &[String]) {
    let normal = family(cmd).render(cmd, raw, Level::Normal).expect("parses");
    let ultra = family(cmd).render(cmd, raw, Level::Ultra).expect("parses");
    let mut want = vec![expected_header(raw)];
    want.extend(expected_processes(raw));
    assert_eq!(ultra, want, "{name}: the Ultra kept facts");
    assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is not larger than Normal");
}

#[test]
fn ultra_keeps_the_summary_facts_and_the_busy_processes_on_every_layout_row() {
    let rows = layout_rows();
    assert!(rows.iter().any(|r| r.0 == "top_sample"), "the sample is checked");
    assert!(rows.iter().any(|r| r.0 == "top_busy_cap"), "the cap of eight is checked on a real capture");
    for (name, cmd, raw) in rows {
        assert_ultra_keeps_the_facts(&name, &cmd, &raw);
    }
}

#[test]
fn the_busy_capture_is_capped_at_eight_processes() {
    let (name, cmd, raw) = top_rows().into_iter().find(|r| r.0 == "top_busy_cap").expect("the cap row");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).expect("parses");
    assert_eq!(ultra.len(), 1 + 8, "{name}: the header and eight processes");
}

#[test]
fn refused_frames_stay_out_of_this_layout() {
    // Two frames (`-n2`) and threads (`-H`) are refused by the family, so Normal is not the
    // table layout; interactive `top` (no `-b`) is not matched at all.
    for (name, cmd, raw) in top_rows() {
        if name == "top_two_frames" || name == "top_threads" {
            assert!(family(&cmd).render(&cmd, &raw, Level::Normal).is_none(), "{name} is refused");
        }
    }
    assert!(for_command("top -n1").is_none(), "interactive top is not this layout");
}

#[test]
fn every_top_row_is_at_most_as_large_in_ultra_as_in_normal() {
    for (name, cmd, raw) in top_rows() {
        let Some(normal) = for_command(&cmd).and_then(|f| f.render(&cmd, &raw, Level::Normal)) else {
            continue;
        };
        let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).expect("parses");
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is larger than Normal");
    }
}

#[test]
fn a_live_top_batch_capture_undoes_the_same_way() {
    // The live `top -b -n1` of this machine. Skipped where top cannot run here.
    let Ok(out) = std::process::Command::new("top").args(["-b", "-n1"]).output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    if raw.len() < 8 || !raw[0].starts_with("top - ") {
        return;
    }
    let cmd = "top -b -n1";
    let normal = family(cmd).render(cmd, &raw, Level::Normal).expect("parses");
    assert_eq!(normal[..6], raw[..6], "the live summary is byte for byte");
    for i in 6..raw.len() {
        if raw[i].trim().is_empty() {
            continue;
        }
        let (want_cells, want_command) = cells(&raw[i]).expect("row");
        let (got_cells, got_command) = cells(&normal[i]).expect("normal row");
        assert_eq!((got_cells, got_command), (want_cells, want_command), "live row {i}");
    }
    assert_ultra_keeps_the_facts("live top -b -n1", cmd, &raw);
}
