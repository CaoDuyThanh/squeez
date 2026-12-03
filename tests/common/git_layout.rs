#![allow(dead_code)]
//! Helpers for the layout of `git log` and `git show` (rewrite.md entries 8, 13 and 14):
//! `restore` undoes the Normal layout back to medium output, byte for byte.

/// Day of the week by Zeller's congruence (0 = Saturday in its formula), written
/// apart from the family's own function so that the two check each other.
pub fn weekday_of(year: i32, month: i32, day: i32) -> &'static str {
    let (y, m) = if month < 3 { (year - 1, month + 12) } else { (year, month) };
    let k = y % 100;
    let j = y / 100;
    let h = (day + (13 * (m + 1)) / 5 + k + k / 4 + j / 4 + 5 * j).rem_euclid(7);
    ["Sat", "Sun", "Mon", "Tue", "Wed", "Thu", "Fri"][h as usize]
}

/// Panics with the first line where `back` and `raw` differ.
pub fn assert_same_lines(name: &str, back: &[String], raw: &[String]) {
    let first = (0..back.len().max(raw.len())).find(|&i| back.get(i) != raw.get(i));
    if let Some(i) = first {
        panic!("{name}: line {i} restored {:?}, original {:?}", back.get(i), raw.get(i));
    }
}

/// Restores the original medium output from option B text, byte for byte:
/// - the weekday is recomputed from the date (`weekday_of`);
/// - the email and timezone come from the header line, or from a commit's own
///   `author ... | tz ...` line;
/// - a message line gets its four spaces back (two spaces in the layout);
/// - a blank message line is `    `, and a blank line that no indented line
///   follows is the separator between commits (or the one before `--stat`).
///   git strips trailing blank lines from a message, so the last line of a message
///   is never blank: a blank run followed by an indented line is always inside the
///   message, and a blank run followed by a hash line (or a `--stat` line, which has
///   one leading space) is a separator.
pub fn restore(normal: &[String]) -> Vec<String> {
    let parts = |s: &str| -> (String, String, String) {
        let mut name = String::new();
        let mut email = String::new();
        let mut zone = String::new();
        for part in s.split(" | ") {
            if let Some(who) = part.strip_prefix("author ") {
                let who = who.strip_suffix('>').expect("name <mail>");
                let (n, e) = who.rsplit_once(" <").expect("name <mail>");
                name = n.to_string();
                email = e.to_string();
            } else if let Some(t) = part.strip_prefix("tz ") {
                zone = t.to_string();
            }
        }
        (name, email, zone)
    };
    let n = normal.len();
    // Every commit's own values default to the header's: the layout carries no others.
    let (author, email, zone) = parts(&normal[0]);
    let mut out: Vec<String> = Vec::new();
    let mut i = 1;
    while i < n {
        if normal[i].is_empty() {
            i += 1;
            continue;
        }
        // The hash line: `<sha> [(decoration)] <date> <time>`.
        let line = &normal[i];
        let (head, time) = line.rsplit_once(' ').expect("hash line");
        let (head, date) = head.rsplit_once(' ').expect("hash line");
        let (sha, decoration) = match head.split_once(" (") {
            Some((sha, d)) => (sha, Some(d.strip_suffix(')').expect("decoration"))),
            None => (head, None),
        };
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push(match decoration {
            Some(d) => format!("commit {sha} ({d})"),
            None => format!("commit {sha}"),
        });
        let (mut a, mut e, mut z) = (author.clone(), email.clone(), zone.clone());
        i += 1;
        if i < n && (normal[i].starts_with("author ") || normal[i].starts_with("tz ")) {
            let (own_a, own_e, own_z) = parts(&normal[i]);
            if normal[i].starts_with("author ") {
                a = own_a;
                e = own_e;
            }
            if normal[i].contains("tz ") {
                z = own_z;
            }
            i += 1;
        }
        // Header lines git prints before `Author:` (Merge:, gpg:) are verbatim.
        while i < n && !normal[i].is_empty() && !normal[i].starts_with(' ') && !normal[i].starts_with(|c: char| c.is_ascii_hexdigit()) {
            out.push(normal[i].clone());
            i += 1;
        }
        out.push(format!("Author: {a} <{e}>"));
        let mut ymd = date.split('-').map(|x| x.parse::<i32>().expect("number"));
        let (y, mo, d) = (ymd.next().unwrap(), ymd.next().unwrap(), ymd.next().unwrap());
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        out.push(format!("Date:   {} {} {d} {time} {y} {z}", weekday_of(y, mo, d), MONTHS[mo as usize - 1]));
        out.push(String::new());
        // The message: indented lines, and blank runs that an indented line follows.
        while i < n {
            if let Some(text) = normal[i].strip_prefix("  ") {
                out.push(format!("    {text}"));
                i += 1;
            } else if normal[i].is_empty() {
                let mut j = i;
                while j < n && normal[j].is_empty() {
                    j += 1;
                }
                if j < n && normal[j].starts_with("  ") {
                    out.extend((i..j).map(|_| "    ".to_string()));
                    i = j;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        // The `--stat` block: a blank line, then lines with one leading space.
        let stat_at = |k: usize| k < n && normal[k].starts_with(' ') && !normal[k].starts_with("  ");
        let mut j = i;
        while j < n && normal[j].is_empty() {
            j += 1;
        }
        if j > i && stat_at(j) {
            out.push(String::new());
            i = j;
        }
        while stat_at(i) {
            out.push(normal[i].clone());
            i += 1;
        }
    }
    out
}

/// A line of the id table: `a<n> <name> <email> | tz <tz>`.
pub fn is_id_line(l: &str) -> bool {
    let Some(rest) = l.strip_prefix('a') else {
        return false;
    };
    let Some((num, tail)) = rest.split_once(' ') else {
        return false;
    };
    num.parse::<usize>().is_ok() && tail.contains(" | tz ")
}

/// A commit's hash line that ends with its id: the line without the id, and the id.
pub fn id_suffix(line: &str) -> Option<(&str, usize)> {
    let (head, id) = line.rsplit_once(' ')?;
    let k: usize = id.strip_prefix('a')?.parse().ok()?;
    (head.len() > 40 && head.as_bytes()[..40].iter().all(|b| b.is_ascii_hexdigit())).then_some((head, k))
}

/// Expands the layout with ids into the T-282 layout that `restore` reads: the first pair is
/// the header line, and each commit gets its own `author ... | tz ...` line under its hash
/// line, with its pair from the id table. Lines without ids are kept.
pub fn expand_ids(normal: &[String]) -> Vec<String> {
    let table: Vec<&String> = normal.iter().take_while(|l| is_id_line(l)).collect();
    if table.is_empty() {
        return normal.to_vec();
    }
    let pairs: Vec<String> = table.iter().map(|l| l.split_once(' ').expect("id line").1.to_string()).collect();
    let mut out = vec![format!("author {}", pairs[0])];
    for line in &normal[table.len()..] {
        match id_suffix(line) {
            Some((head, k)) => {
                out.push(head.to_string());
                out.push(format!("author {}", pairs[k - 1]));
            }
            None => out.push(line.clone()),
        }
    }
    out
}
