//! `apt list` (rewrite.md entry 30, `docs/command-formats.md` section 2.4).
//!
//! The rows are `aptlist_*` in `tests/testcase.csv`: real listings of this machine, except
//! `aptlist_nonmatching_synthetic` (listed in `tests/testcase_synthetic.txt`). The undo
//! (`undo`) is written here, apart from the family's code: it puts each package line back
//! as `name/suites version arch [state]` from its group's header, and keeps every other line.
//! The two template lines (WARNING and Listing) are the only lines it cannot give back.
//! The whole machine is read live (`apt list --installed`); the test is skipped where apt
//! cannot be run.

use crate::common;
use common::rewrite::{assert_never_larger, assert_normal_lossless};
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};

const WARNING: &str = "WARNING: apt does not have a stable CLI interface. Use with caution in scripts.";
const LISTING: &str = "Listing...";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("apt list has a family")
}

/// The Normal layout back to apt's lines: a header (`/suites arch [state]`) gives the
/// suites, architecture and state of the package lines under it; a line with the shape
/// `name version [state]` in a group is `name/suites version arch [state]`; any other line
/// is kept and closes the group.
fn undo(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut group: Option<(String, String, Option<String>)> = None;
    for line in lines {
        if let Some(body) = line.strip_prefix('/') {
            let mut cells = body.splitn(3, ' ');
            let suites = cells.next().unwrap().to_string();
            let arch = cells.next().unwrap().to_string();
            let state = cells.next().map(|s| s[1..s.len() - 1].to_string());
            group = Some((suites, arch, state));
            continue;
        }
        if let Some((suites, arch, state)) = &group {
            let mut cells = line.splitn(3, ' ');
            if let (Some(name), Some(version)) = (cells.next(), cells.next()) {
                let own = match cells.next() {
                    None => Some(None),
                    Some(t) if t.starts_with('[') && t.ends_with(']') => Some(Some(t[1..t.len() - 1].to_string())),
                    Some(_) => None,
                };
                if let Some(own) = own {
                    let state = own.or_else(|| state.clone());
                    let tail = state.map(|s| format!(" [{s}]")).unwrap_or_default();
                    out.push(format!("{name}/{suites} {version} {arch}{tail}"));
                    continue;
                }
            }
        }
        group = None;
        out.push(line.clone());
    }
    out
}

/// The original's lines without the template (the WARNING line, the blank line before and
/// after it, and `Listing...`): what the undo can be compared with.
fn without_template(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut gone = vec![false; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        if *l == WARNING {
            gone[i] = true;
            if i > 0 && lines[i - 1].is_empty() {
                gone[i - 1] = true;
            }
            if lines.get(i + 1).is_some_and(|next| next.is_empty()) {
                gone[i + 1] = true;
            }
        } else if *l == LISTING {
            gone[i] = true;
        }
    }
    lines.iter().zip(gone).filter(|(_, g)| !g).map(|(l, _)| l.to_string()).collect()
}

/// The Normal block of rewrite.md entry 30, byte for byte.
const ENTRY_NORMAL: &str = "/focal-updates,focal-security,now amd64 [installed]\n\
libssl-dev 1.1.1f-1ubuntu2.24\n\
/focal-updates,focal-security,now amd64 [installed,automatic]\n\
libssl1.1 1.1.1f-1ubuntu2.24\n\
zlib1g-dev 1:1.2.11.dfsg-2ubuntu1.5\n\
zlib1g 1:1.2.11.dfsg-2ubuntu1.5\n\
/focal-updates,focal-security,now i386 [installed,automatic]\n\
zlib1g 1:1.2.11.dfsg-2ubuntu1.5\n";

/// The entry's sample Normal is reproduced byte for byte, from the 2>&1 run and from the
/// stdout-only run (the same packages without apt's stderr template).
#[test]
fn the_sample_normal_is_the_entry_block_byte_for_byte() {
    let cmd = "apt list --installed 'libssl*' 'zlib1g*' 2>&1";
    let case = apt_cases().into_iter().find(|c| c.name == "aptlist_sample").expect("the sample row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = family(cmd).render(cmd, &raw, Level::Normal).expect("renders").join("\n") + "\n";
    assert_eq!(normal, ENTRY_NORMAL);
    assert_eq!(case.normal, ENTRY_NORMAL, "the sample row's Normal cell");
    let stdout = "Listing...\n".to_string()
        + case.original.split_once("Listing...\n").expect("the listing line").1;
    let raw: Vec<String> = stdout.lines().map(String::from).collect();
    let normal = family(cmd).render(cmd, &raw, Level::Normal).expect("renders").join("\n") + "\n";
    assert_eq!(normal, ENTRY_NORMAL, "the stdout-only form");
}

fn apt_cases() -> Vec<common::testcase::Case> {
    load().into_iter().filter(|c| c.command.starts_with("apt list")).collect()
}

#[test]
fn every_apt_row_undoes_to_the_original_without_its_template_lines() {
    let cases = apt_cases();
    assert!(cases.len() >= 7, "the aptlist_* rows are in tests/testcase.csv");
    for case in cases {
        // A listing with no package leaves only blank lines and the template: the guard keeps
        // the output as it was (`aptlist_no_match`), nothing is lost.
        if case.normal == case.original {
            continue;
        }
        let normal: Vec<String> = case.normal.lines().map(String::from).collect();
        assert_eq!(undo(&normal), without_template(&case.original), "{}: the undo", case.name);
    }
}

#[test]
fn every_apt_row_keeps_its_facts_in_normal() {
    for case in apt_cases() {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        assert_normal_lossless(family(&case.command), &case.command, &raw);
    }
}

#[test]
fn every_apt_row_is_never_larger_and_ultra_is_no_larger_than_normal() {
    for case in apt_cases() {
        let raw: Vec<String> = case.original.lines().map(String::from).collect();
        assert_never_larger(family(&case.command), &case.command, &raw);
        assert!(
            case.ultra.len() <= case.normal.len(),
            "{}: Ultra {} bytes, Normal {}",
            case.name,
            case.ultra.len(),
            case.normal.len()
        );
    }
}

#[test]
fn the_sample_ultra_is_the_summary_then_the_manual_package() {
    let case = apt_cases().into_iter().find(|c| c.name == "aptlist_sample").expect("the sample row");
    assert_eq!(case.ultra, "5 packages | automatic 4, manual 1\nlibssl-dev 1.1.1f-1ubuntu2.24\n");
}

/// Forty manual packages are named, the rest are counted (hand-built input: no real run has
/// that many packages in one listing here).
#[test]
fn ultra_names_forty_manual_packages_then_counts_the_rest() {
    let cmd = "apt list --installed 'pkg*'";
    let raw: Vec<String> = (0..45)
        .map(|i| format!("pkg{i:02}/focal,now 1.0-{i} amd64 [installed]"))
        .collect();
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).expect("renders").join("\n");
    assert!(ultra.starts_with("45 packages | manual 45\npkg00 1.0-0\n"), "{ultra}");
    assert!(ultra.contains("\npkg39 1.0-39\n+5 more manual packages"), "{ultra}");
    assert!(!ultra.contains("pkg40"), "{ultra}");
}

/// A line that reads as a package line right after a package would be taken for one in
/// Normal: the family refuses the listing (the generic renderer takes it).
#[test]
fn a_short_line_right_after_a_package_refuses_the_listing() {
    let cmd = "apt list --installed";
    let raw = vec![
        "libssl-dev/focal,now 1.1.1f amd64 [installed]".to_string(),
        "zlib1g 1.2".to_string(),
    ];
    assert!(family(cmd).render(cmd, &raw, Level::Normal).is_none());
}

/// A line that starts with `/` would be read as a header in Normal.
#[test]
fn a_line_starting_with_a_slash_refuses_the_listing() {
    let cmd = "apt list --installed";
    let raw = vec!["libssl-dev/focal,now 1.1.1f amd64 [installed]".to_string(), "/usr/lib: busy".to_string()];
    assert!(family(cmd).render(cmd, &raw, Level::Normal).is_none());
}

/// The whole machine: `apt list --installed` as the agent runs it (stdout only). The sizes
/// are reported; the checks are the undo, the facts and the never-larger rule.
#[test]
fn the_whole_machine_listing_undoes_and_keeps_its_facts() {
    let output = match std::process::Command::new("apt").args(["list", "--installed"]).output() {
        Ok(o) if o.status.success() => o,
        _ => return,
    };
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let cmd = "apt list --installed";
    let raw: Vec<String> = text.lines().map(String::from).collect();
    let f = family(cmd);
    let normal = f.render(cmd, &raw, Level::Normal).expect("the whole listing renders in Normal");
    let ultra = f.render(cmd, &raw, Level::Ultra).expect("the whole listing renders in Ultra");
    let size = |lines: &[String]| lines.iter().map(|l| l.len() + 1).sum::<usize>();
    eprintln!("apt list --installed: raw {} normal {} ultra {}", text.len(), size(&normal), size(&ultra));
    assert_eq!(undo(&normal), without_template(&text), "the whole listing, undone");
    assert_normal_lossless(f, cmd, &raw);
    assert_never_larger(f, cmd, &raw);
}
