//! `kubectl get` tables (`docs/command-formats.md` section 2.4).
//!
//! The table is read by its header (`columns::header_columns`). `NAME` and `STATUS`
//! are needed; `NAMESPACE`, `READY`, `RESTARTS` and `AGE` are used when present.
//!
//! `kubectl get events` (`LAST SEEN TYPE REASON OBJECT MESSAGE`) is the same table
//! with the object as the item: a `Warning` event is not ready, and its MESSAGE is
//! kept in Ultra, since that message is the failure.
//!
//! Normal: the T-259 column rule. Ultra: `N items`, then one line per item
//! `[namespace/]name status restarts age`, the items that are not ready first
//! (`READY` with fewer ready than total), at most 40 then `+N more`.

use super::columns::{counted, more_marker};
use super::paths::{is_program};
use crate::rewrite::columns::{cell_at, header_columns, no_ws, tab_layout};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

const ULTRA_ITEMS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub namespace: Option<String>,
    pub name: String,
    pub ready: bool,
    pub status: String,
    pub restarts: String,
    pub age: String,
    /// The MESSAGE of a `Warning` event (events only).
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub lines: Vec<String>,
    pub items: Vec<Item>,
}

pub struct KubectlGet;

impl Rewriter for KubectlGet {
    type Model = Table;

    fn name(&self) -> &'static str {
        "kubectl_get"
    }

    /// `kubectl get ...` (not `logs`, `describe`, `apply` and the like).
    fn matches(&self, cmd: &str) -> bool {
        let words: Vec<&str> = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time")
            .collect();
        match words.as_slice() {
            [first, sub, ..] => is_program(first, "kubectl") && *sub == "get",
            _ => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Table> {
        parse_raw(lines)
    }

    /// The TAB layout (entry 11, T-285): a column is its widest cell + 3 spaces, with no
    /// minimum width (unlike docker's: `READY` is 8 wide). A table the layout cannot
    /// rebuild stays as it is.
    fn normal(&self, t: &Table) -> Vec<String> {
        tab_layout(&t.lines, 0, 3).unwrap_or_else(|| t.lines.clone())
    }

    fn ultra(&self, t: &Table) -> Vec<String> {
        let mut items: Vec<&Item> = t.items.iter().collect();
        items.sort_by_key(|i| i.ready);
        let mut out = vec![counted(t.items.len(), "item", "items")];
        for i in items.iter().take(ULTRA_ITEMS) {
            let name = match &i.namespace {
                Some(ns) => format!("{ns}/{}", i.name),
                None => i.name.clone(),
            };
            let mut line = [name, i.status.clone(), i.restarts.clone(), i.age.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<String>>()
                .join(" ");
            if let Some(m) = i.message.as_deref().filter(|m| !m.is_empty()) {
                line.push(' ');
                line.push_str(m);
            }
            out.push(line);
        }
        if items.len() > ULTRA_ITEMS {
            out.push(more_marker(items.len() - ULTRA_ITEMS));
        }
        out
    }

    /// The words of each row, spacing aside (Normal re-spaces the header as well, so
    /// the columns are not read here). The header only has to name a table.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let header = cleaned.first()?;
        // Any padded table with a NAME header (T-300 #9), or an events table.
        let table = header.contains("NAME") || (header.contains("REASON") && header.contains("MESSAGE"));
        if !table {
            return None;
        }
        Some(cleaned.iter().enumerate().map(|(i, l)| format!("row{i}|{}", no_ws(l))).collect())
    }
}

fn parse_raw(lines: &[String]) -> Option<Table> {
    let header = lines.first()?;
    let cols = header_columns(header);
    let find = |name: &str| cols.iter().position(|(n, _)| n == name);
    if find("OBJECT").is_some() && find("REASON").is_some() && find("MESSAGE").is_some() {
        return parse_events(lines, &cols);
    }
    let name_col = find("NAME")?;
    // STATUS is optional (a service or a config map has none).
    let status_col = find("STATUS");
    let ns_col = find("NAMESPACE");
    let ready_col = find("READY");
    // A node table has ROLES and no READY: a node is ready when its STATUS says `Ready`
    // (`Ready,SchedulingDisabled` too), so a NotReady node is listed first (T-300 #9).
    let is_nodes = find("ROLES").is_some();
    let restarts_col = find("RESTARTS");
    let age_col = find("AGE");
    let cell = |line: &str, col: usize| cell_at(line, cols[col].1, cols.get(col + 1).map(|c| c.1)).to_string();
    let mut items = Vec::new();
    for line in &lines[1..] {
        let name = cell(line, name_col);
        if name.is_empty() {
            return None;
        }
        let ready = match ready_col {
            Some(c) => {
                let v = cell(line, c);
                let (a, b) = v.split_once('/')?;
                a.parse::<u32>().ok()? == b.parse::<u32>().ok()?
            }
            None if is_nodes => {
                let s = status_col.map(|c| cell(line, c)).unwrap_or_default();
                s == "Ready" || s.starts_with("Ready,")
            }
            None => true,
        };
        items.push(Item {
            namespace: ns_col.map(|c| cell(line, c)),
            name,
            ready,
            status: status_col.map(|c| cell(line, c)).unwrap_or_default(),
            restarts: restarts_col.map(|c| cell(line, c)).unwrap_or_default(),
            age: age_col.map(|c| cell(line, c)).unwrap_or_default(),
            message: None,
        });
    }
    Some(Table { lines: lines.to_vec(), items })
}

/// `kubectl get events`: the object is the item, the reason its status, the type
/// decides readiness (`Normal` is ready, `Warning` is not). A type of neither word
/// is not understood.
fn parse_events(lines: &[String], cols: &[(String, usize)]) -> Option<Table> {
    let find = |name: &str| cols.iter().position(|(n, _)| n == name);
    let cell = |line: &str, col: usize| cell_at(line, cols[col].1, cols.get(col + 1).map(|c| c.1)).to_string();
    let ns_col = find("NAMESPACE");
    let age_col = find("LAST SEEN");
    let type_col = find("TYPE")?;
    let reason_col = find("REASON")?;
    let object_col = find("OBJECT")?;
    let message_col = find("MESSAGE")?;
    let mut items = Vec::new();
    for line in &lines[1..] {
        let object = cell(line, object_col);
        let kind = cell(line, type_col);
        if object.is_empty() || (kind != "Normal" && kind != "Warning") {
            return None;
        }
        let warning = kind == "Warning";
        items.push(Item {
            namespace: ns_col.map(|c| cell(line, c)),
            name: object,
            ready: !warning,
            status: cell(line, reason_col),
            restarts: String::new(),
            age: age_col.map(|c| cell(line, c)).unwrap_or_default(),
            message: warning.then(|| cell(line, message_col)),
        });
    }
    Some(Table { lines: lines.to_vec(), items })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    // Laid out as kubectl lays a table out: each column its widest cell + 3 spaces (the
    // TAB layout checks this rule; a table that breaks it is kept as it is).
    const PODS: &[&str] = &[
        "NAMESPACE      NAME                READY   STATUS             RESTARTS   AGE",
        "default        api-server-0-0      1/1     Running            0          1d",
        "cert-manager   grafana-68ac-f134   0/1     CrashLoopBackOff   4          1d",
        "kube-system    worker-1a2b-3c4d    1/1     Running            1          1d",
    ];

    #[test]
    fn non_ready_items_come_first_with_name_status_restarts_and_age() {
        let t = parse_raw(&v(PODS)).unwrap();
        assert_eq!(
            KubectlGet.ultra(&t),
            v(&[
                "3 items",
                "cert-manager/grafana-68ac-f134 CrashLoopBackOff 4 1d",
                "default/api-server-0-0 Running 0 1d",
                "kube-system/worker-1a2b-3c4d Running 1 1d",
            ])
        );
    }

    #[test]
    fn normal_keeps_the_cells_one_tab_apart() {
        // The TAB layout (T-285): the padding is gone, one TAB between cells, the age last.
        let t = parse_raw(&v(PODS)).unwrap();
        let normal = KubectlGet.normal(&t);
        assert_eq!(normal[1], "default\tapi-server-0-0\t1/1\tRunning\t0\t1d");
    }

    #[test]
    fn a_table_without_name_and_status_is_not_parsed() {
        assert!(parse_raw(&v(&["hello world", "x y"])).is_none());
        assert!(KubectlGet.matches("kubectl get pods -A"));
        assert!(!KubectlGet.matches("kubectl logs api"));
    }
}
