//! Shipped DSL rules as Ultra-only filters (`docs/command-formats.md` section 2.5).
//! `systemctl_status` and `rsync_transfer` are the bench fixtures
//! (`bench/fixtures/`, captured from those tools' output shape). `ping_loopback` is
//! a REAL capture: `ping -c 3 127.0.0.1` on this machine.

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "dsl_pack";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("a shipped rule's command has a family")
}

const CASES: [(&str, &str); 3] = [
    ("systemctl_status", "systemctl status nginx"),
    ("rsync_transfer", "rsync -av src/ dest/"),
    ("ping_loopback", "ping -c 3 127.0.0.1"),
];

#[test]
fn every_capture_has_its_golden_and_its_oracles() {
    for (case, cmd) in CASES {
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
fn normal_is_verbatim_and_the_rule_shortens_only_ultra() {
    for (case, cmd) in CASES {
        let raw = raw_case(FAMILY, case);
        let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
        assert_eq!(normal, raw, "{case}: Normal keeps every line");
    }
    let raw = raw_case(FAMILY, "ping_loopback");
    let ultra = family("ping -c 3 127.0.0.1").render("ping -c 3 127.0.0.1", &raw, Level::Ultra).unwrap();
    assert!(ultra.len() <= raw.len());
}
