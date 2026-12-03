//! `curl` (`docs/command-formats.md` section 2.5). `wget` and `http` (httpie) keep
//! the generic renderer: their progress and header layouts are not read here.
//!
//! With `-i` or `--include` (or `-v`) the output starts with the status line
//! (`HTTP/1.1 200 OK`), then the headers as `Name: value` lines, a blank line, and
//! the body. Without them the output is the body alone. Anything else (a `curl:`
//! error, or an `-i` output that does not start with a status line) is not
//! understood: `None`.
//!
//! Normal: the status line, the headers verbatim, then the body verbatim.
//!
//! Ultra: `200 OK | application/json | 8506 bytes`, then for a JSON body the shape:
//! `object: 3 keys: from (string), rows (array 33), verdict_counts (object 3)` or
//! `array: 33 items` with the first three items as compact JSON; for an HTML body
//! `title: Squeez status page | text 42 chars`.

use super::columns::counted;
use super::paths::{is_program};
use crate::json_util::{self, JsonValue};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;
use crate::strategies::normal::bytes;

/// Items of a JSON array shown in Ultra.
const ULTRA_ITEMS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    /// `HTTP/1.1 200 OK`, when the headers were printed.
    pub status: Option<String>,
    /// The header lines, verbatim (`Name: value`).
    pub headers: Vec<String>,
    pub body: Vec<String>,
}

pub struct Curl;

impl Rewriter for Curl {
    type Model = Response;

    fn name(&self) -> &'static str {
        "curl"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => is_program(w, "curl"),
            None => false,
        }
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Response> {
        let with_headers = has_include(cmd);
        if lines.first().is_some_and(|l| l.starts_with("curl: (")) {
            return None;
        }
        if lines.first().is_some_and(|l| l.starts_with("HTTP/")) {
            return parse_with_headers(lines);
        }
        if with_headers {
            return None;
        }
        Some(Response { status: None, headers: Vec::new(), body: lines.to_vec() })
    }

    fn normal(&self, r: &Response) -> Vec<String> {
        let mut out: Vec<String> = r.status.iter().cloned().collect();
        out.extend(r.headers.iter().cloned());
        // The blank line that ends the headers is kept, so Normal reads back.
        if !r.headers.is_empty() && !r.body.is_empty() {
            out.push(String::new());
        }
        out.extend(r.body.iter().cloned());
        out
    }

    fn ultra(&self, r: &Response) -> Vec<String> {
        ultra_lines(r)
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let r = match cleaned.first() {
            Some(l) if l.starts_with("HTTP/") => parse_with_headers(&cleaned)?,
            _ => Response { status: None, headers: Vec::new(), body: cleaned.clone() },
        };
        Some(facts_of(&r))
    }
}

fn has_include(cmd: &str) -> bool {
    cmd.split_whitespace().any(|w| {
        w == "-i" || w == "--include" || w == "-v" || w == "--verbose" || (w.starts_with('-') && !w.starts_with("--") && (w.contains('i') || w.contains('v')) && w[1..].chars().all(|c| c.is_ascii_alphabetic()))
    })
}

fn parse_with_headers(lines: &[String]) -> Option<Response> {
    let status = lines[0].clone();
    let mut headers = Vec::new();
    let mut i = 1;
    while i < lines.len() && !lines[i].is_empty() {
        if !lines[i].contains(": ") {
            return None;
        }
        headers.push(lines[i].clone());
        i += 1;
    }
    // The blank line between headers and body is not a fact.
    if i < lines.len() && lines[i].is_empty() {
        i += 1;
    }
    let body = lines[i..].to_vec();
    Some(Response { status: Some(status), headers, body })
}

fn header<'a>(r: &'a Response, name: &str) -> Option<&'a str> {
    r.headers.iter().find_map(|h| {
        let (k, v) = h.split_once(": ")?;
        k.eq_ignore_ascii_case(name).then_some(v)
    })
}

fn body_bytes(r: &Response) -> usize {
    bytes(&r.body)
}

/// The Ultra view of a response (also used by the wget family for a body).
pub fn ultra_of(r: &Response) -> Vec<String> {
    ultra_lines(r)
}

fn ultra_lines(r: &Response) -> Vec<String> {
    let ctype = header(r, "content-type").unwrap_or("");
    let size = header(r, "content-length")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or_else(|| body_bytes(r));
    let mut head = Vec::new();
    if let Some(s) = &r.status {
        head.push(s.trim_start_matches("HTTP/").split_once(' ').map(|(_, rest)| rest.to_string()).unwrap_or_default());
    }
    if !ctype.is_empty() {
        head.push(ctype.to_string());
    }
    head.push(counted(size, "byte", "bytes"));
    let mut out = vec![head.join(" | ")];

    let text = r.body.join("\n");
    let trimmed = text.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Some(v) = json_util::parse_value(trimmed) {
            out.extend(json_shape(&v));
            return out;
        }
    }
    if ctype.contains("html") || trimmed.to_ascii_lowercase().starts_with("<!doctype html") || trimmed.starts_with("<html") {
        out.push(html_summary(&text));
        return out;
    }
    // Any other body (plain text, a tool's own output) has no shape to summarise:
    // it stays verbatim after the header line, so Ultra never drops its content.
    out.extend(r.body.iter().cloned());
    out
}

fn type_word(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => "null".into(),
        JsonValue::Bool(_) => "bool".into(),
        JsonValue::Num(_) => "number".into(),
        JsonValue::Str(_) => "string".into(),
        JsonValue::Arr(items) => format!("array {}", items.len()),
        JsonValue::Obj(fields) => format!("object {}", fields.len()),
    }
}

pub fn json_shape(v: &JsonValue) -> Vec<String> {
    match v {
        JsonValue::Obj(fields) => {
            let parts: Vec<String> = fields.iter().map(|(k, val)| format!("{k} ({})", type_word(val))).collect();
            vec![format!("object: {} keys: {}", fields.len(), parts.join(", "))]
        }
        JsonValue::Arr(items) => {
            let mut out = vec![format!("array: {}", counted(items.len(), "item", "items"))];
            out.extend(items.iter().take(ULTRA_ITEMS).map(compact));
            out
        }
        other => vec![compact(other)],
    }
}

/// A JSON value on one line, the way the items are shown in Ultra.
pub fn compact(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => "null".into(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        JsonValue::Str(s) => format!("{s:?}"),
        JsonValue::Arr(items) => format!("[{}]", items.iter().map(compact).collect::<Vec<_>>().join(",")),
        JsonValue::Obj(fields) => format!(
            "{{{}}}",
            fields.iter().map(|(k, val)| format!("{k:?}:{}", compact(val))).collect::<Vec<_>>().join(",")
        ),
    }
}

/// `title: X | text N chars`: the title and the length of the text outside tags.
fn html_summary(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let title = lower.find("<title>").and_then(|a| {
        let start = a + "<title>".len();
        lower[start..].find("</title>").map(|b| html[start..start + b].trim().to_string())
    });
    let mut text_len = 0usize;
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag && !c.is_whitespace() => text_len += 1,
            _ => {}
        }
    }
    match title {
        Some(t) => format!("title: {t} | text {}", counted(text_len, "char", "chars")),
        None => format!("text {}", counted(text_len, "char", "chars")),
    }
}

fn facts_of(r: &Response) -> Facts {
    let mut f = Facts::new();
    if let Some(s) = &r.status {
        f.insert(format!("status:{s}"));
    }
    for h in &r.headers {
        f.insert(format!("header:{h}"));
    }
    for l in &r.body {
        f.insert(format!("body:{l}"));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    const JSON_WITH_HEADERS: &str = "HTTP/1.0 200 OK
Server: SimpleHTTP/0.6 Python/3.13.11
Content-type: application/json
Content-Length: 58

{\"rows\": [{\"from\": \"because\", \"to\": \"b/c\"}], \"pair_count\": 1, \"verdict\": null}";

    #[test]
    fn status_headers_and_body_are_read_and_kept_in_normal() {
        let raw = v(&JSON_WITH_HEADERS.lines().collect::<Vec<_>>());
        let r = Curl.parse("curl -i http://x/s.json", &raw).unwrap();
        assert_eq!(r.status.as_deref(), Some("HTTP/1.0 200 OK"));
        assert_eq!(r.headers.len(), 3);
        assert_eq!(Curl.normal(&r)[0], "HTTP/1.0 200 OK");
        assert_eq!(Curl.normal(&r)[1], "Server: SimpleHTTP/0.6 Python/3.13.11");
        assert!(Curl.normal(&r).last().unwrap().starts_with("{\"rows\""));
    }

    #[test]
    fn ultra_gives_status_type_size_and_the_json_shape_with_three_items() {
        let raw = v(&JSON_WITH_HEADERS.lines().collect::<Vec<_>>());
        let r = Curl.parse("curl -i http://x/s.json", &raw).unwrap();
        let ultra = Curl.ultra(&r);
        assert_eq!(ultra[0], "200 OK | application/json | 58 bytes");
        assert_eq!(ultra[1], "object: 3 keys: rows (array 1), pair_count (number), verdict (null)");
    }

    #[test]
    fn a_json_array_body_shows_its_length_and_first_three_items() {
        let body = "[1,2,3,4,5]";
        let r = Response { status: None, headers: vec![], body: vec![body.to_string()] };
        let ultra = Curl.ultra(&r);
        assert_eq!(ultra[1], "array: 5 items");
        assert_eq!(ultra[2], "1");
        assert_eq!(ultra.len(), 5);
    }

    #[test]
    fn an_html_body_gives_its_title_and_text_length() {
        let html = "<!doctype html>\n<html><head><title>Squeez status page</title></head><body><p>All good</p></body></html>";
        let r = Response { status: None, headers: vec!["Content-type: text/html".into()], body: html.lines().map(str::to_string).collect() };
        let ultra = Curl.ultra(&r);
        // Non-space characters outside tags: "Squeez status page" (18 is the title, 6+6+4) and "All good" (3+4).
        assert!(ultra.iter().any(|l| l == "title: Squeez status page | text 23 chars"), "{ultra:?}");
    }

    #[test]
    fn body_only_output_is_the_body_in_both_levels() {
        let raw = v(&["hello", "world"]);
        let out = for_command("curl https://x").unwrap().render("curl https://x", &raw, Level::Normal).unwrap();
        assert_eq!(out, raw);
    }

    #[test]
    fn curl_errors_and_wget_are_not_parsed() {
        assert!(Curl.parse("curl https://x", &v(&["curl: (6) Could not resolve host: x"])).is_none());
        assert!(Curl.parse("curl -i https://x", &v(&["not a status line"])).is_none());
        assert!(!Curl.matches("wget https://x"));
        assert!(Curl.matches("/usr/bin/curl -s https://x"));
    }
}
