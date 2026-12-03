//! The column rule of Normal mode for tables (T-259, moved to the rewrite
//! families by T-270). Whitespace-padded tables (ls, ps, docker ps, kubectl get,
//! and the gh/aws/gcloud/az text tables) lose their padding between the leading
//! cells; the LAST cell (file name, COMMAND, MESSAGE) is copied byte for byte.
//!
//! `column_collapse` is a pure function: it returns `None` unless it can show that
//! every value and its order are kept. The listing families call it for their
//! Normal form; the generic renderer no longer runs column steps: families call it directly.

use std::collections::BTreeMap;

// ── (a) column-space collapse ───────────────────────────────────────────────

/// The cells of one line: pieces between runs of two or more spaces, trimmed.
/// A single space inside a cell (`Nov 27 10:57`) is part of the cell.
pub fn space_cells(line: &str) -> Vec<&str> {
    line.split("  ")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect()
}

/// Every character that is not whitespace, in order. Two lines with the same
/// value here carry the same values in the same order.
pub fn no_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// True for a repeat tag `text  [×N]` that `normal::apply` wrote. The tag is not
/// a table row: splitting it would rejoin it as `text [×N]`, which no longer
/// decodes, so tag lines always stay raw.
pub fn is_run_tag(line: &str) -> bool {
    let marker = "  [×";
    line.strip_suffix(']')
        .and_then(|body| body.rfind(marker).map(|i| body[i + marker.len()..].parse::<usize>().is_ok()))
        .unwrap_or(false)
}

/// Split `line` after its first `max_cells - 1` runs of two or more spaces.
/// Returns those leading cells and the tail: everything after the last of those
/// runs, byte for byte, padding and double spaces inside it included. `None`
/// when the line has fewer runs than that, or nothing is left for the tail.
pub fn head_and_tail(line: &str, max_cells: usize) -> Option<(Vec<&str>, &str)> {
    let mut rest = line.trim_start();
    let mut head = Vec::with_capacity(max_cells.saturating_sub(1));
    while head.len() + 1 < max_cells {
        let at = rest.find("  ")?;
        head.push(&rest[..at]);
        rest = rest[at..].trim_start_matches(' ');
    }
    (!rest.is_empty()).then_some((head, rest))
}

/// (a) Rebuild each tabular line as its leading cells joined by one space, then
/// its tail copied verbatim. A line is rebuilt when it has at least as many
/// cells as the most common count among the input's multi-cell lines. Other
/// lines (a `total` line, or a row with an empty column) stay raw. `None` when no
/// line changes or the proof fails.
///
/// The split takes at most `modal - 1` runs, so the tail is the last column and
/// its own double spaces are never rewritten. Proof, per changed line: the tail
/// is the input's tail exactly, and the non-whitespace text is unchanged.
pub fn column_collapse(lines: &[String]) -> Option<Vec<String>> {
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    for line in lines {
        let n = space_cells(line).len();
        if n >= 2 && !is_run_tag(line) {
            *counts.entry(n).or_insert(0) += 1;
        }
    }
    let modal = counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(n, _)| *n)?;

    // Where each row's tail starts, as a byte offset in the line. A real last
    // column starts at one offset on every row of its table, so a row whose
    // split lands elsewhere has misread its padding: it stays raw.
    let mut starts: BTreeMap<usize, usize> = BTreeMap::new();
    for line in lines {
        if is_run_tag(line) || space_cells(line).len() < modal {
            continue;
        }
        if let Some((_, tail)) = head_and_tail(line, modal) {
            *starts.entry(line.len() - tail.len()).or_insert(0) += 1;
        }
    }
    let column_start = starts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(at, _)| *at)?;

    let out: Vec<String> = lines
        .iter()
        .map(|line| {
            if is_run_tag(line) || space_cells(line).len() < modal {
                return line.clone();
            }
            match head_and_tail(line, modal) {
                Some((head, tail)) if line.len() - tail.len() == column_start => {
                    format!("{} {}", head.join(" "), tail)
                }
                _ => line.clone(),
            }
        })
        .collect();
    if out == lines {
        return None;
    }
    let oracle = lines.iter().zip(&out).all(|(i, o)| keeps_values(i, o, modal));
    let shorter = out.iter().map(String::len).sum::<usize>() <= lines.iter().map(String::len).sum::<usize>();
    (oracle && shorter).then_some(out)
}

/// The per-line proof for `column_collapse`: an unchanged line passes. A changed
/// line must end with exactly the input's tail, and keep its non-whitespace text.
pub fn keeps_values(input: &str, output: &str, modal: usize) -> bool {
    if input == output {
        return true;
    }
    let Some((_, tail)) = head_and_tail(input, modal) else {
        return false;
    };
    output.ends_with(tail) && no_ws(input) == no_ws(output)
}


/// A number as a tool prints it: `21.3`, or `21,3` where the locale uses a decimal
/// comma (`df -h` prints `3,2G` there).
pub fn decimal(s: &str) -> Option<f64> {
    s.replace(',', ".").parse().ok()
}

/// A test-tool duration in seconds, `0.012s`: a number with an `s` after it. The one check
/// for the seconds unit of the test and build families (T-298).
pub fn is_seconds(s: &str) -> bool {
    s.strip_suffix('s').is_some_and(|n| n.parse::<f64>().is_ok())
}

/// A time as cargo and the test tools print it: `0.14s` (`is_seconds`), or cargo's minutes form
/// `4m 05s` once a build passes a minute (T-304: the `Finished` line of cargo test, build and
/// clippy). The text is kept as printed; hours are not a form cargo's `Finished` line has here.
pub fn is_elapsed(s: &str) -> bool {
    elapsed_seconds(s).is_some()
}

/// The seconds of a time `is_elapsed` accepts: `0.14s` → 0.14, `1m 02s` → 62, `61.07s (0:01:01)` → 61.07.
/// The one conversion for every family that adds up cargo or test times (T-305).
pub fn elapsed_seconds(s: &str) -> Option<f64> {
    if is_seconds(s) {
        return s.strip_suffix('s')?.parse().ok();
    }
    // pytest's form from a minute on: `61.07s (0:01:01)`, the seconds then the clock.
    if let Some((secs, clock)) = s.split_once(" (") {
        let clock_ok = clock.strip_suffix(')').is_some_and(is_clock_text);
        return (clock_ok && is_seconds(secs)).then(|| secs.strip_suffix('s')?.parse().ok()).flatten();
    }
    let (mins, rest) = s.split_once("m ")?;
    let secs = rest.strip_suffix('s')?;
    if !(is_digits(mins) && secs.len() == 2 && is_digits(secs)) {
        return None;
    }
    Some(mins.parse::<f64>().ok()? * 60.0 + secs.parse::<f64>().ok()?)
}

/// `H:MM:SS` with any number of hour digits: the clock of a `timedelta`, as pytest prints it.
fn is_clock_text(c: &str) -> bool {
    let parts: Vec<&str> = c.split(':').collect();
    matches!(parts.as_slice(), [h, m, s] if is_digits(h) && m.len() == 2 && is_digits(m) && s.len() == 2 && is_digits(s))
}

/// `HH:MM:SS` with the digits in place: a clock time, as `journalctl` and `git blame` print it
/// (T-298: one copy, here).
pub fn is_clock(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 8 && b[2] == b':' && b[5] == b':' && [0, 1, 3, 4, 6, 7].iter().all(|&i| b[i].is_ascii_digit())
}

/// `YYYY-MM-DD` with the digits in place: an ISO date (T-298: one copy, here).
pub fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|&i| b[i].is_ascii_digit())
}

/// Splits `line` after its first `n` whitespace-separated fields: those fields, and
/// the rest of the line with its leading padding removed, byte for byte. `None`
/// when the line has fewer than `n` fields or nothing after them.
pub fn split_fields(line: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let (fields, tail) = split_fields_allow_empty(line, n)?;
    (!tail.is_empty()).then_some((fields, tail))
}

/// As `split_fields`, but an empty rest is accepted: the last cell may be empty (`ps` prints
/// a row with an empty COMMAND for a process without a command line).
pub fn split_fields_allow_empty(line: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let mut rest = line;
    let mut fields = Vec::with_capacity(n);
    for _ in 0..n {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        // The last field of a line may run to its end (the line was cleaned of trailing spaces).
        let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
        fields.push(&trimmed[..end]);
        rest = &trimmed[end..];
    }
    Some((fields, rest.trim_start()))
}

/// `text` cut to `max` characters, with `…` after the cut when it was longer (T-301 #3: a cut is
/// always marked). The one cut of the rewriters: a command, a name, a summary cell.
pub fn elide(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}…")
}

/// The packages an Ultra listing names one by one before its `+N more` marker (dpkg's installed
/// packages, apt's manual packages): one cap for every package list.
pub const ULTRA_LIST_CAP: usize = 40;

/// `1 line`, `3 lines`: a count with its noun, the singular for one (T-301 #11). The one place
/// for count nouns: every count phrase of an Ultra goes through it.
pub fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The line of a padded table for these cells: every cell but the last padded to its column's
/// width (left-aligned), one space after it; the last cell as it is (rewrite.md entries 7 and 24).
pub fn pad_row(cells: &[String], widths: &[usize]) -> String {
    let last = cells.len().saturating_sub(1);
    let mut out = String::new();
    for (i, c) in cells.iter().enumerate() {
        if i < last {
            out.push_str(&format!("{c:<w$} ", w = widths[i]));
        } else {
            out.push_str(c);
        }
    }
    out
}

/// The cut marker of an Ultra list, `+12 more`, for the rows, paths, keys or lines an Ultra
/// does not name. The one spelling of "more" (T-298); a caller adds its own separator.
pub fn more_marker(n: usize) -> String {
    format!("+{n} more")
}

/// `+N` then the counted noun: `+1 more file`, `+3 more files`, `+1 older commit` (T-298: the one
/// spelling of a counted cut marker; `more_marker` is the `+N more` form).
pub fn more_counted(n: usize, one: &str, many: &str) -> String {
    format!("+{}", counted(n, one, many))
}

/// One or more ASCII digits and nothing else: a count, a column number, a pid (T-298: the one
/// check; the families used to repeat it).
pub fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The columns of a table header: a column name runs to the next gap of two or
/// more spaces (`CONTAINER ID` is one column), and its byte offset is kept.
pub fn header_columns(header: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    let bytes = header.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b' ' {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while end < bytes.len() {
            if bytes[end] == b' ' && bytes.get(end + 1) == Some(&b' ') {
                break;
            }
            end += 1;
        }
        out.push((header[start..end].trim().to_string(), start));
        i = end;
    }
    out
}

/// The TAB layout of a padded table (rewrite.md entry 11, T-285): the header's column
/// positions (in display columns, T-301 #10: a wide character takes two) cut each line into
/// cells; each cell is right-trimmed; the cells are joined by one TAB, an empty cell staying
/// empty between its two TABs.
///
/// The positions are not written out, so they must be recomputable from the cells:
/// column `i` starts `max(min_width, widest(i) + gap)` after column `i - 1`, where
/// `widest(i)` is the widest cell of column `i`, header included, in display columns (the
/// tabwriter rule of the printer: a column is at least `min_width` wide, and its text plus
/// `gap`). The function checks the header against that rule and rebuilds every line from its
/// cells at the predicted positions. `None` (the lines stay as they are) unless every line
/// rebuilds to itself, trailing spaces aside; also `None` for a TAB in the input, a row
/// that ends before the last column, and a cut inside a run of text.
pub fn tab_layout(lines: &[String], min_width: usize, gap: usize) -> Option<Vec<String>> {
    let header = lines.first()?;
    // The header positions are byte offsets from `header_columns`: ASCII, so they are display columns.
    if !header.is_ascii() {
        return None;
    }
    let cols = header_columns(header);
    if cols.len() < 2 {
        return None;
    }
    let starts: Vec<usize> = cols.iter().map(|(_, at)| *at).collect();
    let last = starts.len() - 1;
    let mut rows: Vec<Vec<String>> = Vec::with_capacity(lines.len());
    for line in lines {
        if line.contains('\t') || row_width(line) <= starts[last] {
            return None;
        }
        for &at in &starts[1..] {
            // A gap is a space on one side of the position: a text run that crosses it is no cut.
            if covering(line, at - 1) != Some(' ') && covering(line, at) != Some(' ') {
                return None;
            }
        }
        rows.push((0..starts.len()).map(|i| cell_at(line, starts[i], starts.get(i + 1).copied()).to_string()).collect());
    }

    let mut widths = vec![0usize; starts.len()];
    for cells in &rows {
        for (i, cell) in cells[..last].iter().enumerate() {
            widths[i] = widths[i].max(row_width(cell));
        }
    }
    let mut predicted = vec![0usize];
    for w in &widths[..last] {
        predicted.push(predicted.last()? + (w + gap).max(min_width));
    }
    if predicted != starts {
        return None;
    }

    // The proof: the cells at the predicted positions give every line back.
    for (line, cells) in lines.iter().zip(&rows) {
        let mut rebuilt = String::new();
        let mut col = 0;
        for (cell, at) in cells.iter().zip(&predicted) {
            while col < *at {
                rebuilt.push(' ');
                col += 1;
            }
            rebuilt.push_str(cell);
            col += row_width(cell);
        }
        if rebuilt.trim_end() != line.trim_end() {
            return None;
        }
    }
    Some(rows.iter().map(|cells| cells.join("\t")).collect())
}

/// The character that covers display column `col` of `row` (a wide character covers two
/// columns), or `None` past the end of the row.
fn covering(row: &str, col: usize) -> Option<char> {
    let mut x = 0;
    for c in row.chars() {
        let w = display_width(c);
        if col < x + w {
            return Some(c);
        }
        x += w;
    }
    None
}

/// The display width of a character: two columns for the East Asian wide and fullwidth
/// characters (CJK, Hangul, fullwidth forms, emoji), one for the rest. Docker aligns its
/// tables by display width, so a CJK character before a column takes two of its columns.
pub fn display_width(c: char) -> usize {
    let u = c as u32;
    let wide = matches!(
        u,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    );
    if wide {
        2
    } else {
        1
    }
}

/// The display width of a row.
pub fn row_width(row: &str) -> usize {
    row.chars().map(display_width).sum()
}

/// The cell of a row for the column that starts at display column `start` and ends where the
/// next column starts (or at the end of the row for the last column). The header positions
/// (`header_columns`, ASCII) are display columns, the same as `tab_layout` reads them; docker
/// and kubectl align their columns by display width (T-300 #1).
pub fn cell_at(row: &str, start: usize, next: Option<usize>) -> &str {
    // The byte of the first character that starts at or after display column `col`.
    let byte_at = |col: usize| {
        let mut x = 0;
        for (at, c) in row.char_indices() {
            if x >= col {
                return at;
            }
            x += display_width(c);
        }
        row.len()
    };
    let from = byte_at(start);
    let to = next.map_or(row.len(), byte_at);
    row[from..to.max(from)].trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;
    use crate::strategies::normal::bytes;

    use crate::rewrite::testutil::v;

    const LS_LA: &str = include_str!("../../bench/fixtures/ls_la.txt");
    const PS_AUX: &str = include_str!("../../bench/fixtures/ps_aux.txt");
    const KUBECTL_PODS: &str = include_str!("../../bench/fixtures/kubectl_pods.txt");
    const DOCKER_LOGS: &str = include_str!("../../bench/fixtures/docker_logs.txt");

    // ── (a) column collapse ─────────────────────────────────────────────────

    #[test]
    fn padded_columns_lose_their_padding_and_keep_every_cell() {
        // COMMAND starts at column 23 on every row, as a real table does.
        let input = v(&[
            "USER        PID  %CPU  COMMAND",
            "root          1  0.0   /sbin/init",
            "thanh      2048  1.5   bash -l",
        ]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[0], "USER PID %CPU COMMAND");
        assert_eq!(out[1], "root 1 0.0 /sbin/init");
        assert_eq!(out[2], "thanh 2048 1.5 bash -l");
    }

    #[test]
    fn a_single_space_inside_a_cell_is_part_of_the_cell() {
        assert_eq!(space_cells("-rw-r--r--  1 thanh  Nov 27 10:57  file.md"), vec![
            "-rw-r--r--", "1 thanh", "Nov 27 10:57", "file.md"
        ]);
    }

    #[test]
    fn lines_with_another_cell_count_stay_exactly_as_they_were() {
        // `total 3217` is one cell (a single space does not split), the rows
        // have four: the total line is not in the modal count and stays raw.
        let input = v(&["total 3217", "a    b  c  d", "e    f  g  h"]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[0], "total 3217");
        assert_eq!(out[1], "a b c d");
    }

    #[test]
    fn a_row_with_an_empty_column_is_not_rewritten() {
        // The middle column is empty in row 2: it has three cells, not four.
        let input = v(&["A  B  C  D", "1  2  3  4", "9  8  7"]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[2], "9  8  7", "the short row keeps its exact spacing");
    }

    #[test]
    fn a_tab_inside_a_value_is_kept_as_it_was() {
        // The tab is part of the value, so it survives; only the padding goes.
        let out = column_collapse(&v(&["a\tb  c", "d    e"])).unwrap();
        assert_eq!(out, v(&["a\tb c", "d e"]));
    }

    #[test]
    fn prose_without_columns_is_left_alone() {
        assert_eq!(column_collapse(&v(&["just some words here", "and more"])), None);
    }

    #[test]
    fn a_double_space_inside_the_last_column_is_copied_verbatim() {
        // (i) ls -l: the file name is the last column and holds two double spaces.
        let input = v(&[
            "-rw-r--r--  1 thanh  staff  100  Nov 27  a.txt",
            "-rw-r--r--  1 thanh  staff  100  Nov 27  b.txt",
            "-rw-r--r--  1 thanh  staff  100  Nov 27  my  double  name.txt",
        ]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[0], "-rw-r--r-- 1 thanh staff 100 Nov 27 a.txt");
        assert_eq!(out[2], "-rw-r--r-- 1 thanh staff 100 Nov 27 my  double  name.txt");
    }

    #[test]
    fn a_command_with_double_spaces_in_an_argument_keeps_its_tail_byte_for_byte() {
        // (ii) ps: COMMAND is the last column, preceded by a padding run.
        let input = v(&[
            "USER        PID  %CPU  COMMAND",
            "thanh      2048   1.5  bash -c  echo  hi",
            "root          1   0.0  /sbin/init",
        ]);
        let out = column_collapse(&input).unwrap();
        assert!(out[1].ends_with("bash -c  echo  hi"), "{}", out[1]);
        assert_eq!(out[0], "USER PID %CPU COMMAND");
        assert!(keeps_values(&input[1], &out[1], 4));
    }

    #[test]
    fn a_message_with_double_spaces_is_kept_byte_for_byte_in_kubectl_events() {
        // (iii) kubectl events: MESSAGE is the last column. The ordinary rows set
        // the modal count (five cells); the one row whose message has double
        // spaces has more, and its message is copied byte for byte.
        let input = v(&[
            "LAST SEEN   TYPE     REASON    OBJECT       MESSAGE",
            "2m          Normal   Pulled    pod/api-0    Image pulled",
            "3m          Normal   Started   pod/web-1    Created container",
            "5m          Warning  BackOff   pod/web-1    Back-off  restarting  failed",
        ]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[1], "2m Normal Pulled pod/api-0 Image pulled");
        assert!(out[3].ends_with("Back-off  restarting  failed"), "{}", out[3]);
    }

    #[test]
    fn repeat_tag_lines_are_never_rewritten() {
        // `text  [×N]` from normal::apply must reach the decoder unchanged, even
        // when it has as many cells as the table.
        let input = v(&["A  B  C", "1  2  3", "x  y  z  [×7]"]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[2], "x  y  z  [×7]");
    }

    #[test]
    fn a_row_whose_tail_starts_elsewhere_stays_raw() {
        // The third row's single-spaced `1 thanh staff` leaves its name's own
        // double spaces among the separators. Its tail starts at another column
        // than the other rows', so the row is left exactly as it was.
        let input = v(&[
            "-rw-r--r--  1 thanh  staff  100  Nov 27  a.txt",
            "-rw-r--r--  1 thanh  staff  100  Nov 27  b.txt",
            "-rw-r--r--  1 thanh staff  100  Nov 27  my  double  name.txt",
        ]);
        let out = column_collapse(&input).unwrap();
        assert_eq!(out[0], "-rw-r--r-- 1 thanh staff 100 Nov 27 a.txt");
        assert_eq!(out[2], input[2]);
    }

    /// The oracle on a whole fixture: same line count, and per line the same
    /// non-whitespace text in the same order.
    fn oracle_holds(input: &[String], out: &[String]) -> bool {
        input.len() == out.len() && input.iter().zip(out).all(|(i, o)| no_ws(i) == no_ws(o))
    }

    #[test]
    fn ls_fixture_keeps_every_value_in_order() {
        let input = text_lines(LS_LA);
        let out = column_collapse(&input).expect("ls -la fixture is a table");
        assert!(oracle_holds(&input, &out));
    }

    #[test]
    fn ps_fixture_keeps_every_value_in_order() {
        let input = text_lines(PS_AUX);
        let out = column_collapse(&input).expect("ps aux fixture is a table");
        assert!(oracle_holds(&input, &out));
    }

    #[test]
    fn kubectl_fixture_keeps_every_value_in_order() {
        let input = text_lines(KUBECTL_PODS);
        let out = column_collapse(&input).expect("kubectl fixture is a table");
        assert!(oracle_holds(&input, &out));
    }

    /// T-304: a time as cargo and the test tools print it: seconds, or cargo's minutes form.
    #[test]
    fn a_duration_is_seconds_or_cargos_minutes_form() {
        for ok in ["0.14s", "65.30s", "4m 05s", "1m 00s", "12m 59s", "61.07s (0:01:01)", "3700.00s (1:01:40)"] {
            assert!(is_elapsed(ok), "{ok} is a duration");
        }
        for bad in ["4m 5s", "4m 05", "m 05s", "4m05s", "4m 05s (x)", "1h 2m 03s", "", "s", "4m 05.00s", "61.07s (1:2:03)", "61.07s (0:01:01"] {
            assert!(!is_elapsed(bad), "{bad} is not a duration");
        }
    }

    /// T-305: the seconds of each form, so a minutes time adds up as minutes (1m 02s is 62 s, not 0 s).
    #[test]
    fn elapsed_seconds_reads_every_form_as_seconds() {
        assert_eq!(elapsed_seconds("0.14s"), Some(0.14));
        assert_eq!(elapsed_seconds("1m 02s"), Some(62.0));
        assert_eq!(elapsed_seconds("4m 05s"), Some(245.0));
        assert_eq!(elapsed_seconds("59.99s"), Some(59.99));
        assert_eq!(elapsed_seconds("61.07s (0:01:01)"), Some(61.07));
        assert_eq!(elapsed_seconds("4m 5s"), None);
    }

    #[test]
    fn column_output_is_never_longer_than_its_input() {
        for text in [LS_LA, PS_AUX, KUBECTL_PODS, DOCKER_LOGS] {
            let input = text_lines(text);
            if let Some(out) = column_collapse(&input) {
                let raw: usize = bytes(&input);
                let lean: usize = bytes(&out);
                assert!(lean <= raw, "{lean} > {raw}");
            }
        }
    }
}
