//! `docker ps` and `docker images` (`docs/command-formats.md` section 2.4).
//!
//! The table is read by its header: a column runs from its name's offset to the
//! next column's offset (`columns::header_columns`). A row shorter than the last
//! column's start, or a header without the columns this family needs, is not
//! understood: `None`.
//!
//! Normal: one TAB between the cells (rewrite.md entry 11, T-285); the cells are cut at
//! the header's positions and must rebuild the table exactly (`columns::tab_layout`).
//! Docker's gap between columns is 3 spaces; a table that does not fit that rule is kept as it is.
//! `docker container ls` and `docker image ls` are the same tables.
//!
//! Ultra, `docker ps`: `N running`, then one line per container
//! `name image status ports` (ports omitted when empty), at most 20 then `+N more`.
//! Ultra, `docker images`: `N images`, then `repository:tag size`, at most 20.

use super::columns::{counted, more_counted, more_marker};
use super::paths::{is_program};
use crate::rewrite::columns::{cell_at, header_columns, no_ws, row_width, tab_layout};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const ULTRA_ROWS: usize = 20;

/// Docker's table printer: a column is at least 10 wide, and its widest cell plus 3
/// spaces (a tabwriter with minwidth 10, padding 3). Checked on the captures: a header-only
/// table and the 10-wide `DRIVER` column of `docker volume ls` show the minimum.
const MIN_WIDTH: usize = 10;
const GAP: usize = 3;

/// The tables this family reads (T-300 #3: volumes, networks and compose services are the
/// same docker table printer, with their own column names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `docker ps`: `NAMES`, `IMAGE`, `STATUS`, `PORTS`.
    Containers,
    /// `docker compose ps`: `NAME`, `IMAGE`, `STATUS`, `PORTS` (its status is `running(1)`).
    Compose,
    /// `docker images`: `REPOSITORY`, `TAG`, `SIZE`.
    Images,
    /// `docker volume ls`: `DRIVER`, `VOLUME NAME`; the 64-hex anonymous ones are counted.
    Volumes,
    /// `docker network ls`: `NAME`, `DRIVER`, `SCOPE`.
    Networks,
}

/// `docker ps`, `docker container ls` (containers), `docker compose ps`, `docker images`,
/// `docker image ls` (images), `docker volume ls`, `docker network ls`. Other docker commands
/// are not tables this family reads.
fn table_kind(cmd: &str) -> Option<Kind> {
    let words: Vec<&str> = cmd
        .split_whitespace()
        .filter(|w| !w.contains('=') && *w != "env" && *w != "time")
        .collect();
    let [first, rest @ ..] = words.as_slice() else {
        return None;
    };
    if !is_program(first, "docker") {
        return None;
    }
    match rest {
        ["ps", ..] => Some(Kind::Containers),
        ["images", ..] => Some(Kind::Images),
        ["container", "ls", ..] => Some(Kind::Containers),
        ["image", "ls", ..] => Some(Kind::Images),
        ["compose", "ps", ..] => Some(Kind::Compose),
        ["volume", "ls", ..] => Some(Kind::Volumes),
        ["network", "ls", ..] => Some(Kind::Networks),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub lines: Vec<String>,
    /// The cells of each row, in the order of the kind's columns: containers and compose
    /// `(name, image, status, ports)`; images `(repository:tag, size, "", "")`; volumes
    /// `(name, driver, "", "")`; networks `(name, driver, scope, "")`.
    pub rows: Vec<[String; 4]>,
    pub kind: Kind,
}

pub struct DockerTable;

impl Rewriter for DockerTable {
    type Model = Table;

    fn name(&self) -> &'static str {
        "docker_table"
    }

    fn matches(&self, cmd: &str) -> bool {
        table_kind(cmd).is_some()
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Table> {
        parse_raw(lines, table_kind(cmd)?)
    }

    /// The TAB layout (entry 11, T-285). A table the layout cannot rebuild stays as it is.
    fn normal(&self, t: &Table) -> Vec<String> {
        tab_layout(&t.lines, MIN_WIDTH, GAP).unwrap_or_else(|| t.lines.clone())
    }

    fn ultra(&self, t: &Table) -> Vec<String> {
        // The same fit check as Normal (T-301 #5): a table the layout cannot rebuild is kept as it is.
        if tab_layout(&t.lines, MIN_WIDTH, GAP).is_none() {
            return t.lines.clone();
        }
        match t.kind {
            Kind::Volumes => volumes_ultra(&t.rows),
            Kind::Networks => listed_ultra(&counted(t.rows.len(), "network", "networks"), &t.rows, |r| {
                format!("{} {} {}", r[0], r[1], r[2])
            }),
            Kind::Images => listed_ultra(&counted(t.rows.len(), "image", "images"), &t.rows, |r| format!("{} {}", r[0], r[1])),
            Kind::Containers | Kind::Compose => listed_ultra(&running_count(&t.rows), &t.rows, |r| {
                let mut line = format!("{} {} {}", r[0], r[1], r[2]);
                if !r[3].is_empty() {
                    line.push(' ');
                    line.push_str(&r[3]);
                }
                line
            }),
        }
    }

    /// The facts are the words of each row, spacing aside. Normal re-spaces the
    /// header too, so the columns are not read here: the header only has to name
    /// a docker table.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let header = cleaned.first()?;
        if !(header.contains("NAME") || header.contains("REPOSITORY")) {
            return None;
        }
        Some(cleaned.iter().enumerate().map(|(i, l)| format!("row{i}|{}", no_ws(l))).collect())
    }
}

/// The Ultra count of containers (T-300 #2): the `Up` ones as `N running`, the others by the
/// first word of their status (`exited`, `created`, `restarting`), in the order they first
/// appear: `4 running, 1 exited`. Every row is still listed below it.
fn running_count(rows: &[[String; 4]]) -> String {
    let mut running = 0;
    let mut others: Vec<(String, usize)> = Vec::new();
    for r in rows {
        // `Up ...` for docker ps, `running(N)` for compose.
        if r[2].starts_with("Up") || r[2].starts_with("running") {
            running += 1;
            continue;
        }
        let word = r[2].split_whitespace().next().unwrap_or("other").to_lowercase();
        match others.iter_mut().find(|(w, _)| *w == word) {
            Some(e) => e.1 += 1,
            None => others.push((word, 1)),
        }
    }
    let mut text = format!("{running} running");
    for (word, n) in others {
        text.push_str(&format!(", {n} {word}"));
    }
    text
}

/// The Ultra of a list: `head`, then each row through `line` (at most `ULTRA_ROWS`), then `+N more`.
fn listed_ultra(head: &str, rows: &[[String; 4]], line: impl Fn(&[String; 4]) -> String) -> Vec<String> {
    let mut out = vec![head.to_string()];
    out.extend(rows.iter().take(ULTRA_ROWS).map(line));
    let more = rows.len().saturating_sub(ULTRA_ROWS);
    if more > 0 {
        out.push(more_marker(more));
    }
    out
}

/// A volume name of 64 hex digits: an anonymous volume, which docker gives a random name.
fn is_anonymous_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `docker volume ls` (T-300 #3): `N volumes`, then each named volume as `driver name` (at most
/// `ULTRA_ROWS`, then `+N more`); the anonymous (64-hex) volumes are counted, never listed.
fn volumes_ultra(rows: &[[String; 4]]) -> Vec<String> {
    let (anonymous, named): (Vec<&[String; 4]>, Vec<&[String; 4]>) = rows.iter().partition(|r| is_anonymous_name(&r[0]));
    let mut out = vec![counted(rows.len(), "volume", "volumes")];
    out.extend(named.iter().take(ULTRA_ROWS).map(|r| format!("{} {}", r[1], r[0])));
    if named.len() > ULTRA_ROWS {
        out.push(more_marker(named.len() - ULTRA_ROWS));
    }
    if !anonymous.is_empty() {
        out.push(more_counted(anonymous.len(), "anonymous volume", "anonymous volumes"));
    }
    out
}

fn parse_raw(lines: &[String], kind: Kind) -> Option<Table> {
    let header = lines.first()?;
    let cols = header_columns(header);
    let find = |name: &str| cols.iter().position(|(n, _)| n == name);
    let images = kind == Kind::Images;
    let wanted: Vec<&str> = match kind {
        Kind::Images => vec!["REPOSITORY", "TAG", "SIZE"],
        Kind::Containers => vec!["NAMES", "IMAGE", "STATUS", "PORTS"],
        Kind::Compose => vec!["NAME", "IMAGE", "STATUS", "PORTS"],
        Kind::Volumes => vec!["VOLUME NAME", "DRIVER"],
        Kind::Networks => vec!["NAME", "DRIVER", "SCOPE"],
    };
    let idx: Vec<usize> = wanted.iter().map(|n| find(n)).collect::<Option<Vec<_>>>()?;
    let mut rows = Vec::new();
    for line in &lines[1..] {
        if images {
            let repo = cell_at(line, cols[idx[0]].1, cols.get(idx[0] + 1).map(|c| c.1));
            let tag = cell_at(line, cols[idx[1]].1, cols.get(idx[1] + 1).map(|c| c.1));
            let size = cell_at(line, cols[idx[2]].1, cols.get(idx[2] + 1).map(|c| c.1));
            if repo.is_empty() {
                return None;
            }
            rows.push([format!("{repo}:{tag}"), size.to_string(), String::new(), String::new()]);
        } else {
            let mut cell = [String::new(), String::new(), String::new(), String::new()];
            for (slot, col) in idx.iter().enumerate() {
                let start = cols[*col].1;
                if row_width(line) < start {
                    return None;
                }
                cell[slot] = cell_at(line, start, cols.get(col + 1).map(|c| c.1)).to_string();
            }
            if cell[0].is_empty() {
                return None;
            }
            // Order in `rows`: name, image, status, ports.
            rows.push(cell);
        }
    }
    Some(Table { lines: lines.to_vec(), rows, kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::for_command;

    use crate::rewrite::testutil::v;

    // Laid out as docker lays a table out: each column its widest cell + 3 spaces.
    const PS: &[&str] = &[
        "CONTAINER ID   IMAGE         COMMAND                  CREATED       STATUS       PORTS                NAMES",
        "3f2a1c0b9d8e   postgres:16   \"docker-entrypoint.s…\"   2 hours ago   Up 2 hours   5432/tcp             db",
        "9b8e7d4c1a2b   nginx:1.27    \"/docker-entrypoint.…\"   3 hours ago   Up 3 hours   0.0.0.0:80->80/tcp   web",
    ];

    #[test]
    fn ultra_gives_the_count_and_name_image_status_ports_per_container() {
        let t = parse_raw(&v(PS), Kind::Containers).unwrap();
        assert_eq!(
            DockerTable.ultra(&t),
            v(&[
                "2 running",
                "db postgres:16 Up 2 hours 5432/tcp",
                "web nginx:1.27 Up 3 hours 0.0.0.0:80->80/tcp",
            ])
        );
    }

    #[test]
    fn normal_is_one_tab_between_cells_and_the_last_cell_is_kept() {
        let t = parse_raw(&v(PS), Kind::Containers).unwrap();
        let normal = DockerTable.normal(&t);
        assert!(normal[1].ends_with("\tdb"), "{normal:?}");
        assert_eq!(normal[1].matches('\t').count(), 6, "one TAB per boundary, seven cells");
        assert!(normal[1].contains("\"docker-entrypoint.s…\""), "the command is kept");
        assert_eq!(normal[1], "3f2a1c0b9d8e\tpostgres:16\t\"docker-entrypoint.s…\"\t2 hours ago\tUp 2 hours\t5432/tcp\tdb");
    }

    #[test]
    fn a_table_that_does_not_fit_docker_layout_is_kept_in_ultra_as_in_normal() {
        // T-301 #5: Normal keeps a table the layout cannot rebuild; Ultra must not summarise it either.
        let raw = v(&[
            "CONTAINER ID  IMAGE  STATUS  PORTS  NAMES",
            "3f2a1c0b9d8e  postgres:16  Up 2 hours  5432/tcp  db",
        ]);
        let t = parse_raw(&raw, Kind::Containers).unwrap();
        assert_eq!(DockerTable.normal(&t), raw);
        assert_eq!(DockerTable.ultra(&t), raw);
    }

    /// Rebuilds the docker table from its TAB cells: each column starts at the widest cell of
    /// the column (header included, display width) plus the gap, never narrower than 10.
    fn undo_tabs(normal: &[String]) -> Vec<String> {
        let rows: Vec<Vec<&str>> = normal.iter().map(|l| l.split('\t').collect()).collect();
        let n = rows[0].len();
        let mut starts = vec![0usize];
        for i in 0..n - 1 {
            let widest = rows.iter().map(|r| row_width(r[i])).max().unwrap_or(0);
            let last = *starts.last().unwrap();
            starts.push(last + (widest + 3).max(10));
        }
        rows.iter()
            .map(|cells| {
                let mut line = String::new();
                let mut col = 0;
                for (cell, at) in cells.iter().zip(&starts) {
                    while col < *at {
                        line.push(' ');
                        col += 1;
                    }
                    line.push_str(cell);
                    col += row_width(cell);
                }
                line
            })
            .collect()
    }

    #[test]
    fn a_wide_cjk_command_keeps_the_tab_layout_in_normal() {
        // T-301 #10: docker aligns by display width, so a CJK character before a column takes two
        // columns. Normal must still rebuild the table; the cells are cut at display columns.
        let raw = v(&[
            "CONTAINER ID   IMAGE     COMMAND          CREATED                  STATUS    PORTS     NAMES",
            "7749915ceeae   redis:7   \"中文测试命令\"   Less than a second ago   Created             t301-cjk",
        ]);
        let t = parse_raw(&raw, Kind::Containers).unwrap();
        let normal = DockerTable.normal(&t);
        assert_ne!(normal, raw, "the table is laid out as a TAB table, not kept as it is");
        assert_eq!(normal[1], "7749915ceeae\tredis:7\t\"中文测试命令\"\tLess than a second ago\tCreated\t\tt301-cjk");
        assert_eq!(undo_tabs(&normal), raw, "undoing the TABs gives the docker table back");
    }

    #[test]
    fn docker_images_list_repository_tag_and_size() {
        let raw = v(&[
            "REPOSITORY   TAG       IMAGE ID       CREATED       SIZE",
            "nginx        1.27      0123abcd4567   2 weeks ago   192MB",
        ]);
        let t = parse_raw(&raw, Kind::Images).unwrap();
        assert_eq!(DockerTable.ultra(&t), v(&["1 image", "nginx:1.27 192MB"]));
    }

    #[test]
    fn a_header_without_its_columns_is_not_parsed() {
        assert!(parse_raw(&v(&["hello", "x y"]), Kind::Containers).is_none());
        assert!(for_command("docker ps").is_some());
        assert!(!DockerTable.matches("docker logs web"));
    }
}
