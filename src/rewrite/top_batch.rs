//! `top -b` (batch mode, one frame) (rewrite.md entry 17).
//!
//! The frame is five summary lines (`top - ...`, `Tasks:`, `%Cpu(s):`, the memory
//! and the swap line), a blank line, the header `PID USER PR NI VIRT RES SHR S %CPU
//! %MEM TIME+ COMMAND`, then one row per process.
//!
//! Normal (lossless): the summary and the blank line byte for byte, trailing spaces
//! included (top prints `avail Mem ` with one). The header and every row: the eleven
//! cells before COMMAND joined by one space, then COMMAND as it was.
//!
//! Ultra: the summary as one line (time, uptime, load, task counts with the zero
//! counts left out, CPU idle, memory and swap used/total, the unit as printed), then
//! the processes above 0.1% CPU in the order top printed them, at most eight as
//! `pid user %cpu %mem command`, or `no process above 0.1% cpu`. Decimal commas are
//! kept as printed.
//!
//! Refused (the listing is rendered by the generic lossless pass, as today): a
//! second frame (`top -b -n2`), threads (`-H`, its summary says `Threads:`), and any
//! frame or row that does not have this shape. `top` without `-b` is not this layout.

use crate::rewrite::columns::{decimal, no_ws, split_fields};
use super::paths::{is_program};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::smart_filter::strip_ansi;

/// The cells before COMMAND: PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+.
const CELLS: usize = 11;
const HEADER_CELLS: [&str; CELLS] = ["PID", "USER", "PR", "NI", "VIRT", "RES", "SHR", "S", "%CPU", "%MEM", "TIME+"];
/// The summary lines above the blank line: `top -`, `Tasks:`, `%Cpu(s):`, memory, swap.
const SUMMARY: usize = 5;
const ULTRA_TOP: usize = 8;
const MIN_CPU: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The cleaned lines the parse read; facts read these.
    pub lines: Vec<String>,
    /// The Normal form: summary and blank line verbatim, table collapsed.
    pub normal: Vec<String>,
    /// The Ultra form: one summary line, then the busy processes (or the none line).
    pub ultra: Vec<String>,
}

pub struct TopBatch;

impl Rewriter for TopBatch {
    type Model = Table;

    fn name(&self) -> &'static str {
        "top_batch"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) if is_program(w, "top") => {
                words.any(|w| w.starts_with('-') && !w.starts_with("--") && w[1..].contains('b'))
            }
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Table> {
        parse_frame(lines)
    }

    fn normal(&self, t: &Table) -> Vec<String> {
        t.normal.clone()
    }

    fn ultra(&self, t: &Table) -> Vec<String> {
        t.ultra.clone()
    }

    /// Trailing spaces are kept (the summary is byte for byte); only ANSI codes go.
    fn clean(&self, lines: &[String]) -> Vec<String> {
        lines.iter().map(|l| strip_ansi(l)).collect()
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let t = parse_frame(&cleaned)?;
        Some(t.lines.iter().enumerate().map(|(i, l)| format!("row{i}|{}", no_ws(l))).collect())
    }
}

/// The value printed just before `label` (`19845.6 used,` before `used`).
fn value_before<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = words.iter().position(|w| w.trim_end_matches(['.', ',']) == label)?;
    words.get(at.checked_sub(1)?).copied()
}

/// The memory unit (`MiB` or `KiB`) of a `... Mem :` or `... Swap:` line.
fn unit_of(line: &str, label: &str) -> Option<String> {
    let (unit, after) = line.trim_start().split_once(' ')?;
    after.trim_start().starts_with(label).then(|| unit.to_string())
}

/// The one-line Ultra summary of the five summary lines.
fn summary_line(lines: &[String]) -> Option<String> {
    let top = lines[0].strip_prefix("top - ")?;
    let (time, rest) = top.split_once(" up ")?;
    let (before, load) = rest.split_once("load average:")?;
    let (uptime, users) = before.trim().trim_end_matches(',').rsplit_once(',')?;
    if !users.trim().contains("user") {
        return None;
    }
    // The values are separated by `, `; a locale decimal comma has no space after it.
    let load: Vec<&str> = load.split(", ").map(str::trim).collect();
    if load.len() != 3 {
        return None;
    }

    let tasks = lines[1].strip_prefix("Tasks:")?;
    let mut counts = Vec::new();
    for item in tasks.split(',') {
        let (count, label) = item.trim().split_once(' ')?;
        counts.push((count, label.trim()));
    }
    let (total, total_label) = *counts.first()?;
    if total_label != "total" {
        return None;
    }
    let mut task_text = format!("{total} tasks");
    for (count, label) in counts.iter().skip(1) {
        if count.parse::<u64>().ok()? != 0 {
            task_text.push_str(&format!(", {count} {label}"));
        }
    }

    let cpu = lines[2].strip_prefix("%Cpu(s):")?;
    let idle = value_before(cpu, "id")?;

    let mem = &lines[3];
    let mem_unit = unit_of(mem.split_once(':')?.0, "Mem")?;
    let mem_used = value_before(mem, "used")?;
    let mem_total = value_before(mem, "total")?;

    let swap = &lines[4];
    let swap_unit = unit_of(swap.split_once(':')?.0, "Swap")?;
    let swap_used = value_before(swap, "used")?;
    let swap_total = value_before(swap, "total")?;

    Some(format!(
        "{time} up {uptime} | load {} {} {} | {task_text} | cpu {idle}% idle | mem {mem_used}/{mem_total} {mem_unit} | swap {swap_used}/{swap_total} {swap_unit}",
        load[0], load[1], load[2]
    ))
}

/// The summary's line shapes, checked before the summary is trusted.
fn summary_shape(lines: &[String]) -> bool {
    let mem = lines[3].split_once(':').map(|(a, _)| a.trim_end().ends_with("Mem"));
    let swap = lines[4].split_once(':').map(|(a, _)| a.trim_end().ends_with("Swap"));
    lines[1].starts_with("Tasks:")
        && lines[2].starts_with("%Cpu(s):")
        && mem == Some(true)
        && swap == Some(true)
}

fn parse_frame(lines: &[String]) -> Option<Table> {
    if lines.len() < SUMMARY + 2 || !lines[SUMMARY].trim().is_empty() {
        return None;
    }
    // One frame only: a second `top -` line is `top -b -n2`, which is not this layout.
    if lines.iter().filter(|l| l.starts_with("top - ")).count() != 1 || !summary_shape(lines) {
        return None;
    }
    let ultra_summary = summary_line(lines)?;

    let (names, title) = split_fields(&lines[SUMMARY + 1], CELLS)?;
    if names.len() != CELLS || title != "COMMAND" || names.iter().zip(HEADER_CELLS).any(|(a, b)| *a != b) {
        return None;
    }
    let mut normal: Vec<String> = lines[..=SUMMARY].to_vec();
    normal.push(format!("{} {title}", names.join(" ")));

    let mut busy: Vec<String> = Vec::new();
    for line in &lines[SUMMARY + 2..] {
        if line.trim().is_empty() {
            normal.push(String::new());
            continue;
        }
        let (fields, command) = split_fields(line, CELLS)?;
        fields[0].parse::<u64>().ok()?;
        let cpu = decimal(fields[8])?;
        decimal(fields[9])?;
        normal.push(format!("{} {command}", fields.join(" ")));
        if cpu > MIN_CPU && busy.len() < ULTRA_TOP {
            busy.push(format!("{} {} {} {} {command}", fields[0], fields[1], fields[8], fields[9]));
        }
    }

    let mut ultra = vec![ultra_summary];
    if busy.is_empty() {
        ultra.push("no process above 0.1% cpu".to_string());
    } else {
        ultra.extend(busy);
    }
    Some(Table { lines: lines.to_vec(), normal, ultra })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    /// The entry's sample, `top -b -n1 -p 1,2,3` (684 bytes; the `avail Mem ` line ends in a space).
    const SAMPLE: &[&str] = &[
        "top - 18:22:12 up  9:09,  1 user,  load average: 1.27, 4.63, 5.73",
        "Tasks:   3 total,   0 running,   3 sleeping,   0 stopped,   0 zombie",
        "%Cpu(s): 12.1 us,  1.6 sy,  0.0 ni, 86.3 id,  0.0 wa,  0.0 hi,  0.0 si,  0.0 st",
        "MiB Mem :  32025.1 total,   1948.1 free,  19845.6 used,  10231.4 buff/cache",
        "MiB Swap:    980.0 total,     31.3 free,    948.7 used.  11448.9 avail Mem ",
        "",
        "    PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM     TIME+ COMMAND",
        "      1 root      20   0  170792  10408   6772 S   0.0   0.0   0:04.12 systemd",
        "      2 root      20   0       0      0      0 S   0.0   0.0   0:00.00 kthreadd",
        "      3 root       0 -20       0      0      0 I   0.0   0.0   0:00.00 rcu_gp",
    ];

    #[test]
    fn the_sample_normal_keeps_the_summary_and_collapses_the_table() {
        let raw = v(SAMPLE);
        let normal = TopBatch.render_normal(&raw);
        assert_eq!(normal[..6], raw[..6], "summary and blank line are byte for byte");
        assert_eq!(normal[5], "");
        assert_eq!(normal[6], "PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ COMMAND");
        assert_eq!(normal[7], "1 root 20 0 170792 10408 6772 S 0.0 0.0 0:04.12 systemd");
    }

    #[test]
    fn the_sample_ultra_is_the_one_line_summary_and_none_busy() {
        let raw = v(SAMPLE);
        let ultra = TopBatch.render_ultra(&raw);
        assert_eq!(
            ultra,
            v(&[
                "18:22:12 up 9:09 | load 1.27 4.63 5.73 | 3 tasks, 3 sleeping | cpu 86.3% idle | mem 19845.6/32025.1 MiB | swap 948.7/980.0 MiB",
                "no process above 0.1% cpu",
            ])
        );
    }

    #[test]
    fn a_locale_decimal_comma_is_kept_as_printed() {
        let comma: Vec<String> = SAMPLE
            .iter()
            .map(|l| l.replace("1.27, 4.63, 5.73", "1,27, 4,63, 5,73").replace("86.3", "86,3"))
            .map(|l| l.to_string())
            .collect();
        let ultra = TopBatch.render_ultra(&comma);
        assert!(ultra[0].starts_with("18:22:12 up 9:09 | load 1,27 4,63 5,73 | 3 tasks"), "{ultra:?}");
        assert!(ultra[0].contains("cpu 86,3% idle"), "{ultra:?}");
    }

    #[test]
    fn a_second_frame_and_threads_are_refused() {
        let mut two = v(SAMPLE);
        two.extend(v(SAMPLE));
        assert!(parse_frame(&two).is_none(), "top -b -n2 is refused");
        let mut threads = v(SAMPLE);
        threads[1] = threads[1].replace("Tasks:", "Threads:");
        assert!(parse_frame(&threads).is_none(), "top -H is refused");
    }

    #[test]
    fn only_batch_top_matches() {
        assert!(TopBatch.matches("top -b -n1 -p 1,2,3"));
        assert!(TopBatch.matches("top -bn1"));
        assert!(!TopBatch.matches("top"));
        assert!(!TopBatch.matches("topgrade -b"));
        assert!(for_command("top -b -n1").unwrap().render("top -b -n1", &v(SAMPLE), Level::Ultra).is_some());
    }

    impl TopBatch {
        fn render_normal(&self, raw: &[String]) -> Vec<String> {
            let cleaned = Rewriter::clean(self, raw);
            self.normal(&parse_frame(&cleaned).expect("the sample parses"))
        }
        fn render_ultra(&self, raw: &[String]) -> Vec<String> {
            let cleaned = Rewriter::clean(self, raw);
            self.ultra(&parse_frame(&cleaned).expect("the sample parses"))
        }
    }
}
