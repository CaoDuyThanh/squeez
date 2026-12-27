//! `mount` (rewrite.md entry 20).
//!
//! The rows are the `mount_*` rows of tests/testcase.csv plus a live `mount`. `mount`
//! writes a space in a name as `\040`, so every line is one word per cell, and the
//! Normal layout undoes to the original byte for byte: the header is dropped and each
//! line is `dev on dir type fs (opts)` again. The Ultra kept facts (the count, the counts
//! per filesystem type with ties in first-appearance order, the block-device mounts with
//! their first option) are computed here from the raw text.

use crate::common;

use common::testcase::load;
use common::text_lines;
use squeez::rewrite::{facts_for, for_command, Family, Level};
use squeez::strategies::normal::bytes;

const HEADER: &str = "# device dir fs options";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("mount has a family")
}



/// Every `mount_*` row of the case table.
fn mount_rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("mount_"))
        .map(|c| (c.name.clone(), c.command.clone(), text_lines(&c.original)))
        .collect()
}

/// The rows the family takes (the listing is `dev on dir type fs (opts)` on every line).
fn layout_rows() -> Vec<(String, String, Vec<String>)> {
    mount_rows()
        .into_iter()
        .filter(|(_, cmd, raw)| for_command(cmd).and_then(|f| f.render(cmd, raw, Level::Normal)).is_some())
        .collect()
}

/// Undoes the Normal layout: the header goes, and each line is `dev on dir type fs (opts)`
/// again. Exact, because `mount` has no alignment padding.
fn undo(normal: &[String]) -> Vec<String> {
    assert_eq!(normal.first().map(String::as_str), Some(HEADER), "the header line is first");
    normal[1..]
        .iter()
        .map(|line| {
            let parts: Vec<&str> = line.splitn(4, ' ').collect();
            assert_eq!(parts.len(), 4, "dev dir fs options: {line}");
            format!("{} on {} type {} ({})", parts[0], parts[1], parts[2], parts[3])
        })
        .collect()
}

#[test]
fn the_normal_layout_undoes_to_the_original_byte_for_byte() {
    let rows = layout_rows();
    assert_eq!(rows.len(), 6, "every row but the unmatched line takes the layout: {:?}",
        rows.iter().map(|r| &r.0).collect::<Vec<_>>());
    for (name, cmd, raw) in rows {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
        assert_eq!(undo(&normal), raw, "{name}: undoing the Normal layout gives the original");
    }
}

#[test]
fn the_facts_of_the_normal_layout_are_the_facts_of_the_original() {
    for (name, cmd, raw) in layout_rows() {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
        let want = facts_for(&cmd, &raw).unwrap_or_else(|| panic!("{name}: facts"));
        let got = facts_for(&cmd, &normal).unwrap_or_else(|| panic!("{name}: facts of the Normal layout"));
        assert_eq!(got, want, "{name}: the facts are the same");
    }
}

/// The Ultra header and block-device lines, computed from the raw listing.
fn expected_ultra(raw: &[String]) -> Vec<String> {
    // Each line: device, `on`, dir, `type`, fs, then `(options)`.
    let mut fs_counts: Vec<(String, usize)> = Vec::new();
    let mut blocks = Vec::new();
    for line in raw {
        let (device, rest) = line.split_once(" on ").expect("on");
        let (dir, rest) = rest.split_once(" type ").expect("type");
        let (fs, rest) = rest.split_once(" (").expect("(");
        let options = rest.strip_suffix(')').expect(")");
        match fs_counts.iter_mut().find(|(f, _)| f == fs) {
            Some((_, n)) => *n += 1,
            None => fs_counts.push((fs.to_string(), 1)),
        }
        if device.starts_with("/dev/") && !device.starts_with("/dev/loop") {
            let first = options.split(',').next().expect("option");
            blocks.push(format!("{device} {dir} {fs} {first}"));
        }
    }
    // Most first; ties keep the first-appearance order.
    fs_counts.sort_by(|a, b| b.1.cmp(&a.1));
    let counts: Vec<String> = fs_counts.iter().map(|(f, n)| format!("{f} {n}")).collect();
    let tail = if blocks.is_empty() { " | no block devices" } else { "" };
    let mut out = vec![format!("{} mounts | {}{tail}", raw.len(), counts.join(", "))];
    out.extend(blocks);
    out
}

fn assert_ultra_keeps_the_facts(name: &str, cmd: &str, raw: &[String]) {
    let normal = family(cmd).render(cmd, raw, Level::Normal).expect("parses");
    let ultra = family(cmd).render(cmd, raw, Level::Ultra).expect("parses");
    assert_eq!(ultra, expected_ultra(raw), "{name}: the Ultra kept facts");
    assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is not larger than Normal");
}

#[test]
fn ultra_keeps_the_counts_names_and_block_devices_on_every_layout_row() {
    let rows = layout_rows();
    assert!(rows.iter().any(|r| r.0 == "mount_sample"), "the sample is checked");
    assert!(rows.iter().any(|r| r.0 == "mount_real"), "the real capture is checked");
    for (name, cmd, raw) in rows {
        assert_ultra_keeps_the_facts(&name, &cmd, &raw);
    }
}

#[test]
fn the_sample_says_no_block_devices_and_the_real_capture_lists_five() {
    let (_, cmd, raw) = mount_rows().into_iter().find(|r| r.0 == "mount_sample").expect("sample");
    assert_eq!(family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap(), vec!["6 mounts | tmpfs 6 | no block devices"]);
    let (_, cmd, raw) = mount_rows().into_iter().find(|r| r.0 == "mount_real").expect("real");
    let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 1 + 5, "the header and the five block-device mounts");
}

#[test]
fn an_unmatched_line_keeps_the_listing_out_of_this_layout() {
    let (_, cmd, raw) = mount_rows().into_iter().find(|r| r.0 == "mount_unmatched_line").expect("unmatched row");
    assert!(family(&cmd).render(&cmd, &raw, Level::Normal).is_none(), "a line of another shape is refused");
}

#[test]
fn empty_output_is_not_this_layout() {
    let cmd = "mount";
    assert!(family(cmd).render(cmd, &[], Level::Normal).is_none());
}

#[test]
fn every_mount_row_is_at_most_as_large_in_ultra_as_in_normal() {
    for (name, cmd, raw) in mount_rows() {
        let Some(normal) = for_command(&cmd).and_then(|f| f.render(&cmd, &raw, Level::Normal)) else {
            continue;
        };
        let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).expect("parses");
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is larger than Normal");
    }
}

#[test]
fn a_live_mount_undoes_the_same_way() {
    // The live `mount` of this machine. Skipped where mount cannot run here.
    let Ok(out) = std::process::Command::new("mount").output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect();
    if raw.len() < 5 {
        return;
    }
    let cmd = "mount";
    let normal = family(cmd).render(cmd, &raw, Level::Normal).expect("every line has the form");
    assert_eq!(undo(&normal), raw, "the live listing undoes to the original");
    assert_ultra_keeps_the_facts("live mount", cmd, &raw);
}
