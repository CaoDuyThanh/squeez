//! Losslessness of the `ls -l` layout (`rewrite.md` entry 2, T-276).
//!
//! `restore` undoes the layout without using the rewriter: octal permissions back
//! to `rwx` (the special bits from the `s`/`S`/`t`/`T` positions), the owner and
//! group back on every row of a block whose total line carries them, and the
//! padding back by ls's own rule (each column aligned to the widest value of its
//! block; a device's `major, minor` pair padded inside). The proof is
//! `restore(Normal) == original`, byte for byte, on the sample, on every `ls_*`
//! row of `tests/testcase.csv`, and on real listings of this machine.
//!
//! Rows whose permissions do not parse are padding-only (the entry's fallback);
//! for those the check is that each line is the original with its padding removed.

use squeez::rewrite::{for_command, Level};

const CMD: &str = "ls -la";

/// The date of a row: classic `Mon D`, or the ISO date of `--time-style=long-iso`.
#[derive(Clone, Debug)]
enum Date {
    Classic { month: String, day: String },
    Iso(String),
}

/// One Normal-layout row, its fields as printed.
#[derive(Clone, Debug)]
struct Row {
    perms: String,
    suffix: String,
    links: String,
    owner: String,
    group: String,
    size: String,
    date: Date,
    time: String,
    name: String,
}

enum Item {
    /// `total N`, with the owner and group the block carries, when it does.
    Total(String),
    Row(Box<Row>),
    Other(String),
}

/// The fields of a line, one at a time; the rest is the name.
struct Cur<'a>(&'a str);

impl<'a> Cur<'a> {
    fn next(&mut self) -> &'a str {
        let t = self.0.trim_start();
        let end = t.find(char::is_whitespace).unwrap_or(t.len());
        let (field, rest) = t.split_at(end);
        self.0 = rest;
        field
    }

    fn rest(&self) -> &'a str {
        self.0.trim_start()
    }
}

/// A row whose first field is a type letter and three or four octal digits, with an
/// optional `.` or `+`.
fn is_octal_row(line: &str) -> bool {
    let Some(tok) = line.split_whitespace().next() else { return false };
    let body = tok.trim_end_matches(['.', '+']);
    let mut chars = body.chars();
    let Some(kind) = chars.next() else { return false };
    let digits = chars.as_str();
    "-dlcbps".contains(kind) && (digits.len() == 3 || digits.len() == 4) && digits.chars().all(|c| c.is_digit(8))
}

/// The ten-character `rwx` form of an octal first field, and its suffix.
fn octal_to_rwx(tok: &str) -> (String, String) {
    let (body, suffix) = match tok.strip_suffix(['.', '+']) {
        Some(b) => (b, &tok[tok.len() - 1..]),
        None => (tok, ""),
    };
    let kind = body.chars().next().unwrap();
    let digits: Vec<u32> = body[1..].chars().map(|c| c.to_digit(8).unwrap()).collect();
    let (special, d) = if digits.len() == 4 { (digits[0], &digits[1..]) } else { (0, &digits[..]) };
    let triad = |v: u32, bit: u32, set: char, unset: char| {
        let r = if v & 4 != 0 { 'r' } else { '-' };
        let w = if v & 2 != 0 { 'w' } else { '-' };
        let x = match (special & bit != 0, v & 1 != 0) {
            (true, true) => set,
            (true, false) => unset,
            (false, true) => 'x',
            (false, false) => '-',
        };
        format!("{r}{w}{x}")
    };
    let perms = format!(
        "{kind}{}{}{}",
        triad(d[0], 4, 's', 'S'),
        triad(d[1], 2, 's', 'S'),
        triad(d[2], 1, 't', 'T'),
    );
    (perms, suffix.to_string())
}

fn parse_normal(lines: &[String]) -> Vec<Item> {
    let mut items = Vec::new();
    // The owner and group of the current block, from its total line.
    let mut factor: Option<(String, String)> = None;
    for line in lines {
        if let Some(rest) = line.strip_prefix("total ") {
            let (count, owner) = match rest.split_once(" | owner ") {
                Some((c, o)) => {
                    let (a, g) = o.split_once(':').expect("owner:group");
                    (c, Some((a.to_string(), g.to_string())))
                }
                None => (rest, None),
            };
            factor = owner;
            items.push(Item::Total(count.to_string()));
            continue;
        }
        if line.is_empty() || !is_octal_row(line) {
            factor = None;
            items.push(Item::Other(line.clone()));
            continue;
        }
        let mut c = Cur(line);
        let (perms, suffix) = octal_to_rwx(c.next());
        let links = c.next().to_string();
        let (owner, group) = match &factor {
            Some((o, g)) => (o.clone(), g.clone()),
            None => (c.next().to_string(), c.next().to_string()),
        };
        let mut size = c.next().to_string();
        // A device prints `major, minor`: the comma ends the first field.
        if size.ends_with(',') {
            size = format!("{size} {}", c.next());
        }
        let first = c.next();
        let date = if first.contains('-') {
            Date::Iso(first.to_string())
        } else {
            Date::Classic { month: first.to_string(), day: c.next().to_string() }
        };
        let time = c.next().to_string();
        let name = c.rest().to_string();
        items.push(Item::Row(Box::new(Row { perms, suffix, links, owner, group, size, date, time, name })));
    }
    items
}

/// The rows of one block, each printed the way ls prints them: every column aligned
/// to the widest value in the block, a device's pair padded inside.
fn render_block(rows: &[&Row]) -> Vec<String> {
    let lw = rows.iter().map(|r| r.links.len()).max().unwrap_or(0);
    let ow = rows.iter().map(|r| r.owner.len()).max().unwrap_or(0);
    let gw = rows.iter().map(|r| r.group.len()).max().unwrap_or(0);
    let device = |r: &Row| r.size.split_once(", ").map(|(a, b)| (a.to_string(), b.to_string()));
    let mw = rows.iter().filter_map(|r| device(r)).map(|(a, _)| a.len()).max().unwrap_or(0);
    let nw = rows.iter().filter_map(|r| device(r)).map(|(_, b)| b.len()).max().unwrap_or(0);
    let sizes: Vec<String> = rows
        .iter()
        .map(|r| match device(r) {
            Some((a, b)) => format!("{a:>mw$}, {b:>nw$}"),
            None => r.size.clone(),
        })
        .collect();
    let sw = sizes.iter().map(|s| s.len()).max().unwrap_or(0);
    // The permission column is as wide as its widest entry: a `+` or `.` mark makes
    // every row of the block one character wider.
    let pw = rows.iter().map(|r| r.perms.len() + r.suffix.len()).max().unwrap_or(0);
    rows.iter()
        .zip(sizes)
        .map(|(r, size)| {
            // Times are fixed width; a year (no colon) follows the day after two spaces.
            let sep = if r.time.contains(':') { " " } else { "  " };
            let perms = format!("{}{}", r.perms, r.suffix);
            // Classic: the day is right-aligned to two; a year after the day has two
            // spaces before it. ISO: the date is printed as it is.
            let date = match &r.date {
                Date::Classic { month, day } => format!("{month} {day:>2}{sep}{}", r.time),
                Date::Iso(d) => format!("{d} {}", r.time),
            };
            format!("{perms:<pw$} {:>lw$} {:<ow$} {:<gw$} {:>sw$} {date} {}", r.links, r.owner, r.group, size, r.name)
        })
        .collect()
}

/// Undoes the layout: the original lines, byte for byte.
pub fn restore(lines: &[String]) -> Vec<String> {
    let items = parse_normal(lines);
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        match &items[i] {
            Item::Other(text) => {
                out.push(text.clone());
                i += 1;
            }
            Item::Total(count) => {
                out.push(format!("total {count}"));
                i += 1;
                let mut block = Vec::new();
                while let Some(Item::Row(r)) = items.get(i) {
                    block.push(r.as_ref());
                    i += 1;
                }
                out.extend(render_block(&block));
            }
            Item::Row(_) => {
                let mut block = Vec::new();
                while let Some(Item::Row(r)) = items.get(i) {
                    block.push(r.as_ref());
                    i += 1;
                }
                out.extend(render_block(&block));
            }
        }
    }
    out
}

fn no_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The check for one listing: the restored Normal is the original, unless the
/// listing is padding-only (a row did not parse), then each line equals the
/// original's line with its padding removed.
fn check_round_trip(name: &str, cmd: &str, original: &[String]) {
    let f = for_command(cmd).expect("ls -l has a family");
    let normal = f.render(cmd, original, Level::Normal).expect("a listing renders");
    let octal = normal.iter().any(|l| is_octal_row(l));
    let unparsed = original.iter().any(|l| {
        let first = l.split_whitespace().next().unwrap_or("");
        (first.len() == 10 || first.len() == 11) && !is_octal_row(l) && !l.starts_with("total ")
    });
    if !octal && !unparsed {
        // A listing without rows (an empty directory, `total 0`): nothing to undo.
        assert_eq!(normal, original, "{name}");
        return;
    }
    if !octal {
        assert_eq!(normal.len(), original.len(), "{name}: padding-only keeps the lines");
        for (n, o) in normal.iter().zip(original) {
            assert_eq!(no_ws(n), no_ws(o), "{name}: padding-only changed a line");
        }
        return;
    }
    assert_eq!(restore(&normal), original, "{name}: restore(Normal) differs from the original");
}

// ── The CSV rows (tests/testcase.csv) ───────────────────────────────────────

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
fn the_sample_round_trips_exactly() {
    let original: Vec<String> = [
        "total 216",
        "drwxrwxr-x  8 thanh thanh  4096 Dec  1 10:05 .",
        "drwxrwxr-x 19 thanh thanh  4096 Dec  1 14:17 ..",
        "drwxrwxr-x  5 thanh thanh  4096 Dec  1 10:09 commands",
        "-rw-rw-r--  1 thanh thanh 36041 Dec  1 13:05 config.rs",
        "drwxrwxr-x  2 thanh thanh  4096 Dec  1 10:06 context",
        "drwxrwxr-x  2 thanh thanh  4096 Nov 27 12:53 economy",
        "-rw-rw-r--  1 thanh thanh 16339 Dec  1 14:01 filter.rs",
        "-rw-rw-r--  1 thanh thanh 21880 Dec  1 10:15 filter_dsl.rs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    check_round_trip("sample", CMD, &original);
}

#[test]
fn every_ls_row_of_the_case_table_round_trips() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/testcase.csv")).unwrap();
    let rows = csv_rows(&text);
    let mut checked = 0;
    for row in rows.iter().skip(1).filter(|r| r.len() == 6 && r[0].starts_with("ls_")) {
        let (name, command, original) = (&row[0], &row[1], &row[3]);
        let lines: Vec<String> = original.lines().map(str::to_string).collect();
        check_round_trip(name, command, &lines);
        checked += 1;
    }
    assert!(checked >= 10, "the ls_* rows are in the table: {checked}");
}

// ── Real listings of this machine ────────────────────────────────────────────

/// `LC_ALL=C ls -la <dir>` on this machine, or `None` when the directory is absent.
fn real_listing(dir: &str) -> Option<Vec<String>> {
    if !std::path::Path::new(dir).exists() {
        return None;
    }
    let out = std::process::Command::new("ls")
        .args(["-la", dir])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
}

#[test]
fn real_listings_of_this_machine_round_trip() {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
    let mut checked = 0;
    for dir in ["/usr/bin", "/dev", "/var/log", home.as_str()] {
        let Some(original) = real_listing(dir) else { continue };
        assert!(original.len() > 40, "{dir}: a big directory");
        check_round_trip(dir, &format!("ls -la {dir}"), &original);
        checked += 1;
    }
    assert!(checked >= 1, "no real listing was readable");
}
