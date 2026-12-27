//! `curl` rewriter (`docs/command-formats.md` section 2.5). The captures under
//! `tests/golden/rewrite/curl/` are REAL output of curl against a local Python HTTP
//! server serving squeez's own JSON and an HTML page: a JSON object with headers, a
//! 404 with its HTML error page, an HTML page, a larger JSON object, and a body-only
//! JSON response (`curl -s`, no headers).

use crate::common;

use common::rewrite::*;
use squeez::rewrite::{for_command, Family, Level};

const FAMILY: &str = "curl";

fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("curl has a family")
}

const CASES: [(&str, &str); 5] = [
    ("curl_i_json", "curl -s -i http://127.0.0.1:8765/substitutions_snapshot.json"),
    ("curl_i_html", "curl -s -i http://127.0.0.1:8765/status.html"),
    ("curl_i_404", "curl -s -i http://127.0.0.1:8765/missing.json"),
    ("curl_i_bench", "curl -s -i http://127.0.0.1:8765/benchmark_report.json"),
    ("curl_s_json", "curl -s http://127.0.0.1:8765/substitutions_snapshot.json"),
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
fn the_json_capture_reports_its_status_size_and_shape() {
    let cmd = CASES[0].1;
    let raw = raw_case(FAMILY, "curl_i_json");
    let ultra = family(cmd).render(cmd, &raw, Level::Ultra).unwrap();
    assert_eq!(ultra[0], "200 OK | application/json | 8506 bytes");
    assert!(ultra[1].starts_with("object: 5 keys: "), "{ultra:?}");
}

#[test]
fn the_error_page_keeps_its_status_line_in_normal() {
    let cmd = CASES[2].1;
    let raw = raw_case(FAMILY, "curl_i_404");
    let normal = family(cmd).render(cmd, &raw, Level::Normal).unwrap();
    assert_eq!(normal[0], "HTTP/1.0 404 File not found");
    assert!(normal.iter().any(|l| l.starts_with("Content-Length: ")));
}

#[test]
fn garbage_falls_back_to_the_generic_renderer() {
    let garbage: Vec<String> = vec!["curl: (6) Could not resolve host: nowhere".into()];
    assert!(family("curl https://nowhere").render("curl https://nowhere", &garbage, Level::Normal).is_none());
}
