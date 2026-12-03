//! Losslessness of the `journalctl` layout (T-283, rewrite.md entry 9).
//!
//! Normal prints the date and the host once, as the marker line `# date <date> | host
//! <host>` right before the first row, and starts each row with its time. `undo` gets
//! the original back without the rewriter: it reads the marker, puts the date and host
//! on each row that starts with a time, and expands the `line [xN]` run tags first. The
//! proof is `undo(Normal) == the input` (after the shared clean), on the entry's sample,
//! every `journal_*` row of `tests/testcase.csv`, and a real `journalctl -n 200`.

use squeez::rewrite::{render_command, Level};
use squeez::strategies::normal::clean_lines;

/// `HH:MM:SS` followed by a space: the start of a row in the layout.
fn starts_with_time(line: &str) -> bool {
    let b = line.as_bytes();
    b.len() > 9
        && b[8] == b' '
        && b[2] == b':'
        && b[5] == b':'
        && [0, 1, 3, 4, 6, 7].iter().all(|&i| b[i].is_ascii_digit())
}

/// `line [xN]` as N copies of `line`.
fn expand_runs(lines: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let tag = line
            .strip_suffix(']')
            .and_then(|body| body.rfind(" [x").map(|at| (at, &body[at + 3..])))
            .and_then(|(at, digits)| digits.parse::<usize>().ok().map(|n| (at, n)));
        match tag {
            Some((at, n)) => out.extend(std::iter::repeat_n(line[..at].to_string(), n)),
            None => out.push(line.clone()),
        }
    }
    out
}

/// The inverse of the layout. Without a marker line before the first row, the lines
/// are returned as they are.
fn undo(normal: &[String]) -> Vec<String> {
    let Some(first) = normal.iter().position(|l| starts_with_time(l)) else {
        return normal.to_vec();
    };
    if first == 0 {
        return normal.to_vec();
    }
    let Some(rest) = normal[first - 1].strip_prefix("# date ") else {
        return normal.to_vec();
    };
    let Some((date, host)) = rest.split_once(" | host ") else {
        return normal.to_vec();
    };
    let mut out: Vec<String> = normal[..first - 1].to_vec();
    for line in &normal[first..] {
        if starts_with_time(line) {
            out.push(format!("{date} {} {host} {}", &line[..8], &line[9..]));
        } else {
            out.push(line.clone());
        }
    }
    out
}

/// True when the Normal output carries the marker (the listing was factored).
fn is_factored(normal: &[String]) -> bool {
    normal
        .iter()
        .position(|l| starts_with_time(l))
        .is_some_and(|i| i > 0 && normal[i - 1].starts_with("# date ") && normal[i - 1].contains(" | host "))
}

/// The case table's `journal_*` rows: (name, command, original).
fn journal_rows() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/testcase.csv")).unwrap();
    csv_rows(&text)
        .into_iter()
        .skip(1)
        .filter(|r| r.len() == 6 && r[0].starts_with("journal_"))
        .map(|r| (r[0].clone(), r[1].clone(), r[3].clone()))
        .collect()
}

/// Splits `text` into records of fields (RFC 4180, as the harness reads it).
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => fields.push(std::mem::take(&mut field)),
                '\n' => {
                    fields.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut fields));
                }
                _ => field.push(c),
            }
        }
    }
    rows
}

#[test]
fn every_journal_row_of_the_case_table_round_trips() {
    let rows = journal_rows();
    assert!(rows.len() >= 15, "the journal rows are in the table: {}", rows.len());
    let mut factored = Vec::new();
    for (name, cmd, original) in rows {
        let lines: Vec<String> = original.lines().map(str::to_string).collect();
        let clean = clean_lines(&lines);
        let normal = render_command(&cmd, &lines, Level::Normal).unwrap_or_else(|| clean.clone());
        if is_factored(&normal) {
            factored.push(name.clone());
        }
        assert_eq!(undo(&expand_runs(&normal)), clean, "{name} via `{cmd}`: undo(Normal) differs");
    }
    // The rows with one date and one host on every timed line. The others are outside the
    // layout by design: a date change (two dates), a host change (two hosts), `-k`, `-o
    // short-iso|json|cat`, `--no-hostname`, a continuation line, and an empty result.
    assert_eq!(
        factored,
        [
            "journal_sample",
            "journal_reboot_separator",
            "journal_english_padded_day_synthetic",
            "journal_no_header",
            "journal_marker_text_in_message",
            "journal_spaces_quotes_unicode",
        ],
        "the rows the layout applies to"
    );
}

#[test]
fn the_sample_normal_is_factored_and_round_trips() {
    // `journal_sample` is a live `journalctl -n 200` capture, so its size is not pinned.
    let (_, cmd, original) = journal_rows()
        .into_iter()
        .find(|(name, _, _)| name == "journal_sample")
        .expect("the sample row is in the table");
    let lines: Vec<String> = original.lines().map(str::to_string).collect();
    let normal = render_command(&cmd, &lines, Level::Normal).unwrap();
    assert!(is_factored(&normal));
    assert_eq!(undo(&normal), clean_lines(&lines), "the sample round trips");
}

#[test]
fn a_real_journalctl_of_this_machine_round_trips() {
    // A real `journalctl -n 200 --no-pager`. Skipped where journalctl cannot read the journal.
    let Ok(out) = std::process::Command::new("journalctl").args(["-n", "200", "--no-pager"]).output() else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
    if raw.len() < 3 {
        return;
    }
    let clean = clean_lines(&raw);
    let normal = render_command("journalctl -n 200 --no-pager", &raw, Level::Normal).unwrap();
    assert_eq!(undo(&expand_runs(&normal)), clean, "a real journalctl: {} lines", raw.len());
    assert!(is_factored(&normal), "the real listing is factored (one date and host on every row)");
}
