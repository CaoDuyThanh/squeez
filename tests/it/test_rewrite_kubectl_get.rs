//! `kubectl get` tables (`docs/command-formats.md` section 2.4).
//!
//! Captures: `kubectl_pods` is the bench fixture (synthetic: kubectl is not installed
//! on this machine). `kubectl_events` is SYNTHETIC too (`kubectl get events -A`
//! layout, generated with fixed column offsets); three of its MESSAGE cells hold
//! double spaces, and those must come out byte-identical in Normal and, for the
//! Warning events, in Ultra.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "kubectl_get";
const PODS_CMD: &str = "kubectl get pods -A";
const EVENTS_CMD: &str = "kubectl get events -A";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("kubectl get has a family")
}

/// A pods row is `namespace name READY ...`; not ready when the ready count is short.
fn not_ready(row: &str) -> Option<String> {
    let f: Vec<&str> = row.split_whitespace().collect();
    let (ready, total) = f[2].split_once('/')?;
    (ready != total).then(|| format!("{}/{}", f[0], f[1]))
}

#[test]
fn golden_and_oracles_on_every_fixture() {
    for (case, cmd) in [("kubectl_pods", PODS_CMD), ("kubectl_events", EVENTS_CMD)] {
        let raw = raw_case(FAMILY, case);
        let f = family(cmd);
        let normal = f.render(cmd, &raw, Level::Normal).expect("parsable");
        let ultra = f.render(cmd, &raw, Level::Ultra).expect("parsable");
        assert_golden(FAMILY, case, &normal, &ultra);
        assert_normal_lossless(f, cmd, &raw);
        assert_deterministic(f, cmd, &raw);
        assert_never_larger(f, cmd, &raw);
    }
}

#[test]
fn ultra_lists_the_not_ready_pods_first_then_forty_then_the_rest() {
    let raw = raw_case(FAMILY, "kubectl_pods");
    let ultra = family(PODS_CMD).render(PODS_CMD, &raw, Level::Ultra).unwrap();
    let items = raw.len() - 1;
    assert_eq!(ultra[0], format!("{items} items"));
    let not_ready_names: Vec<String> = raw[1..].iter().filter_map(|r| not_ready(r)).collect();
    assert!(!not_ready_names.is_empty(), "the capture has pods that are not ready");
    for (i, name) in not_ready_names.iter().enumerate() {
        assert!(ultra[1 + i].starts_with(name), "not-ready pod {name} is item {i}: {ultra:?}");
    }
    assert_eq!(ultra[41], format!("+{} more", items - 40));
}

#[test]
fn events_keep_the_double_spaced_message_byte_for_byte_in_normal() {
    let raw = raw_case(FAMILY, "kubectl_events");
    let normal = family(EVENTS_CMD).render(EVENTS_CMD, &raw, Level::Normal).unwrap();
    let at = raw[0].find("MESSAGE").expect("the events table has a MESSAGE column");
    assert_eq!(
        raw.iter().filter(|l| l[at..].contains("  ")).count(),
        3,
        "the fixture has three double-spaced messages"
    );
    for (i, line) in raw.iter().enumerate().skip(1) {
        let message = line[at..].trim_end();
        assert!(normal[i].ends_with(message), "row {i} keeps its message: {normal:?}");
    }
}

#[test]
fn ultra_keeps_the_warning_messages_and_drops_the_normal_ones() {
    let raw = raw_case(FAMILY, "kubectl_events");
    let ultra = family(EVENTS_CMD).render(EVENTS_CMD, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], format!("{} items", raw.len() - 1));
    // Warnings first, in their order in the capture.
    assert!(ultra[1].starts_with("cert-manager/pod/grafana-68ac-f134 BackOff"), "{ultra:?}");
    assert!(ultra[3].starts_with("kube-system/pod/worker-1a2b-3c4d FailedScheduling"), "{ultra:?}");
    let joined = ultra.join("\n");
    for message in [
        "Back-off  restarting  failed container grafana in pod grafana-68ac-f134_cert-manager(a1b2c3)",
        "Readiness probe failed:  HTTP probe failed with statuscode: 503",
        "0/3 nodes are available:  3 Insufficient memory.",
    ] {
        assert!(joined.contains(message), "Ultra dropped {message:?}");
    }
    assert!(!joined.contains("Successfully assigned"), "a Normal event's message is not in Ultra");
}

#[test]
fn garbage_is_not_a_table() {
    let garbage = vec!["hello".to_string(), "world".to_string()];
    assert!(family(PODS_CMD).render(PODS_CMD, &garbage, Level::Normal).is_none());
}

// ── T-300 #9: a NotReady node floats first (nodes have STATUS, not READY), and a padded table
// with a header gets the tab layout even without a STATUS column (svc, deploy, cm, ingress). ──

#[test]
fn a_not_ready_node_is_listed_first_in_ultra() {
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_kubectl_nodes_synthetic").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let ultra = for_command(&case.command).unwrap().render(&case.command, &raw, Level::Ultra).expect("parsable");
    assert!(ultra[1].starts_with("node-b NotReady"), "the NotReady node first: {ultra:?}");
}

#[test]
fn a_table_without_a_status_column_gets_the_tab_layout_and_its_items() {
    let case = common::testcase::load().into_iter().find(|c| c.name == "dockertab_kubectl_svc_synthetic").expect("the row");
    let raw: Vec<String> = case.original.lines().map(String::from).collect();
    let normal = for_command(&case.command).unwrap().render(&case.command, &raw, Level::Normal).expect("parsable");
    assert_ne!(normal, raw, "the tab layout is applied to a padded table with a header");
    let ultra = for_command(&case.command).unwrap().render(&case.command, &raw, Level::Ultra).expect("parsable");
    assert_eq!(ultra[0], "2 items", "{ultra:?}");
    assert!(ultra.iter().any(|l| l == "api 3d"), "{ultra:?}");
}
