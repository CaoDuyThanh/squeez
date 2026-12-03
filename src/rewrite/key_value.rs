//! `hostnamectl`, `lscpu` and `timedatectl` (`docs/command-formats.md` section 2.4;
//! rewrite.md entry 18). They print `Key: value` pairs with the key column padded.
//!
//! The listing is this layout when every non-empty line is `<indent><Key>:<spaces><value>`.
//! A key starts with a letter and holds letters, digits, spaces and `()-/._` only
//! (`CPU op-mode(s)`, `Static hostname`). The value is everything after the spaces that
//! follow the first colon, byte for byte: it may hold colons and runs of spaces. A line
//! of another shape (a heading, a continuation) keeps the whole listing as it is
//! today: `None`.
//!
//! Normal: the indent goes, one space follows the colon, the value is copied as it was.
//! Trailing blanks go too (the common Normal rule, `normal::clean_lines`), which is what
//! `timedatectl` needs: its values are padded on the right.
//!
//! Ultra: the facts a model acts on, the rest is cut (the full original is stashed by
//! the existing wrap):
//! - `hostnamectl`: `host | OS | kernel | arch` (Static hostname, Operating System,
//!   Kernel, Architecture). Machine id, boot id, icon and chassis are cut.
//! - `lscpu`: the eight keys Architecture, CPU(s), Model name, Thread(s) per core,
//!   Core(s) per socket, Socket(s), CPU max MHz, L3 cache, as `Key: value` lines.
//! - `timedatectl`: one line `Time zone: <zone> | System clock synchronized: <yes or no>
//!   | NTP service: <state>`, the values as printed.
//!
//! A listing without one of its Ultra keys has no line of that shape: the generic Ultra.

use crate::rewrite::{generic, Facts, Level, Rewriter};
use super::paths::{base_name};
use crate::strategies::normal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hostnamectl,
    Lscpu,
    Timedatectl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub kind: Kind,
    /// The lines as printed (after `clean_lines`).
    pub lines: Vec<String>,
    /// `(key, value)` of each line, in order; `None` for an empty line.
    pub pairs: Vec<Option<(String, String)>>,
}

pub struct KeyValue;

/// The `Key: value` pairs of `lscpu` that the Ultra keeps, in the order the entry lists them.
const LSCPU_KEYS: [&str; 8] = [
    "Architecture",
    "CPU(s)",
    "Model name",
    "Thread(s) per core",
    "Core(s) per socket",
    "Socket(s)",
    "CPU max MHz",
    "L3 cache",
];

impl Rewriter for KeyValue {
    type Model = Model;

    fn name(&self) -> &'static str {
        "key_value"
    }

    fn matches(&self, cmd: &str) -> bool {
        kind_of(cmd).is_some()
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Model> {
        let kind = kind_of(cmd)?;
        let mut pairs = Vec::with_capacity(lines.len());
        for l in lines {
            if l.trim().is_empty() {
                pairs.push(None);
            } else {
                let (key, value) = key_value(l)?;
                pairs.push(Some((key.to_string(), value.to_string())));
            }
        }
        Some(Model { kind, lines: lines.to_vec(), pairs })
    }

    fn normal(&self, m: &Model) -> Vec<String> {
        m.pairs
            .iter()
            .map(|p| match p {
                None => String::new(),
                Some((key, value)) if value.is_empty() => format!("{key}:"),
                Some((key, value)) => format!("{key}: {value}"),
            })
            .collect()
    }

    fn ultra(&self, m: &Model) -> Vec<String> {
        let get = |key: &str| m.pairs.iter().flatten().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        let generic_ultra = || generic::render(&m.lines, Level::Ultra);
        match m.kind {
            Kind::Hostnamectl => {
                let (Some(host), Some(os), Some(kernel), Some(arch)) = (
                    get("Static hostname"),
                    get("Operating System"),
                    get("Kernel"),
                    get("Architecture"),
                ) else {
                    return generic_ultra();
                };
                vec![format!("{host} | {os} | {kernel} | {arch}")]
            }
            Kind::Lscpu => {
                let found: Vec<String> = LSCPU_KEYS.iter().filter_map(|k| get(k).map(|v| format!("{k}: {v}"))).collect();
                if found.is_empty() {
                    generic_ultra()
                } else {
                    found
                }
            }
            Kind::Timedatectl => {
                let (Some(zone), Some(sync), Some(ntp)) =
                    (get("Time zone"), get("System clock synchronized"), get("NTP service"))
                else {
                    return generic_ultra();
                };
                vec![format!("Time zone: {zone} | System clock synchronized: {sync} | NTP service: {ntp}")]
            }
        }
    }

    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let mut f = Facts::new();
        for l in cleaned.iter().filter(|l| !l.trim().is_empty()) {
            let (key, value) = key_value(l)?;
            f.insert(format!("kv|{key}|{value}"));
        }
        Some(f)
    }
}

/// The command's kind: `hostnamectl` and `timedatectl` with no option or `status`,
/// `lscpu` with no option (its table forms such as `lscpu -e` are not this layout).
fn kind_of(cmd: &str) -> Option<Kind> {
    let mut words = cmd.split_whitespace().filter(|w| !w.contains('=') && *w != "env" && *w != "time");
    let base = base_name(words.next()?);
    let args: Vec<&str> = words.collect();
    match base {
        "hostnamectl" if args.is_empty() || args == ["status"] => Some(Kind::Hostnamectl),
        "timedatectl" if args.is_empty() || args == ["status"] => Some(Kind::Timedatectl),
        "lscpu" if args.is_empty() => Some(Kind::Lscpu),
        _ => None,
    }
}

/// `<indent><Key>:<spaces><value>`: the key without its indent, and the value after
/// the spaces that follow the first colon. `None` when there is no colon, or the text
/// before it is not a key (it starts with a letter and holds letters, digits, spaces
/// and `()-/._`, and does not end with a space).
fn key_value(line: &str) -> Option<(&str, &str)> {
    let body = line.trim_start_matches(' ');
    let colon = body.find(':')?;
    let key = &body[..colon];
    let is_key = key.chars().next()?.is_ascii_alphabetic()
        && !key.ends_with(' ')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || " ()-/._".contains(c));
    if !is_key {
        return None;
    }
    Some((key, body[colon + 1..].trim_start_matches(' ')))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::rewrite::testutil::v;

    #[test]
    fn the_indent_goes_and_one_space_follows_the_colon() {
        let raw = v(&["   Static hostname: thanh", "  Operating System:  Ubuntu  20.04"]);
        let m = KeyValue.parse("hostnamectl", &raw).unwrap();
        assert_eq!(KeyValue.normal(&m), v(&["Static hostname: thanh", "Operating System: Ubuntu  20.04"]));
    }

    #[test]
    fn a_line_without_a_colon_or_with_a_table_key_is_not_this_layout() {
        assert!(KeyValue.parse("lscpu", &v(&["Architecture: x86_64", "a heading"])).is_none());
        assert!(KeyValue.parse("lscpu", &v(&["1 numbered: row"])).is_none(), "a key starts with a letter");
    }

    #[test]
    fn only_the_three_commands_without_options_match() {
        assert!(KeyValue.matches("hostnamectl"));
        assert!(KeyValue.matches("timedatectl status"));
        assert!(KeyValue.matches("lscpu"));
        assert!(!KeyValue.matches("lscpu -e"));
        assert!(!KeyValue.matches("hostnamectl set-hostname x"));
    }

    #[test]
    fn hostnamectl_ultra_is_one_line_and_a_missing_key_gives_the_generic_one() {
        let raw = v(&[
            "   Static hostname: thanh",
            "  Operating System: Ubuntu 20.04.6 LTS",
            "            Kernel: Linux 5.15.0-139-generic",
            "      Architecture: x86-64",
        ]);
        let m = KeyValue.parse("hostnamectl", &raw).unwrap();
        assert_eq!(KeyValue.ultra(&m), v(&["thanh | Ubuntu 20.04.6 LTS | Linux 5.15.0-139-generic | x86-64"]));
        let no_arch = v(&["Static hostname: thanh", "Kernel: Linux"]);
        let m = KeyValue.parse("hostnamectl", &no_arch).unwrap();
        assert_eq!(KeyValue.ultra(&m), generic::render(&no_arch, Level::Ultra));
    }
}
