//! Ultra view of ONE file read with `cat`, `head`, `tail`, `less`, `more` or
//! `bat` (T-260; `docs/lossless-normal-mode.md` section 8).
//!
//! The generic summary envelope (`files / vocab / ids`) is built for build and
//! test logs. On a file it lists unrelated path-like words and keeps only a tail
//! of link references: 1,061,008 tokens of CHANGELOG.md became 933 tokens with
//! nothing usable. A file is read for its structure, so the view keeps:
//!
//! - the first `HEAD_LINES` lines, verbatim;
//! - an outline: markdown headings, or top-level code signatures, with their
//!   line numbers, capped at `MAX_OUTLINE` entries;
//! - the last `TAIL_LINES` lines, verbatim.
//!
//! The full file stays stashed under the usual header key (T-242). A file of
//! `HEAD_LINES + TAIL_LINES` lines or fewer is not viewed at all: it takes the
//! normal Ultra path unchanged.

/// Lines kept verbatim from the top.
pub const HEAD_LINES: usize = 30;
/// Lines kept verbatim from the bottom.
pub const TAIL_LINES: usize = 10;
/// Outline entries shown before the rest are counted.
pub const MAX_OUTLINE: usize = 150;

const VIEWERS: &[&str] = &["cat", "head", "tail", "less", "more", "bat"];

/// The one file a single-file viewer command reads, or `None` when the command
/// reads several files, reads stdin, or is not a viewer at all. Only the first
/// pipeline segment is looked at: `cat f | grep x` reads `f`.
pub fn viewed_path(cmd: &str) -> Option<String> {
    let first_segment = cmd.split(['|', ';', '&', '>', '<']).next()?;
    let mut words = first_segment.split_whitespace();
    let program = words.next()?;
    let base = program.rsplit('/').next().unwrap_or(program);
    if !VIEWERS.contains(&base) {
        return None;
    }
    let mut paths: Vec<&str> = Vec::new();
    let mut skip_value = false;
    for w in words {
        if skip_value {
            skip_value = false;
            continue;
        }
        // `-n 50` / `-c 50` take a value; other flags stand alone.
        if w == "-n" || w == "-c" {
            skip_value = true;
            continue;
        }
        if w.starts_with('-') {
            continue;
        }
        paths.push(w);
    }
    match paths.as_slice() {
        [path] if *path != "-" => Some((*path).to_string()),
        _ => None,
    }
}

/// The view for `lines` of the file at `path`, or `None` when the file is short
/// enough to take the normal path.
pub fn view(lines: &[String], path: &str) -> Option<Vec<String>> {
    let total = lines.len();
    if total <= HEAD_LINES + TAIL_LINES {
        return None;
    }
    let lang = language(path);
    let body_end = total - TAIL_LINES;

    let mut out: Vec<String> = lines[..HEAD_LINES].to_vec();

    let mut outline: Vec<String> = Vec::new();
    let mut found = 0usize;
    for (i, line) in lines.iter().enumerate().take(body_end).skip(HEAD_LINES) {
        if is_outline_line(line, lang) {
            found += 1;
            if outline.len() < MAX_OUTLINE {
                outline.push(format!("L{}: {}", i + 1, line.trim_end()));
            }
        }
    }
    out.push(format!(
        "── outline: {found} entries in lines {}–{body_end} of {total} ──",
        HEAD_LINES + 1
    ));
    if found == 0 {
        out.push("(no headings or signatures found)".to_string());
    }
    out.extend(outline);
    if found > MAX_OUTLINE {
        out.push(format!("… {} more entries not listed", found - MAX_OUTLINE));
    }

    out.push(format!("── last {TAIL_LINES} of {total} lines ──"));
    out.extend_from_slice(&lines[body_end..]);
    Some(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Markdown,
    Rust,
    Python,
    JsTs,
    Go,
    JvmOrSwift,
    Ruby,
    Other,
}

fn language(path: &str) -> Lang {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "md" | "markdown" | "mdx" | "rst" => Lang::Markdown,
        "rs" => Lang::Rust,
        "py" | "pyw" => Lang::Python,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => Lang::JsTs,
        "go" => Lang::Go,
        "java" | "kt" | "kts" | "swift" => Lang::JvmOrSwift,
        "rb" => Lang::Ruby,
        _ => Lang::Other,
    }
}

/// True for a line the outline should list. Markdown headings at any column;
/// code signatures only at column 0, so method bodies do not flood the outline.
fn is_outline_line(line: &str, lang: Lang) -> bool {
    match lang {
        Lang::Markdown => {
            let t = line.trim_start();
            t.starts_with('#') && t.trim_start_matches('#').starts_with(' ')
        }
        Lang::Other => false,
        code => {
            if line.starts_with(char::is_whitespace) {
                return false;
            }
            const RUST: &[&str] = &[
                "fn ", "pub fn ", "pub(crate) fn ", "async fn ", "pub async fn ", "struct ",
                "pub struct ", "enum ", "pub enum ", "trait ", "pub trait ", "impl ", "mod ",
                "pub mod ",
            ];
            const PYTHON: &[&str] = &["def ", "async def ", "class "];
            const JS_TS: &[&str] = &[
                "function ", "export function ", "export default function ", "async function ",
                "export async function ", "class ", "export class ", "export interface ",
                "export type ", "interface ", "export const ", "const ",
            ];
            const GO: &[&str] = &["func ", "type "];
            const JVM: &[&str] = &["class ", "interface ", "fun ", "public ", "private ", "enum "];
            const RUBY: &[&str] = &["def ", "class ", "module "];
            let prefixes = match code {
                Lang::Rust => RUST,
                Lang::Python => PYTHON,
                Lang::JsTs => JS_TS,
                Lang::Go => GO,
                Lang::JvmOrSwift => JVM,
                Lang::Ruby => RUBY,
                _ => &[],
            };
            prefixes.iter().any(|p| line.starts_with(p))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|s| s.to_string()).collect()
    }

    /// A CHANGELOG-shaped file: a title, then sections of bullets.
    fn changelog(lines: usize) -> Vec<String> {
        let mut out = vec!["# Changelog".to_string(), String::new()];
        let mut section = 0;
        while out.len() < lines {
            section += 1;
            out.push(format!("## v1.{section}.0"));
            out.push(String::new());
            for k in 0..8 {
                out.push(format!("- change {section}.{k}: fixed a thing in the parser"));
            }
            out.push(String::new());
        }
        out.truncate(lines);
        out
    }

    #[test]
    fn a_large_changelog_becomes_head_outline_and_tail() {
        let raw = changelog(33_000);
        let out = view(&raw, "CHANGELOG.md").expect("viewed");
        // Head verbatim.
        assert_eq!(&out[..HEAD_LINES], &raw[..HEAD_LINES]);
        // Headings past the head are in the outline, with their line numbers.
        // Section s starts at line 3 + 11·(s-1): section 10 is line 102.
        assert!(out.iter().any(|l| l == "L102: ## v1.10.0"));
        assert!(out.iter().any(|l| l.starts_with("── outline:")));
        // Tail verbatim.
        assert_eq!(&out[out.len() - TAIL_LINES..], &raw[raw.len() - TAIL_LINES..]);
        // Far smaller than raw.
        let raw_bytes: usize = raw.iter().map(|l| l.len() + 1).sum();
        let out_bytes: usize = out.iter().map(|l| l.len() + 1).sum();
        assert!(out_bytes * 20 < raw_bytes, "{out_bytes} vs {raw_bytes}");
        assert!(out.len() < 250, "view is {} lines", out.len());
    }

    #[test]
    fn outline_is_capped_and_says_how_many_it_left_out() {
        let raw = changelog(33_000);
        let out = view(&raw, "CHANGELOG.md").unwrap();
        let listed = out.iter().filter(|l| l.starts_with('L') && l.contains(": ## ")).count();
        assert_eq!(listed, MAX_OUTLINE);
        assert!(out.iter().any(|l| l.starts_with("… ") && l.contains("more entries")));
    }

    #[test]
    fn a_code_file_yields_its_top_level_signatures_only() {
        let mut raw: Vec<String> = (0..40).map(|i| format!("// line {i}")).collect();
        raw.extend(v(&[
            "pub struct Config {",
            "    pub max: usize,",
            "}",
            "pub fn compress(input: &str) -> String {",
            "    let body = \"not a signature\";",
            "    body.to_string()",
            "}",
        ]));
        raw.extend((0..20).map(|i| format!("    // trailing {i}")));
        let out = view(&raw, "src/lib.rs").unwrap();
        assert!(out.iter().any(|l| l.ends_with("pub struct Config {")));
        assert!(out.iter().any(|l| l.ends_with("pub fn compress(input: &str) -> String {")));
        assert!(!out.iter().any(|l| l.contains("not a signature")));
    }

    #[test]
    fn a_file_under_the_threshold_is_untouched() {
        let raw = changelog(HEAD_LINES + TAIL_LINES);
        assert_eq!(view(&raw, "CHANGELOG.md"), None);
        let small = changelog(12);
        assert_eq!(view(&small, "CHANGELOG.md"), None);
    }

    #[test]
    fn unknown_extension_keeps_head_and_tail_with_no_outline() {
        let raw: Vec<String> = (0..500).map(|i| format!("row {i}")).collect();
        let out = view(&raw, "data.log").unwrap();
        assert!(out.iter().any(|l| l == "(no headings or signatures found)"));
        assert_eq!(out.last().unwrap(), "row 499");
    }

    #[test]
    fn viewed_path_finds_one_file_and_refuses_the_rest() {
        assert_eq!(viewed_path("cat CHANGELOG.md").as_deref(), Some("CHANGELOG.md"));
        assert_eq!(viewed_path("head -n 50 src/lib.rs").as_deref(), Some("src/lib.rs"));
        assert_eq!(viewed_path("/bin/bat -p x.md").as_deref(), Some("x.md"));
        assert_eq!(viewed_path("cat a.md b.md"), None);
        assert_eq!(viewed_path("cat a.md | grep x").as_deref(), Some("a.md"));
        assert_eq!(viewed_path("cat"), None);
        assert_eq!(viewed_path("cat -"), None);
        assert_eq!(viewed_path("ls -la"), None);
        assert_eq!(viewed_path("grep x a.md"), None);
    }
}
