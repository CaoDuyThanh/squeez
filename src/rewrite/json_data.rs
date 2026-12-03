//! JSON printed by `jq`, and by the cloud CLIs `gh`, `aws`, `gcloud` and `az`
//! (`docs/command-formats.md` section 2.5).
//!
//! The output must be one JSON document (pretty or compact); anything else is not
//! understood: `None`, the generic renderer.
//!
//! Normal: a top-level array of uniform flat objects becomes the TOON table of
//! `strategies::toon` (no row count), but only when it decodes back to exactly the
//! same keys and cells and is shorter; every other document is kept verbatim. TOON
//! is not applied inside a nested array.
//!
//! Ultra: the shape of the document. An object: its key count and each key with its
//! type (`rows (array 33)`). An array: its length and the first three items as
//! compact JSON. A scalar: verbatim.

use super::columns::counted;
use super::paths::{base_name};
use crate::json_util::{self, JsonValue};
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::{normal, toon};

use super::curl::{compact, json_shape};

/// The commands whose output is JSON when asked for it.
const JSON_TOOLS: [&str; 5] = ["jq", "gh", "aws", "gcloud", "az"];

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    /// The cleaned lines, verbatim.
    pub lines: Vec<String>,
    pub value: JsonValue,
}

pub struct JsonData;

impl Rewriter for JsonData {
    type Model = Document;

    fn name(&self) -> &'static str {
        "json_data"
    }

    fn matches(&self, cmd: &str) -> bool {
        let mut words = cmd
            .split_whitespace()
            .filter(|w| !w.contains('=') && *w != "env" && *w != "time");
        match words.next() {
            Some(w) => {
                let base = base_name(w);
                JSON_TOOLS.contains(&base)
            }
            None => false,
        }
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Document> {
        let text = lines.join("\n");
        let value = json_util::parse_value(text.trim())?;
        Some(Document { lines: lines.to_vec(), value })
    }

    fn normal(&self, d: &Document) -> Vec<String> {
        if let JsonValue::Arr(_) = d.value {
            let text = d.lines.join("\n");
            if let Some(table) = toon::try_to_toon_uncounted(text.trim()) {
                return table.lines().map(str::to_string).collect();
            }
        }
        d.lines.clone()
    }

    fn ultra(&self, d: &Document) -> Vec<String> {
        match &d.value {
            JsonValue::Obj(_) => json_shape(&d.value),
            JsonValue::Arr(items) => {
                let mut out = vec![format!("array: {}", counted(items.len(), "item", "items"))];
                out.extend(items.iter().take(3).map(compact));
                out
            }
            _ => d.lines.clone(),
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let text = cleaned.join("\n");
        // The TOON table of a top-level array reads back to its rows.
        if is_toon_header(cleaned.first()?) {
            let (keys, rows) = toon::decode_uncounted(text.trim())?;
            return Some(facts_of_rows(&keys, &rows));
        }
        let value = json_util::parse_value(text.trim())?;
        if let JsonValue::Arr(_) = value {
            if let Some(table) = toon::try_to_toon_uncounted(text.trim()) {
                let (keys, rows) = toon::decode_uncounted(&table)?;
                return Some(facts_of_rows(&keys, &rows));
            }
        }
        let mut f = Facts::new();
        leaves(&value, "$", &mut f);
        Some(f)
    }
}

/// `items{k1,k2}:` (the uncounted table header ends with `{...}:`).
fn is_toon_header(l: &str) -> bool {
    l.starts_with("items{") && l.ends_with("}:")
}

fn facts_of_rows(keys: &[String], rows: &[Vec<String>]) -> Facts {
    let mut f = Facts::new();
    for (i, row) in rows.iter().enumerate() {
        for (k, cell) in keys.iter().zip(row) {
            f.insert(format!("row{i}.{k}={cell}"));
        }
    }
    f
}

/// Every scalar of a document with its path, as `path=text`.
fn leaves(v: &JsonValue, path: &str, out: &mut Facts) {
    match v {
        JsonValue::Obj(fields) => {
            for (k, val) in fields {
                leaves(val, &format!("{path}.{k}"), out);
            }
        }
        JsonValue::Arr(items) => {
            for (i, val) in items.iter().enumerate() {
                leaves(val, &format!("{path}[{i}]"), out);
            }
        }
        JsonValue::Str(s) => {
            out.insert(format!("{path}={s}"));
        }
        other => {
            out.insert(format!("{path}={}", compact(other)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    use crate::rewrite::testutil::v;

    fn render(cmd: &str, raw: &[String], level: Level) -> Option<Vec<String>> {
        for_command(cmd)?.render(cmd, raw, level)
    }

    const FLAT: &str = r#"[{"from":"because","to":"b/c","lang":"en"},{"from":"without","to":"w/o","lang":"en"},{"from":"and","to":"&","lang":"en"}]"#;

    #[test]
    fn a_uniform_flat_array_becomes_toon_in_normal_and_round_trips() {
        let raw = v(&[FLAT]);
        let normal = render("jq -c 'x' data.json", &raw, Level::Normal).unwrap();
        assert!(normal[0].starts_with("items{"), "{normal:?}");
        let (keys, rows) = toon::decode_uncounted(&normal.join("\n")).unwrap();
        assert_eq!(keys, vec!["from", "to", "lang"]);
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn an_object_or_a_nested_array_is_kept_verbatim_in_normal() {
        let obj = v(&[r#"{"a": 1, "b": [1,2]}"#]);
        assert_eq!(render("jq . x.json", &obj, Level::Normal).unwrap(), obj);
        let nested = v(&[r#"[{"id":1,"tags":["x","y"]},{"id":2,"tags":["z"]}]"#]);
        assert_eq!(render("jq -c . x.json", &nested, Level::Normal).unwrap(), nested);
    }

    #[test]
    fn ultra_is_the_shape_of_an_object_and_the_first_items_of_an_array() {
        // Called on the parsed document: for a tiny input the shape is longer than
        // the raw text, and render would then ship the raw text (never larger).
        let obj = v(&[r#"{"from": "because", "rows": [1,2,3], "ok": true}"#]);
        let doc = JsonData.parse("jq . x.json", &obj).unwrap();
        assert_eq!(JsonData.ultra(&doc), v(&["object: 3 keys: from (string), rows (array 3), ok (bool)"]));
        let arr = v(&[FLAT]);
        let doc = JsonData.parse("jq -c . x.json", &arr).unwrap();
        let ultra = JsonData.ultra(&doc);
        assert_eq!(ultra[0], "array: 3 items");
        assert!(ultra[1].starts_with("{\"from\":\"because\""), "{ultra:?}");
        assert_eq!(ultra.len(), 4);
    }

    #[test]
    fn toon_facts_equal_the_raw_facts() {
        let raw = v(&[FLAT]);
        let normal = render("jq -c . x.json", &raw, Level::Normal).unwrap();
        assert_eq!(JsonData.facts(&normal), JsonData.facts(&raw));
    }

    #[test]
    fn text_is_not_json_and_is_not_parsed() {
        assert!(JsonData.parse("jq -r .name x.json", &v(&["squeez"])).is_none());
        assert!(JsonData.parse("aws s3 ls", &v(&["2026-01-01 bucket"])).is_none());
        assert!(JsonData.matches("gh pr list"));
        assert!(!JsonData.matches("curl https://x"));
    }
}
