//! `mount` (the listing with no arguments, or `mount -t <fs>`) (rewrite.md entry 20).
//!
//! Every line has the fixed form `<device> on <dir> type <fs> (<options>)`. The device,
//! the directory and the filesystem type never contain a raw space (`mount` writes a
//! space as `\040`), so each is one word.
//!
//! Normal (lossless): the first line `# device dir fs options`, then each line as
//! `<device> <dir> <fs> <options>`, the options text between the parentheses byte for
//! byte. Only when every line has the form; any other line keeps the listing as it is
//! today (the family refuses, and the lossless generic pass runs).
//!
//! Ultra: `N mounts | <fs> <count>, ...` (the filesystem types by count, most first;
//! ties in the order of first appearance). Then the block-device mounts (device starts
//! with `/dev/` and not `/dev/loop`) as `device dir fs first-option`, in printed order.
//! Pseudo filesystems are counted, not listed. With no block-device mount the header
//! line ends with `| no block devices`.

use super::columns::counted;
use super::paths::{is_program};
use crate::rewrite::columns::no_ws;
use crate::rewrite::{Facts, Rewriter};

const HEADER: &str = "# device dir fs options";
const NO_BLOCK: &str = " | no block devices";

#[derive(Debug, Clone, PartialEq)]
pub struct Mount {
    pub device: String,
    pub dir: String,
    pub fs: String,
    /// The options between the parentheses, as printed.
    pub options: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The cleaned lines the parse read; facts read these.
    pub lines: Vec<String>,
    pub mounts: Vec<Mount>,
    /// The Normal form: the header, then one line per mount.
    pub normal: Vec<String>,
    /// The Ultra form: the header line, then the block-device mounts.
    pub ultra: Vec<String>,
}

pub struct MountTable;

impl Rewriter for MountTable {
    type Model = Table;

    fn name(&self) -> &'static str {
        "mount_table"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "mount"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Table> {
        parse_listing(lines)
    }

    fn normal(&self, t: &Table) -> Vec<String> {
        t.normal.clone()
    }

    fn ultra(&self, t: &Table) -> Vec<String> {
        t.ultra.clone()
    }

    /// The facts are the four fields of each mount, read from either form: the Normal
    /// layout drops the words `on`, `type` and the parentheses, so the raw text is not
    /// the fact.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let mounts = if cleaned.first().map(String::as_str) == Some(HEADER) {
            parse_normal(&cleaned[1..])?
        } else {
            parse_listing(&cleaned)?.mounts
        };
        Some(
            mounts
                .iter()
                .enumerate()
                .map(|(i, m)| format!("row{i}|{}|{}|{}|{}", m.device, m.dir, m.fs, no_ws(&m.options)))
                .collect(),
        )
    }
}

/// One line `dev on dir type fs (opts)`, or `None` when it has another shape.
fn parse_line(line: &str) -> Option<Mount> {
    let (device, rest) = line.split_once(" on ")?;
    let (dir, rest) = rest.split_once(" type ")?;
    let (fs, rest) = rest.split_once(" (")?;
    let options = rest.strip_suffix(')')?;
    let one_word = |s: &str| !s.is_empty() && !s.contains(' ');
    if !(one_word(device) && one_word(dir) && one_word(fs)) {
        return None;
    }
    Some(Mount {
        device: device.to_string(),
        dir: dir.to_string(),
        fs: fs.to_string(),
        options: options.to_string(),
    })
}

/// The Normal form's lines `dev dir fs options`, or `None` when a line has another shape.
fn parse_normal(lines: &[String]) -> Option<Vec<Mount>> {
    lines
        .iter()
        .map(|line| {
            let mut parts = line.splitn(4, ' ');
            Some(Mount {
                device: parts.next()?.to_string(),
                dir: parts.next()?.to_string(),
                fs: parts.next()?.to_string(),
                options: parts.next()?.to_string(),
            })
        })
        .collect()
}

/// Filesystem types with their counts: most first, ties in order of first appearance.
fn counts_by_fs(mounts: &[Mount]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for m in mounts {
        match counts.iter_mut().find(|(fs, _)| *fs == m.fs) {
            Some((_, n)) => *n += 1,
            None => counts.push((m.fs.clone(), 1)),
        }
    }
    // A stable sort keeps the first-appearance order among equal counts.
    counts.sort_by(|a, b| b.1.cmp(&a.1));
    counts
}

fn parse_listing(lines: &[String]) -> Option<Table> {
    if lines.is_empty() {
        return None;
    }
    let mut mounts = Vec::with_capacity(lines.len());
    for line in lines {
        mounts.push(parse_line(line)?);
    }

    let mut normal = vec![HEADER.to_string()];
    for m in &mounts {
        normal.push(format!("{} {} {} {}", m.device, m.dir, m.fs, m.options));
    }

    let counts: Vec<String> = counts_by_fs(&mounts).iter().map(|(fs, n)| format!("{fs} {n}")).collect();
    let blocks: Vec<&Mount> = mounts
        .iter()
        .filter(|m| m.device.starts_with("/dev/") && !m.device.starts_with("/dev/loop"))
        .collect();
    let tail = if blocks.is_empty() { NO_BLOCK.to_string() } else { String::new() };
    let mut ultra = vec![format!("{} | {}{tail}", counted(mounts.len(), "mount", "mounts"), counts.join(", "))];
    for m in blocks {
        let first_option = m.options.split(',').next().unwrap_or("");
        ultra.push(format!("{} {} {} {first_option}", m.device, m.dir, m.fs));
    }

    Some(Table { lines: lines.to_vec(), mounts, normal, ultra })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    const SAMPLE: &[&str] = &[
        "tmpfs on /run type tmpfs (rw,nosuid,nodev,noexec,relatime,size=3279372k,mode=755,inode64)",
        "tmpfs on /dev/shm type tmpfs (rw,nosuid,nodev,inode64)",
        "tmpfs on /run/lock type tmpfs (rw,nosuid,nodev,noexec,relatime,size=5120k,inode64)",
        "tmpfs on /sys/fs/cgroup type tmpfs (ro,nosuid,nodev,noexec,mode=755,inode64)",
        "tmpfs on /run/user/126 type tmpfs (rw,nosuid,nodev,relatime,size=3279368k,mode=700,uid=126,gid=131,inode64)",
        "tmpfs on /run/user/1000 type tmpfs (rw,nosuid,nodev,relatime,size=3279368k,mode=700,uid=1000,gid=1000,inode64)",
    ];

    #[test]
    fn the_sample_normal_is_the_header_and_one_line_per_mount() {
        let t = parse_listing(&v(SAMPLE)).unwrap();
        assert_eq!(t.normal[0], "# device dir fs options");
        assert_eq!(t.normal[1], "tmpfs /run tmpfs rw,nosuid,nodev,noexec,relatime,size=3279372k,mode=755,inode64");
    }

    #[test]
    fn the_sample_ultra_counts_the_pseudo_filesystems_and_says_no_block_devices() {
        let t = parse_listing(&v(SAMPLE)).unwrap();
        assert_eq!(t.ultra, v(&["6 mounts | tmpfs 6 | no block devices"]));
    }

    #[test]
    fn block_devices_keep_device_dir_fs_and_the_first_option_in_printed_order() {
        let t = parse_listing(&v(&[
            "/dev/sda5 on /boot type ext4 (rw,relatime)",
            "/dev/loop3 on /snap/core/1 type squashfs (ro,nodev)",
            "/dev/sdb on /media/data type ext4 (rw,nosuid)",
        ]))
        .unwrap();
        assert_eq!(t.ultra, v(&["3 mounts | ext4 2, squashfs 1", "/dev/sda5 /boot ext4 rw", "/dev/sdb /media/data ext4 rw"]));
    }

    #[test]
    fn a_line_of_another_shape_refuses_the_listing() {
        assert!(parse_listing(&v(&[SAMPLE[0], "mount: permission denied"])).is_none());
        assert!(parse_listing(&v(&[])).is_none(), "empty output is not this layout");
    }

    #[test]
    fn matches_mount_only() {
        assert!(MountTable.matches("mount -t tmpfs"));
        assert!(MountTable.matches("/usr/bin/mount"));
        assert!(!MountTable.matches("mountpoint /run"));
        assert!(for_command("mount").unwrap().render("mount", &v(SAMPLE), Level::Ultra).is_some());
    }
}
