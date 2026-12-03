//! `wget` (`docs/command-formats.md` section 2.5). httpie (`http`) is not in this
//! family: it is not installed on the machine that wrote it, so its output is
//! unverified and it keeps the generic renderer.
//!
//! Two shapes are read:
//!
//! - a transfer (the default, and `-S`): the `--DATE--  URL` line, the connection and
//!   request lines, the response status (`... awaiting response... 200 OK`, or the
//!   indented `  HTTP/1.0 200 OK` of `-S`), the `Length:` line, the progress line,
//!   and `DATE (speed) - 'file' saved [N/N]`;
//! - a quiet run (`-q -O -`): the body alone, read as curl reads a body.
//!
//! Normal: the transfer verbatim (its progress lines are facts of the run), or the
//! body verbatim. Ultra: for a transfer `200 OK | text/html | 162 bytes` then
//! `saved /dev/null`; for a body the curl view of it (shape, or title and text).

use crate::rewrite::{Facts, Rewriter};
use super::paths::{is_program};
use crate::strategies::normal;

use super::curl::{self, Response};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Transfer {
        lines: Vec<String>,
        status: Option<String>,
        content_type: Option<String>,
        length: Option<usize>,
        saved_to: Option<String>,
    },
    Body(Vec<String>),
}

pub struct Wget;

impl Rewriter for Wget {
    type Model = Output;

    fn name(&self) -> &'static str {
        "wget"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "wget"),
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Output> {
        if lines.first().is_some_and(|l| l.starts_with("wget: ")) {
            return None;
        }
        if lines.first().is_some_and(|l| is_transfer_start(l)) {
            return parse_transfer(lines);
        }
        Some(Output::Body(lines.to_vec()))
    }

    fn normal(&self, o: &Output) -> Vec<String> {
        match o {
            Output::Transfer { lines, .. } => lines.clone(),
            Output::Body(lines) => lines.clone(),
        }
    }

    fn ultra(&self, o: &Output) -> Vec<String> {
        match o {
            Output::Transfer { status, content_type, length, saved_to, .. } => {
                let mut head = Vec::new();
                if let Some(s) = status {
                    head.push(s.clone());
                }
                if let Some(t) = content_type {
                    head.push(t.clone());
                }
                if let Some(n) = length {
                    head.push(format!("{n} bytes"));
                }
                let mut out = vec![head.join(" | ")];
                if let Some(f) = saved_to {
                    out.push(format!("saved {f}"));
                }
                out
            }
            Output::Body(lines) => {
                let response = Response { status: None, headers: vec![], body: lines.clone() };
                curl::ultra_of(&response)
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        Some(cleaned.into_iter().map(|l| format!("line:{l}")).collect())
    }
}

/// `--2026-11-27 17:51:35--  http://...`
fn is_transfer_start(l: &str) -> bool {
    l.starts_with("--") && l.contains("--  http")
}

fn parse_transfer(lines: &[String]) -> Option<Output> {
    let mut status = None;
    let mut content_type = None;
    let mut length = None;
    let mut saved_to = None;
    for l in lines {
        let t = l.trim_start();
        let inline = l.split("response... ").nth(1).map(str::trim).filter(|s| !s.is_empty());
        if let (true, Some(s)) = (l.contains("awaiting response"), inline) {
            status = Some(s.to_string());
        } else if t.starts_with("HTTP/") && status.is_none() {
            status = Some(t.split_once(' ').map(|(_, rest)| rest.to_string()).unwrap_or_default());
        } else if let Some(rest) = t.strip_prefix("Length: ") {
            length = rest.split_whitespace().next().and_then(|n| n.parse().ok());
            content_type = rest.split_once('[').and_then(|(_, ct)| ct.strip_suffix(']')).map(str::to_string);
        } else if let Some(pos) = t.find(" saved [") {
            let name = t[..pos].rsplit(' ').next().unwrap_or("").trim_matches('\'').to_string();
            saved_to = Some(name);
            if length.is_none() {
                let bytes = t[pos + " saved [".len()..].split('/').next().unwrap_or("");
                length = bytes.parse().ok();
            }
        }
    }
    Some(Output::Transfer { lines: lines.to_vec(), status, content_type, length, saved_to })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    const PLAIN: &str = "--2026-11-27 17:51:35--  http://127.0.0.1:8765/substitutions_snapshot.json
Connecting to 127.0.0.1:8765... connected.
HTTP request sent, awaiting response... 200 OK
Length: 8506 (8.3K) [application/json]
Saving to: '/dev/null'

     0K ........                                              100% 65.4M=0s

2026-11-27 17:51:35 (65.4 MB/s) - '/dev/null' saved [8506/8506]
";

    #[test]
    fn a_transfer_is_verbatim_in_normal_and_status_type_size_in_ultra() {
        let raw = v(&PLAIN.lines().collect::<Vec<_>>());
        let o = Wget.parse("wget -O /dev/null http://x", &raw).unwrap();
        assert_eq!(Wget.normal(&o), raw);
        assert_eq!(Wget.ultra(&o), v(&["200 OK | application/json | 8506 bytes", "saved /dev/null"]));
    }

    #[test]
    fn server_headers_from_minus_s_give_the_status() {
        let raw = v(&[
            "--2026-11-27 17:51:24--  http://127.0.0.1:8765/status.html",
            "HTTP request sent, awaiting response... ",
            "  HTTP/1.0 200 OK",
            "  Content-type: text/html",
            "Length: 162 [text/html]",
            "Saving to: '/dev/null'",
        ]);
        let o = Wget.parse("wget -S -O /dev/null http://x", &raw).unwrap();
        assert_eq!(Wget.ultra(&o)[0], "200 OK | text/html | 162 bytes");
    }

    #[test]
    fn a_quiet_body_is_read_like_curl() {
        let raw = v(&["<!doctype html>", "<html><head><title>Hi</title></head><body>x</body></html>"]);
        let o = Wget.parse("wget -q -O - http://x", &raw).unwrap();
        assert!(Wget.ultra(&o).iter().any(|l| l.starts_with("title: Hi")));
    }

    #[test]
    fn errors_and_other_tools_are_not_this_family() {
        assert!(Wget.parse("wget http://nowhere", &v(&["wget: unable to resolve host address 'nowhere'"])).is_none());
        assert!(Wget.matches("wget -qO- http://x"));
        assert!(!Wget.matches("curl http://x"));
    }
}
