//! `ps` listings whose header is made of known `ps` columns
//! (`docs/command-formats.md` section 2.4): `ps aux` (rewrite.md entry 1), `ps -ef`,
//! `ps -f`, `ps -fp`, `ps -eLf`, `ps -o ...` and `ps -eo ...` (entry 15).
//!
//! The command column (`COMMAND` or `CMD`) is the last header word. Every row must
//! have as many leading cells as the header has words before it, and a PID that is a
//! number; otherwise the listing is not understood: `None`. A plain `ps` (`PID TTY
//! TIME CMD`) is not this family.
//!
//! Normal: every line is its leading cells joined by one space, then the command cell
//! copied byte for byte, double spaces and tabs included. The padding goes on the
//! header and on every row. The cells are the whitespace-separated words of
//! `split_fields`, not the T-259 `column_collapse` vote: that rule keys on the cell
//! count of each line, and here the count varies with the width of the values.
//!
//! Ultra: `N processes | kernel threads K (not listed) | users`, the four largest
//! users by process count (when the listing has a user column), then the user
//! processes. A kernel thread is a row whose command starts with `[` (a zombie
//! `[x] <defunct>` is a process): counted, not listed. The processes are ranked by
//! %CPU, else by TIME, else in listing order. `ps aux` shows the ten highest as
//! `pid user cpu mem command`; the other forms show the eight highest as
//! `pid [user] [TIME or %CPU] command`. The command is cut to 60 characters, marked `…`.

use super::columns::counted;
use super::paths::{is_program};
use std::collections::BTreeMap;

use crate::rewrite::columns::{decimal, elide, no_ws, split_fields, split_fields_allow_empty};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const USERS_TOP: usize = 4;
/// `ps aux` (it has %MEM): the ten highest by %CPU. The other forms: the eight highest by TIME or %CPU.
const AUX_TOP: usize = 10;
const TOP: usize = 8;
/// The command is cut to this many characters, with `…` after the cut (both forms, T-290 and T-301 #3).
const COMMAND_CHARS: usize = 60;

/// The column names a `ps` header may hold.
const KNOWN: &[&str] = &[
    "UID", "USER", "PID", "PPID", "PGID", "SID", "LWP", "NLWP", "C", "STIME", "START", "STARTED", "TTY", "TT",
    "TIME", "ETIME", "%CPU", "%MEM", "CPU", "MEM", "VSZ", "RSS", "STAT", "S", "NI", "PRI", "CMD", "COMMAND",
    "COMM", "ARGS",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: String,
    /// The user cell, when the listing has one.
    pub user: Option<String>,
    /// The raw cells printed after the user: %CPU and %MEM (`ps aux`), else TIME, else none.
    pub measures: Vec<String>,
    /// The ranking key: %CPU, else TIME in seconds. `None`: the listing order.
    pub rank: Option<f64>,
    /// A kernel thread: the command starts with `[`, and is not a zombie.
    pub kernel: bool,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The lines as they came in (after `clean_lines`); facts read these.
    pub lines: Vec<String>,
    /// The Normal form of each line, header first.
    pub normal: Vec<String>,
    pub processes: Vec<Process>,
    /// The listing has a user column (`USER` or `UID`).
    pub has_user: bool,
    /// The listing is `ps aux` (it has %MEM).
    pub aux: bool,
}

pub struct PsTable;

impl Rewriter for PsTable {
    type Model = Table;

    fn name(&self) -> &'static str {
        "ps_table"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "ps"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Table> {
        parse_raw(lines)
    }

    fn normal(&self, t: &Table) -> Vec<String> {
        t.normal.clone()
    }

    fn ultra(&self, t: &Table) -> Vec<String> {
        let kernel = t.processes.iter().filter(|p| p.kernel).count();
        let mut procs: Vec<&Process> = t.processes.iter().filter(|p| !p.kernel).collect();
        let mut head = format!("{} | kernel threads {kernel} (not listed)", counted(t.processes.len(), "process", "processes"));
        if t.has_user {
            let users = top_users(&procs);
            if !users.is_empty() {
                head.push_str(" | ");
                head.push_str(&users.join(", "));
            }
        }
        // Ranked only when every user process has a key (stable: equal keys keep the listing order).
        if procs.iter().all(|p| p.rank.is_some()) {
            procs.sort_by(|a, b| b.rank.partial_cmp(&a.rank).unwrap_or(std::cmp::Ordering::Equal));
        }
        let top = if t.aux { AUX_TOP } else { TOP };
        let mut out = vec![head];
        for p in procs.iter().take(top) {
            let command = elide(&p.command, COMMAND_CHARS);
            let mut cells = vec![p.pid.clone()];
            cells.extend(p.user.clone());
            cells.extend(p.measures.iter().cloned());
            cells.push(command);
            out.push(cells.join(" "));
        }
        out
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let t = parse_raw(&cleaned)?;
        Some(
            t.lines
                .iter()
                .enumerate()
                .map(|(i, l)| format!("row{i}|{}", no_ws(l)))
                .collect(),
        )
    }
}

/// The Normal form of one line: its leading cells joined by one space, then the
/// COMMAND cell exactly as it was.
fn collapsed(fields: &[&str], command: &str) -> String {
    format!("{} {}", fields.join(" "), command)
}

/// `TIME` as seconds: `MM:SS.hh` (`ps aux`), `HH:MM:SS`, or `D-HH:MM:SS`. `None` when
/// it is none of those.
fn time_seconds(t: &str) -> Option<f64> {
    let (days, clock) = match t.split_once('-') {
        Some((d, rest)) => (d.parse::<f64>().ok()?, rest),
        None => (0.0, t),
    };
    let mut total = 0.0;
    for part in clock.split(':') {
        total = total * 60.0 + decimal(part)?;
    }
    Some(days * 86400.0 + total)
}

/// The four largest users by process count, ties by name: `thanh 272, root 51, ...`.
fn top_users(procs: &[&Process]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for p in procs {
        if let Some(u) = &p.user {
            *counts.entry(u.as_str()).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<(&str, usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    ranked.iter().take(USERS_TOP).map(|(u, n)| format!("{u} {n}")).collect()
}

fn parse_raw(lines: &[String]) -> Option<Table> {
    let header = lines.first()?;
    let words: Vec<&str> = header.split_whitespace().collect();
    let title = *words.last()?;
    // A plain `ps` (PID TTY TIME CMD) is not this family.
    if (title != "CMD" && title != "COMMAND")
        || words.iter().any(|w| !KNOWN.contains(w))
        || words == ["PID", "TTY", "TIME", title]
    {
        return None;
    }
    let names = &words[..words.len() - 1];
    let n = names.len();
    let at = |name: &str| names.iter().position(|w| *w == name);
    let pid_at = at("PID")?;
    let user_at = at("USER").or_else(|| at("UID"));
    let cpu_at = at("%CPU");
    let mem_at = at("%MEM");
    let time_at = at("TIME");
    let (cells, _) = split_fields(header, n)?;
    let mut normal_lines = vec![collapsed(&cells, title)];
    let mut processes = Vec::new();
    for line in &lines[1..] {
        let (fields, command) = split_fields_allow_empty(line, n)?;
        if fields[pid_at].parse::<u64>().is_err() {
            return None;
        }
        let (measures, rank) = match (cpu_at, time_at) {
            (Some(i), _) => {
                let cpu = decimal(fields[i])?;
                // The number, as the Ultra always printed it: `21,3` shows as `21.3`.
                let mut m = vec![cpu.to_string()];
                if let Some(j) = mem_at {
                    m.push(fields[j].to_string());
                }
                (m, Some(cpu))
            }
            (None, Some(i)) => (vec![fields[i].to_string()], Some(time_seconds(fields[i])?)),
            (None, None) => (Vec::new(), None),
        };
        normal_lines.push(collapsed(&fields, command));
        processes.push(Process {
            pid: fields[pid_at].to_string(),
            user: user_at.map(|i| fields[i].to_string()),
            measures,
            rank,
            kernel: command.starts_with('[') && !command.contains("<defunct>"),
            command: command.to_string(),
        });
    }
    Some(Table {
        lines: lines.to_vec(),
        normal: normal_lines,
        processes,
        has_user: user_at.is_some(),
        aux: mem_at.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    const PS: &[&str] = &[
        "USER               PID  %CPU %MEM      VSZ    RSS   TT  STAT STARTED      TIME COMMAND",
        "thanh            2197  21.3  0.2 435683152  36160   ??  Ss   Sat07PM 221:51.41 /usr/bin/app",
        "thanh           94194  13.2  3.7 509675744 618032 s004  S+   10:48PM  10:04.31 claude",
        "root              408   0.4  0.2 435392240  28800   ??  Ss   Sat07PM  17:20.65 /usr/sbin/cron",
        "thanh           9001   0.0  0.0   4000    100 s004  R+   11:01PM   0:00.00 python3 -c 'x  y  z'",
    ];

    #[test]
    fn the_command_keeps_its_double_spaces() {
        let t = parse_raw(&v(PS)).unwrap();
        assert_eq!(t.processes[3].command, "python3 -c 'x  y  z'");
        let normal = PsTable.normal(&t);
        assert!(normal[4].ends_with("python3 -c 'x  y  z'"), "{normal:?}");
    }

    #[test]
    fn ultra_is_the_count_then_the_top_processes_by_cpu() {
        let t = parse_raw(&v(PS)).unwrap();
        let out = PsTable.ultra(&t);
        assert_eq!(out[0], "4 processes | kernel threads 0 (not listed) | thanh 3, root 1");
        assert_eq!(out[1], "2197 thanh 21.3 0.2 /usr/bin/app");
        assert_eq!(out[2], "94194 thanh 13.2 3.7 claude");
    }

    const EF: &[&str] = &[
        "UID          PID    PPID  C STIME TTY          TIME CMD",
        "root           1       0  0 09:12 ?        00:00:04 /sbin/init splash",
        "root           2       0  0 09:12 ?        00:00:00 [kthreadd]",
        "thanh      14792    9001  0 09:20 pts/3    00:40:56 /home/thanh/app --x  --y",
        "root         408       1  0 09:12 ?        01:17:20 /usr/sbin/cron -f",
    ];

    #[test]
    fn ef_kernel_threads_are_counted_not_listed_and_ranked_by_time() {
        let t = parse_raw(&v(EF)).unwrap();
        assert_eq!(PsTable.normal(&t)[0], "UID PID PPID C STIME TTY TIME CMD");
        assert_eq!(PsTable.normal(&t)[3], "thanh 14792 9001 0 09:20 pts/3 00:40:56 /home/thanh/app --x  --y");
        let out = PsTable.ultra(&t);
        assert_eq!(out[0], "4 processes | kernel threads 1 (not listed) | root 2, thanh 1");
        assert_eq!(out[1], "408 root 01:17:20 /usr/sbin/cron -f");
        assert_eq!(out[2], "14792 thanh 00:40:56 /home/thanh/app --x  --y");
        assert_eq!(out[3], "1 root 00:00:04 /sbin/init splash");
    }

    #[test]
    fn a_zombie_is_a_process_and_a_plain_ps_is_not_parsed() {
        let zombie = v(&[
            "UID PID PPID C STIME TTY TIME CMD",
            "thanh 77 1 0 09:00 ? 00:00:00 [sh] <defunct>",
        ]);
        let t = parse_raw(&zombie).unwrap();
        assert!(!t.processes[0].kernel);
        assert_eq!(PsTable.ultra(&t)[0], "1 process | kernel threads 0 (not listed) | thanh 1");
        assert!(parse_raw(&v(&["PID TTY TIME CMD", "1 ? 00:00:01 init"])).is_none());
    }

    #[test]
    fn a_long_command_is_cut_at_sixty_characters_with_a_marker_in_ps_aux_and_ps_ef() {
        // T-301 #3: the cut is 60 for every form, and a cut command says so.
        let long = "x".repeat(70);
        let aux = v(&[
            "USER PID %CPU %MEM VSZ RSS TT STAT STARTED TIME COMMAND",
            &format!("thanh 5 1.0 0.1 1 1 ?? S 10:00 0:01.00 {long}"),
        ]);
        let out = PsTable.ultra(&parse_raw(&aux).unwrap());
        assert_eq!(out[1], format!("5 thanh 1 0.1 {}…", "x".repeat(60)));
        let ef = v(&["UID PID PPID C STIME TTY TIME CMD", &format!("root 5 1 0 09:00 ? 00:00:01 {long}")]);
        let out = PsTable.ultra(&parse_raw(&ef).unwrap());
        assert_eq!(out[1], format!("5 root 00:00:01 {}…", "x".repeat(60)));
        // A command of exactly 60 characters is not cut.
        let exact = v(&["UID PID PPID C STIME TTY TIME CMD", &format!("root 5 1 0 09:00 ? 00:00:01 {}", "y".repeat(60))]);
        assert!(!PsTable.ultra(&parse_raw(&exact).unwrap())[1].contains('…'));
    }

    #[test]
    fn an_empty_command_cell_is_still_summarised() {
        // T-301 #4: `ps u` prints a row with an empty COMMAND (a process that has no command line).
        let raw = v(&[
            "USER PID %CPU %MEM VSZ RSS TT STAT STARTED TIME COMMAND",
            "thanh 2114087 1.0 0.0 21440 9064 ?? S 03:17 0:00 ",
            "thanh 2114095 0.0 0.0 12716 232 ?? Ss 03:17 0:00 sleep 1301",
        ]);
        let t = parse_raw(&raw).expect("an empty command is a row");
        let out = PsTable.ultra(&t);
        assert_eq!(out[0], "2 processes | kernel threads 0 (not listed) | thanh 2");
        assert_eq!(out[1], "2114087 thanh 1 0.0 ");
        assert_eq!(out[2], "2114095 thanh 0 0.0 sleep 1301");
    }

    #[test]
    fn the_empty_command_row_is_summarised_through_the_family_render() {
        let raw = v(&[
            "USER         PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND",
            "thanh    2114087  1.0  0.0  21440  9064 ?        S    03:17   0:00 ",
            "thanh    2114095  0.0  0.0  12716   232 ?        Ss   03:17   0:00 sleep 1301",
        ]);
        let ultra = for_command("ps u -p 2114087,2114095").unwrap().render("ps u -p 2114087,2114095", &raw, Level::Ultra).unwrap();
        assert_eq!(ultra[0], "2 processes | kernel threads 0 (not listed) | thanh 2", "{ultra:?}");
    }

    #[test]
    fn pid_comm_has_no_user_and_lists_the_first_eight_in_order() {
        let raw = v(&["  PID COMMAND", "    1 init", "    2 [kthreadd]", "    7 bash"]);
        let t = parse_raw(&raw).unwrap();
        assert_eq!(PsTable.ultra(&t), v(&["3 processes | kernel threads 1 (not listed)", "1 init", "7 bash"]));
    }

    #[test]
    fn plain_ps_and_bad_rows_are_not_parsed() {
        assert!(parse_raw(&v(&["  PID TTY          TIME CMD", "  123 ttys000    0:00.01 zsh"])).is_none());
        assert!(parse_raw(&v(&[PS[0], "thanh x 21.3 0.2 a b c d e f g cmd"])).is_none());
    }

    #[test]
    fn matches_ps_only() {
        assert!(PsTable.matches("ps aux"));
        assert!(!PsTable.matches("pstree"));
        assert!(for_command("ps aux").unwrap().render("ps aux", &v(PS), Level::Ultra).is_some());
    }
}

/// The rows that a real `ps` never prints (rewrite.md T-299): a continuation line of a
/// wrapped command, and a row with fewer cells than its header. Both are not understood,
/// so the listing keeps every physical line as it is.
#[cfg(test)]
mod deleted_rows {
    use super::*;

    const HEADER: &str = "USER               PID  %CPU %MEM      VSZ    RSS   TT  STAT STARTED      TIME COMMAND";

    use crate::rewrite::testutil::v;

    #[test]
    fn continuation_line_is_not_a_process_row() {
        let lines = v(&[
            HEADER,
            "thanh            2048   1.5  0.2 435683152  36160   ??  Ss   Sat07PM   0:01.02 python3 worker.py",
            "                 --config /etc/robosim/worker.yaml",
        ]);
        assert!(parse_raw(&lines).is_none());
    }

    #[test]
    fn row_with_fewer_cells_than_header_is_not_understood() {
        let lines = v(&[HEADER, "thanh 2048 1.5 bash"]);
        assert!(parse_raw(&lines).is_none());
    }
}
