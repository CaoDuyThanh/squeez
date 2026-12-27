//! `wget` rewriter (`docs/command-formats.md` section 2.5). The captures under
//! `tests/golden/rewrite/wget/` are REAL output of wget 1.x against a local Python
//! HTTP server: `wget_S` (`-S`, the server headers printed), `wget_plain_json` (the
//! default transfer progress), and `wget_q_json` (quiet, body on stdout).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "wget";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("wget has a family")
}

const CASES: [(&str, &str); 3] = [
    ("wget_S", "wget -S -O /dev/null http://127.0.0.1:8765/status.html"),
    ("wget_plain_json", "wget -O /dev/null http://127.0.0.1:8765/substitutions_snapshot.json"),
    ("wget_q_json", "wget -q -O - http://127.0.0.1:8765/substitutions_snapshot.json"),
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
fn a_transfer_says_its_status_type_size_and_destination() {
    let cmd = CASES[1].1;
    let raw = raw_case(FAMILY, "wget_plain_json");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra, vec!["200 OK | application/json | 8506 bytes".to_string(), "saved /dev/null".to_string()]);
}

#[test]
fn the_minus_s_headers_give_the_status_of_the_page() {
    let cmd = CASES[0].1;
    let raw = raw_case(FAMILY, "wget_S");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "200 OK | text/html | 162 bytes");
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["wget: unable to resolve host address 'nowhere'".into()];
    assert!(family("wget http://nowhere").render("wget http://nowhere", &garbage, Level::Normal).is_none());
}
