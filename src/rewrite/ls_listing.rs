//! `ls -l` and its variants (`ls -la`, `ls -lh`, `ls -lR`, ...) (`docs/command-formats.md`
//! section 2.4; the layout of `rewrite.md` entry 2, confirmed by the user).
//!
//! Each row is `perms links owner group size date time name`. The name is
//! everything after the eighth field, byte for byte. A device's size is `major, minor`.
//!
//! Normal: the permission string becomes its type letter and octal digits
//! (`drwxrwxr-x` = `d775`, `-rwsr-xr-x` = `-4755`, `drwxrwxrwt` = `d1777`), and the
//! padding between cells is one space. When every row of a block (a `total` line
//! and the rows under it) has the same owner and group, they are printed once on
//! the total line as `total N | owner O:G` and the rows drop them. A row whose
//! permissions do not parse makes the whole listing padding-only.
//!
//! Ultra: one line. Directories first, then the other entries: a directory is
//! `name/ (N)` with N its subdirectories (the link count minus 2), a file is
//! `name size` with the size in human units. Hidden entries (`.name`, not `.` or
//! `..`) are counted in `+N hidden`. At most 40 entries, then `+N`.

use crate::rewrite::columns::{column_collapse, no_ws};
use super::columns::is_digits;
use super::paths::{is_program};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const ULTRA_ENTRIES: usize = 40;
/// The type characters of a listing row.
const TYPES: &str = "-dlcbps";

/// One row with its permissions in `rwx` form (ten characters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub perms: String,
    /// `.` (SELinux context) or `+` (ACL) after the permissions, or empty.
    pub suffix: String,
    pub links: String,
    pub owner: String,
    pub group: String,
    /// The size as printed (`12344`, `12K` with `-h`, `10, 235` for a device).
    pub size: String,
    /// `Dec 1` (classic), or `2026-12-01` with `--time-style=long-iso`.
    pub date: String,
    /// `10:05`, or the year of an older file (classic); the time with long-iso.
    pub time: String,
    pub name: String,
}

/// One line of a listing, with its index (the line does not move in the layout).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// `total N`. `factored` is the owner and group the rows of this block carry
    /// on this line (`| owner O:G`), when it has them.
    Total { idx: usize, count: String, factored: Option<(String, String)> },
    Row { idx: usize, row: Row },
    /// Any other line: a blank line, a `dir:` heading of `ls -R`, an error.
    Other { idx: usize, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The lines as printed.
    pub lines: Vec<String>,
    /// `None`: a row does not parse, so the listing is padding-only.
    pub pieces: Option<Vec<Piece>>,
    /// Every row, read for Ultra whatever its permissions: the type, links, size and
    /// name are enough for the one-line summary.
    pub entries: Vec<Row>,
}

pub struct LsListing;

impl Rewriter for LsListing {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "ls_listing"
    }

    /// `ls` with a long-format flag (`-l`, `-la`, `-lh`, `-al`...).
    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) if is_program(w, "ls") => words.any(|f| {
                f.starts_with('-') && !f.starts_with("--") && f[1..].chars().all(|c| c.is_ascii_alphabetic()) && f.contains('l')
            }),
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Listing> {
        parse(lines)
    }

    fn normal(&self, l: &Listing) -> Vec<String> {
        match &l.pieces {
            Some(pieces) => encode(pieces),
            None => column_collapse(&l.lines).unwrap_or_else(|| l.lines.clone()),
        }
    }

    fn ultra(&self, l: &Listing) -> Vec<String> {
        ultra_lines(&l.lines)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let l = parse(&cleaned)?;
        Some(match &l.pieces {
            Some(pieces) => facts_of(pieces),
            None => cleaned.iter().enumerate().map(|(i, line)| format!("{i}|{}", no_ws(line))).collect(),
        })
    }
}

// ── Parsing ──────────────────────────────────────────────────────────────────

/// A listing, or `None` when the lines have no row and no total line.
pub fn parse(lines: &[String]) -> Option<Listing> {
    let listing_like = lines.iter().any(|l| is_row_start(l) || l.starts_with("total "));
    if !listing_like {
        return None;
    }
    let entries = lines.iter().filter(|l| is_row_start(l)).filter_map(|l| parse_row_any(l)).collect();
    Some(Listing { lines: lines.to_vec(), pieces: parse_pieces(lines), entries })
}

/// The first token has a row's shape: a type letter, then ten permission
/// characters or an octal form.
fn is_row_start(line: &str) -> bool {
    let Some(tok) = line.split_whitespace().next() else { return false };
    let Some(first) = tok.chars().next() else { return false };
    if !TYPES.contains(first) || tok.len() < 4 {
        return false;
    }
    if tok.len() == 10 || tok.len() == 11 {
        return true;
    }
    let body = tok[1..].trim_end_matches(['.', '+']);
    is_digits(body)
}

/// The pieces of the lines, or `None` when a row does not parse.
fn parse_pieces(lines: &[String]) -> Option<Vec<Piece>> {
    let mut pieces = Vec::with_capacity(lines.len());
    // The owner and group the rows of the current block carry, from its total line.
    let mut factor: Option<(String, String)> = None;
    for (idx, line) in lines.iter().enumerate() {
        if let Some(total) = parse_total(line) {
            factor = total.1.clone();
            pieces.push(Piece::Total { idx, count: total.0, factored: total.1 });
        } else if is_row_start(line) {
            pieces.push(Piece::Row { idx, row: parse_row(line, factor.as_ref())? });
        } else {
            factor = None;
            pieces.push(Piece::Other { idx, text: line.clone() });
        }
    }
    Some(pieces)
}

/// `total 216` or `total 216 | owner thanh:thanh`: the count and the factored owner.
fn parse_total(line: &str) -> Option<(String, Option<(String, String)>)> {
    let rest = line.strip_prefix("total ")?;
    let (count, owner) = match rest.split_once(" | owner ") {
        Some((c, o)) => {
            let (owner, group) = o.split_once(':')?;
            (c, Some((owner.to_string(), group.to_string())))
        }
        None => (rest, None),
    };
    // The count is one token: `216`, or `88K` with `-h`.
    if count.is_empty() || count.contains(char::is_whitespace) {
        return None;
    }
    Some((count.to_string(), owner))
}

/// Reads whitespace-separated fields from the front of a line.
struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn field(&mut self) -> Option<&'a str> {
        let t = self.rest.trim_start();
        let end = t.find(char::is_whitespace).unwrap_or(t.len());
        if end == 0 {
            return None;
        }
        let (field, rest) = t.split_at(end);
        self.rest = rest;
        Some(field)
    }

    /// The rest of the line, byte for byte.
    fn name(&mut self) -> Option<&'a str> {
        let name = self.rest.trim_start();
        self.rest = "";
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// Parses a row. `factor` is the owner and group of its block when the block's
/// total line carries them (then the row has no owner or group columns, in octal).
fn parse_row(line: &str, factor: Option<&(String, String)>) -> Option<Row> {
    let mut c = Cursor { rest: line };
    let first = c.field()?;
    let (perms, suffix) = if first.len() == 10 || first.len() == 11 {
        let (p, s) = split_suffix(first);
        if !rwx_ok(p) {
            return None;
        }
        (p.to_string(), s.to_string())
    } else {
        from_octal(first)?
    };
    let octal = !(first.len() == 10 || first.len() == 11);
    let given = match (octal, factor) {
        (true, Some((o, g))) => Some((o.clone(), g.clone())),
        _ => None,
    };
    let t = tail(&mut c, given)?;
    Some(Row { perms, suffix, links: t.links, owner: t.owner, group: t.group, size: t.size, date: t.date, time: t.time, name: t.name })
}

/// A row for Ultra: its permissions as printed, whatever they are.
fn parse_row_any(line: &str) -> Option<Row> {
    let mut c = Cursor { rest: line };
    let perms = c.field()?.to_string();
    let t = tail(&mut c, None)?;
    Some(Row { perms, suffix: String::new(), links: t.links, owner: t.owner, group: t.group, size: t.size, date: t.date, time: t.time, name: t.name })
}

/// The fields after the permissions. The owner and group are read from the line
/// unless `given` supplies them.
struct Tail {
    links: String,
    owner: String,
    group: String,
    size: String,
    date: String,
    time: String,
    name: String,
}

fn tail(c: &mut Cursor, given: Option<(String, String)>) -> Option<Tail> {
    let links = c.field()?.to_string();
    let (owner, group) = match given {
        Some((o, g)) => (o, g),
        None => (c.field()?.to_string(), c.field()?.to_string()),
    };
    let size = {
        let s = c.field()?;
        // A device prints `major, minor`: the comma ends the first field.
        if s.ends_with(',') {
            format!("{s} {}", c.field()?)
        } else {
            s.to_string()
        }
    };
    // Classic dates are `Mon D` then the time; `--time-style=long-iso` is one date token.
    let first = c.field()?;
    let (date, time) = if first.contains('-') {
        (first.to_string(), c.field()?.to_string())
    } else {
        let day = c.field()?;
        (format!("{first} {day}"), c.field()?.to_string())
    };
    let name = c.name()?.to_string();
    Some(Tail { links, owner, group, size, date, time, name })
}

/// A trailing `.` or `+` after the ten permission characters.
fn split_suffix(tok: &str) -> (&str, &str) {
    if tok.len() == 11 && (tok.ends_with('.') || tok.ends_with('+')) {
        (&tok[..10], &tok[10..])
    } else {
        (tok, "")
    }
}

/// Ten characters: a type letter, then `rwx` for owner, group and other, where the
/// x position of owner, group or other may also be `s`/`S` (owner, group) or
/// `t`/`T` (other). Anything else (a mandatory-lock `l`, an ACL sign) does not parse.
fn rwx_ok(p: &str) -> bool {
    if !p.is_ascii() || p.len() != 10 || !TYPES.contains(&p[..1]) {
        return false;
    }
    let b = p.as_bytes();
    let rw = |c: u8, ch: u8| c == ch || c == b'-';
    rw(b[1], b'r')
        && rw(b[2], b'w')
        && matches!(b[3], b'x' | b's' | b'S' | b'-')
        && rw(b[4], b'r')
        && rw(b[5], b'w')
        && matches!(b[6], b'x' | b's' | b'S' | b'-')
        && rw(b[7], b'r')
        && rw(b[8], b'w')
        && matches!(b[9], b'x' | b't' | b'T' | b'-')
}

// ── The octal permission rule ───────────────────────────────────────────────

/// `drwxrwxr-x` → `d775`; a special bit gives a fourth leading digit
/// (setuid 4, setgid 2, sticky 1): `-rwsr-xr-x` → `-4755`, `drwxrwxrwt` → `d1777`.
/// The three-digit form is used only when no special bit is set. `p` is valid.
fn to_octal(p: &str) -> String {
    let b = p.as_bytes();
    let triad = |r: u8, w: u8, x: u8| {
        let bit = |on: bool, v: u32| if on { v } else { 0 };
        bit(r == b'r', 4) + bit(w == b'w', 2) + bit(matches!(x, b'x' | b's' | b't'), 1)
    };
    let owner = triad(b[1], b[2], b[3]);
    let group = triad(b[4], b[5], b[6]);
    let other = triad(b[7], b[8], b[9]);
    let special = (u32::from(matches!(b[3], b's' | b'S')) * 4)
        + (u32::from(matches!(b[6], b's' | b'S')) * 2)
        + u32::from(matches!(b[9], b't' | b'T'));
    let digits = if special > 0 {
        format!("{special}{owner}{group}{other}")
    } else {
        format!("{owner}{group}{other}")
    };
    format!("{}{digits}", &p[..1])
}

/// The inverse of [`to_octal`] on a token of the form type, three or four octal
/// digits, and an optional `.` or `+`: the ten-character `rwx` form and the suffix.
fn from_octal(tok: &str) -> Option<(String, String)> {
    let (body, suffix) = match tok.strip_suffix(|c: char| c == '.' || c == '+') {
        Some(body) => (body, &tok[tok.len() - 1..]),
        None => (tok, ""),
    };
    let mut chars = body.chars();
    let kind = chars.next()?;
    if !TYPES.contains(kind) {
        return None;
    }
    let digits: Vec<u32> = chars.map(|c| c.to_digit(8)).collect::<Option<_>>()?;
    let (special, d) = match digits.len() {
        3 => (0, digits.as_slice()),
        4 => (digits[0], &digits[1..]),
        _ => return None,
    };
    let (o, g, t) = (d[0], d[1], d[2]);
    let rw = |v: u32, r: char, w: char| {
        let mut s = String::new();
        s.push(if v & 4 != 0 { r } else { '-' });
        s.push(if v & 2 != 0 { w } else { '-' });
        s
    };
    let x = |v: u32, sp: u32, set: char, unset: char, plain: char| match (special & sp != 0, v & 1 != 0) {
        (true, true) => set,
        (true, false) => unset,
        (false, true) => plain,
        (false, false) => '-',
    };
    let perms = format!(
        "{kind}{}{}{}{}{}{}",
        rw(o, 'r', 'w'),
        x(o, 4, 's', 'S', 'x'),
        rw(g, 'r', 'w'),
        x(g, 2, 's', 'S', 'x'),
        rw(t, 'r', 'w'),
        x(t, 1, 't', 'T', 'x'),
    );
    Some((perms, suffix.to_string()))
}

// ── Encoding ─────────────────────────────────────────────────────────────────

/// The owner and group every row of `rows` carries, when they are all the same.
fn common_owner(rows: &[&Row]) -> Option<(String, String)> {
    let first = rows.first()?;
    rows.iter()
        .all(|r| r.owner == first.owner && r.group == first.group)
        .then(|| (first.owner.clone(), first.group.clone()))
}

/// The Normal layout of a listing: the approved form of `rewrite.md` entry 2.
fn encode(pieces: &[Piece]) -> Vec<String> {
    let mut out = Vec::with_capacity(pieces.len());
    let mut i = 0;
    while i < pieces.len() {
        match &pieces[i] {
            Piece::Other { text, .. } => {
                out.push(text.clone());
                i += 1;
            }
            Piece::Total { count, .. } => {
                let mut j = i + 1;
                let mut block: Vec<&Row> = Vec::new();
                while let Some(Piece::Row { row, .. }) = pieces.get(j) {
                    block.push(row);
                    j += 1;
                }
                match common_owner(&block) {
                    Some((owner, group)) => out.push(format!("total {count} | owner {owner}:{group}")),
                    None => out.push(format!("total {count}")),
                }
                let factored = common_owner(&block).is_some();
                out.extend(block.iter().map(|r| encode_row(r, factored)));
                i = j;
            }
            Piece::Row { row, .. } => {
                out.push(encode_row(row, false));
                i += 1;
            }
        }
    }
    out
}

fn encode_row(r: &Row, factored: bool) -> String {
    let mut out = format!("{}{}", to_octal(&r.perms), r.suffix);
    out.push(' ');
    out.push_str(&r.links);
    if !factored {
        out.push(' ');
        out.push_str(&r.owner);
        out.push(' ');
        out.push_str(&r.group);
    }
    for field in [&r.size, &r.date, &r.time] {
        out.push(' ');
        out.push_str(field);
    }
    out.push(' ');
    out.push_str(&r.name);
    out
}

// ── Ultra and facts ──────────────────────────────────────────────────────────

/// A byte count in human units: `812`, `1.2K`, `8K`, `64M`.
fn human(bytes: u64) -> String {
    if bytes < 1024 {
        return bytes.to_string();
    }
    let mut value = bytes as f64 / 1024.0;
    for unit in ["K", "M", "G", "T"] {
        if value < 1024.0 || unit == "T" {
            return if value < 10.0 { format!("{value:.1}{unit}") } else { format!("{value:.0}{unit}") };
        }
        value /= 1024.0;
    }
    unreachable!("the loop returns at the last unit")
}

/// How the Ultra separates its entries (T-300 #7): two spaces, unless a name holds two spaces;
/// then ` | `, unless a name holds that too; then one entry per line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sep {
    Two,
    Bar,
    Lines,
}

impl Sep {
    fn text(self) -> &'static str {
        match self {
            Sep::Two => "  ",
            Sep::Bar => " | ",
            Sep::Lines => "\n",
        }
    }
}

fn separator(rows: &[&Row]) -> Sep {
    let any = |needle: &str| rows.iter().any(|r| r.name.contains(needle));
    if !any("  ") {
        Sep::Two
    } else if !any(" | ") {
        Sep::Bar
    } else {
        Sep::Lines
    }
}

/// The blocks of a listing: each `dir:` heading (`ls -R`) with the rows under it; a listing
/// without headings is one block with no heading.
fn blocks(lines: &[String]) -> Vec<(Option<String>, Vec<Row>)> {
    let mut out: Vec<(Option<String>, Vec<Row>)> = Vec::new();
    for line in lines {
        if is_row_start(line) {
            if let Some(row) = parse_row_any(line) {
                if out.is_empty() {
                    out.push((None, Vec::new()));
                }
                out.last_mut().expect("a block").1.push(row);
            }
        } else if line.ends_with(':') && !line.starts_with("total ") {
            out.push((Some(line.clone()), Vec::new()));
        }
    }
    out
}

/// The Ultra of a listing: one line per block (a single line when there are no headings).
fn ultra_lines(lines: &[String]) -> Vec<String> {
    let blocks = blocks(lines);
    let all: Vec<&Row> = blocks.iter().flat_map(|(_, rows)| rows.iter()).collect();
    let sep = separator(&all);
    let mut out = Vec::new();
    if blocks.is_empty() && !lines.iter().any(|l| is_unreadable(l)) {
        out.push("empty".to_string());
    }
    for (heading, rows) in &blocks {
        let refs: Vec<&Row> = rows.iter().collect();
        let parts = block_parts(&refs);
        if parts.is_empty() {
            out.push(match heading {
                Some(h) => format!("{h} empty"),
                None => "empty".to_string(),
            });
        } else if sep == Sep::Lines {
            if let Some(h) = heading {
                out.push(h.clone());
            }
            out.extend(parts);
        } else {
            let joined = parts.join(sep.text());
            out.push(match heading {
                Some(h) => format!("{h} {joined}"),
                None => joined,
            });
        }
    }
    // A line that is neither a row, a total, a heading nor blank is kept as it is (T-301).
    out.extend(lines.iter().filter(|l| is_unreadable(l)).cloned());
    out
}

/// A line Ultra cannot read as a row, a total or a heading, and that is not blank.
fn is_unreadable(line: &str) -> bool {
    !(line.trim().is_empty()
        || line.starts_with("total ")
        || line.ends_with(':')
        || (is_row_start(line) && parse_row_any(line).is_some()))
}

/// The entries of one block: directories as `name/ (N)`, then the other entries as `name size`
/// (a symlink as `name -> target`, with no size: the link's own size is not the target's), at
/// most 40, then `+N` and `+N hidden`. Empty when the block has no entry.
fn block_parts(rows: &[&Row]) -> Vec<String> {
    let hidden = rows
        .iter()
        .filter(|e| e.name.starts_with('.') && e.name != "." && e.name != "..")
        .count();
    // `.` and `..` are links, not entries: they are left out, not counted as hidden.
    let shown: Vec<&&Row> = rows
        .iter()
        .filter(|e| e.name != "." && e.name != ".." && !e.name.starts_with('.'))
        .collect();
    let mut parts: Vec<String> = Vec::new();
    for e in shown.iter().filter(|e| e.perms.starts_with('d')) {
        let links: usize = e.links.parse().unwrap_or(2);
        parts.push(format!("{}/ ({})", e.name, links.saturating_sub(2)));
    }
    for e in shown.iter().filter(|e| !e.perms.starts_with('d')) {
        if e.perms.starts_with('l') {
            parts.push(e.name.clone());
            continue;
        }
        let size = match e.size.parse::<u64>() {
            Ok(n) => human(n),
            Err(_) => e.size.clone(),
        };
        parts.push(format!("{} {size}", e.name));
    }
    let more = parts.len().saturating_sub(ULTRA_ENTRIES);
    parts.truncate(ULTRA_ENTRIES);
    if more > 0 {
        parts.push(format!("+{more}"));
    }
    if hidden > 0 {
        parts.push(format!("+{hidden} hidden"));
    }
    parts
}

/// The facts of a listing in its canonical form: the total count, and each row's
/// permissions in `rwx` form with its owner and group, whatever the layout. The
/// layout is undone by the parser, so Normal must give the same facts as the raw.
fn facts_of(pieces: &[Piece]) -> Facts {
    pieces
        .iter()
        .map(|p| match p {
            Piece::Total { idx, count, .. } => format!("{idx}|total {count}"),
            Piece::Row { idx, row } => format!(
                "{idx}|{}{}|{}|{}|{}|{}|{}|{}|{}",
                row.perms, row.suffix, row.links, row.owner, row.group, row.size, row.date, row.time, row.name
            ),
            Piece::Other { idx, text } => format!("{idx}|{text}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategies::normal::bytes;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    const SAMPLE: &[&str] = &[
        "total 24",
        "drwxr-xr-x  5 thanh  staff   160 Nov 27 10:57 src",
        "drwxr-xr-x  3 thanh  staff    96 Nov 27 10:57 .hidden",
        "-rw-r--r--  1 thanh  staff  1234 Nov 27 10:57 Cargo.toml",
        "-rw-r--r--  1 thanh  staff  8421 Nov 27 10:57 README.md",
        "-rw-r--r--  1 thanh  staff   100 Nov 27 10:57 my  double  name.txt",
    ];

    fn pieces_of(lines: &[&str]) -> Vec<Piece> {
        parse(&v(lines)).unwrap().pieces.unwrap()
    }

    #[test]
    fn a_line_the_parser_cannot_read_is_kept_verbatim_in_ultra() {
        // T-301: the continuation line `name.txt` of a wrapped name is not a row; Ultra keeps it.
        let raw = v(&[
            "total 16",
            "-rw-rw-r-- 1 thanh thanh   10 Dec  1 10:00 fine.txt",
            "-rw-rw-r-- 1 thanh thanh   10 Dec  1 10:00 odd",
            "name.txt",
        ]);
        let ultra = LsListing.ultra(&LsListing.parse("ls -la", &raw).unwrap());
        assert_eq!(ultra, v(&["fine.txt 10  odd 10", "name.txt"]));
    }

    #[test]
    fn a_name_with_double_spaces_is_kept_byte_for_byte() {
        let normal = LsListing.normal(&parse(&v(SAMPLE)).unwrap());
        assert_eq!(normal.last().unwrap(), "-644 1 100 Nov 27 10:57 my  double  name.txt");
    }

    #[test]
    fn the_common_owner_is_printed_once_on_the_total_line() {
        let normal = LsListing.normal(&parse(&v(SAMPLE)).unwrap());
        assert_eq!(normal[0], "total 24 | owner thanh:staff");
        assert_eq!(normal[1], "d755 5 160 Nov 27 10:57 src");
    }

    #[test]
    fn differing_owners_are_not_factored() {
        let lines = [
            "total 8",
            "-rw-r--r-- 1 alice staff 10 Dec 1 10:00 a",
            "-rw-r--r-- 1 bob staff 10 Dec 1 10:00 b",
        ];
        let normal = LsListing.normal(&parse(&v(&lines)).unwrap());
        assert_eq!(normal[0], "total 8");
        assert_eq!(normal[1], "-644 1 alice staff 10 Dec 1 10:00 a");
    }

    #[test]
    fn ultra_lists_directories_first_with_subdirectory_counts_and_files_with_sizes() {
        let l = parse(&v(SAMPLE)).unwrap();
        assert_eq!(
            LsListing.ultra(&l),
            // A name holds two spaces, so the entries are ` | `-separated (T-300 #7).
            v(&["src/ (3) | Cargo.toml 1.2K | README.md 8.2K | my  double  name.txt 100 | +1 hidden"])
        );
    }

    #[test]
    fn an_empty_directory_is_one_word_in_ultra() {
        let l = parse(&v(&["total 0"])).unwrap();
        assert_eq!(LsListing.ultra(&l), v(&["empty"]));
    }

    #[test]
    fn a_row_of_another_shape_is_not_parsed() {
        assert!(parse(&v(&["hello world"])).is_none());
    }

    #[test]
    fn an_unparsable_row_makes_the_listing_padding_only() {
        let lines = v(&["total 3", "-rwxrwxrwq 1 a b 1 Dec  1 10:00 x"]);
        let l = parse(&lines).unwrap();
        assert!(l.pieces.is_none());
        assert_eq!(LsListing.normal(&l), column_collapse(&lines).unwrap());
    }

    #[test]
    fn octal_rule_covers_the_special_bits() {
        assert_eq!(to_octal("drwxrwxr-x"), "d775");
        assert_eq!(to_octal("-rwsr-xr-x"), "-4755");
        assert_eq!(to_octal("-rwSr--r--"), "-4644");
        assert_eq!(to_octal("drwxrwxrwt"), "d1777");
        assert_eq!(to_octal("drwxrwxrwT"), "d1776");
        assert_eq!(from_octal("-4644").unwrap().0, "-rwSr--r--");
        assert_eq!(from_octal("d1777").unwrap().0, "drwxrwxrwt");
        assert_eq!(from_octal("-664.").unwrap(), ("-rw-rw-r--".to_string(), ".".to_string()));
    }

    #[test]
    fn a_device_size_is_one_field() {
        let p = pieces_of(&["crw-rw-rw- 1 root tty 5,   1 Dec  1 09:12 console"]);
        match &p[0] {
            Piece::Row { row, .. } => assert_eq!(row.size, "5, 1"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn human_units() {
        assert_eq!(human(812), "812");
        assert_eq!(human(1234), "1.2K");
        assert_eq!(human(8421), "8.2K");
        assert_eq!(human(68350), "67K");
        assert_eq!(human(3 * 1024 * 1024 * 1024), "3.0G");
    }

    #[test]
    fn only_long_listings_match() {
        assert!(LsListing.matches("ls -la"));
        assert!(LsListing.matches("ls -lh src"));
        assert!(!LsListing.matches("ls"));
        assert!(!LsListing.matches("ls --color=auto"));
    }

    #[test]
    fn render_is_never_larger_than_the_input() {
        let raw = v(SAMPLE);
        for level in [Level::Normal, Level::Ultra] {
            let out = for_command("ls -la").unwrap().render("ls -la", &raw, level).unwrap();
            let raw_bytes: usize = bytes(&raw);
            let out_bytes: usize = bytes(&out);
            assert!(out_bytes <= raw_bytes, "{level:?}");
        }
    }
}
