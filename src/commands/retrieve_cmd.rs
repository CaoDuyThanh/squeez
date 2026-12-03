//! `squeez retrieve <key> [--start N] [--count M]` and `squeez stash-search <words>`:
//! the Bash fallback for the `squeez_retrieve` / `squeez_stash_search` MCP tools.
//! Both call the same functions in `context::retrieve` as the MCP tools do.
//! Their output is the original, so squeez never compresses them
//! (`context::retrieve::is_squeez_retrieval`).

use std::io::Write;

use crate::context::retrieve::{self, RetrieveOutcome};

/// The squeez binary's absolute path, as the teaching line embeds it. The
/// running binary when it is a file, else the installed one. An absolute path
/// keeps the Bash fallback working without `squeez` on PATH.
pub fn squeez_bin() -> String {
    if let Ok(exe) = std::env::current_exe() {
        if exe.is_file() {
            return exe.display().to_string();
        }
    }
    format!("{}/.claude/squeez/bin/squeez", crate::session::home_dir())
}

/// The one teaching line the instruction block carries (paid every session,
/// so keep it short: ~45 tokens). `bin` is the absolute binary path
/// (`squeez_bin`) is written once and covers both Bash commands, so neither
/// needs `squeez` on PATH: `{bin} retrieve K` expands a key and
/// `{bin} stash-search WORDS` finds a lost one. The `squeez_retrieve key="K"`
/// text is the shape the compressed output prints. About 43 tokens (cl100k).
pub fn teach_line(bin: &str) -> String {
    format!(
        "Compressed output shows squeez_retrieve key=\"K\": expand via MCP squeez_retrieve, else Bash {bin} {{retrieve K | stash-search WORDS}}.\n"
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct RetrieveArgs {
    pub key: String,
    pub start: Option<usize>,
    pub count: Option<usize>,
}

/// Parse `<key> [--start N] [--count M]`; `--start=N` / `--count=M` also work.
pub fn parse_retrieve_args(args: &[String]) -> Result<RetrieveArgs, String> {
    let mut key: Option<String> = None;
    let mut start = None;
    let mut count = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--start=") {
            start = Some(parse_num(v, "--start")?);
        } else if a == "--start" {
            start = Some(parse_num(it.next().ok_or("--start needs a value")?, "--start")?);
        } else if let Some(v) = a.strip_prefix("--count=") {
            count = Some(parse_num(v, "--count")?);
        } else if a == "--count" {
            count = Some(parse_num(it.next().ok_or("--count needs a value")?, "--count")?);
        } else if a.starts_with("--") {
            return Err(format!("unknown flag {a}"));
        } else if key.is_none() {
            key = Some(a.clone());
        } else {
            return Err(format!("unexpected argument {a}"));
        }
    }
    let key = key.ok_or("usage: squeez retrieve <key> [--start N] [--count M]")?;
    Ok(RetrieveArgs { key, start, count })
}

fn parse_num(v: &str, flag: &str) -> Result<usize, String> {
    v.parse().map_err(|_| format!("{flag} expects a number, got '{v}'"))
}

/// Entry point for `squeez retrieve`. Prints the stored original verbatim.
pub fn run_retrieve(args: &[String]) -> i32 {
    let parsed = match parse_retrieve_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("squeez retrieve: {e}");
            return 2;
        }
    };
    let code = match retrieve::fetch_credited(&parsed.key) {
        RetrieveOutcome::Found(original) => {
            let out = if parsed.start.is_none() && parsed.count.is_none() {
                original
            } else {
                retrieve::slice_lines(&original, parsed.start, parsed.count)
            };
            print!("{out}");
            0
        }
        RetrieveOutcome::NotFound => {
            eprintln!(
                "squeez retrieve: no stored output for key '{}' (malformed, expired, or never stored)",
                parsed.key
            );
            1
        }
        RetrieveOutcome::Corrupted => {
            eprintln!(
                "squeez retrieve: integrity check failed for key '{}' — the stored content no longer matches its hash",
                parsed.key
            );
            1
        }
    };
    let _ = std::io::stdout().flush();
    code
}

/// Entry point for `squeez stash-search`: the stashed outputs closest to the
/// query, one `key (score N): preview` line each.
pub fn run_stash_search(args: &[String]) -> i32 {
    let query = args.join(" ");
    if query.trim().is_empty() {
        eprintln!("usage: squeez stash-search <words>");
        return 2;
    }
    let hits = retrieve::search(&query, 5);
    if hits.is_empty() {
        println!("no matches for '{query}'");
    } else {
        print!("{}", retrieve::format_hits(&hits));
    }
    let _ = std::io::stdout().flush();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_key_with_optional_slice() {
        assert_eq!(
            parse_retrieve_args(&v(&["abc"])),
            Ok(RetrieveArgs { key: "abc".into(), start: None, count: None })
        );
        assert_eq!(
            parse_retrieve_args(&v(&["abc", "--start", "3", "--count=2"])),
            Ok(RetrieveArgs { key: "abc".into(), start: Some(3), count: Some(2) })
        );
        assert_eq!(
            parse_retrieve_args(&v(&["--start=7", "abc"])),
            Ok(RetrieveArgs { key: "abc".into(), start: Some(7), count: None })
        );
    }

    #[test]
    fn rejects_missing_key_bad_numbers_and_unknown_flags() {
        assert!(parse_retrieve_args(&v(&[])).unwrap_err().contains("usage"));
        assert!(parse_retrieve_args(&v(&["k", "--start", "x"])).is_err());
        assert!(parse_retrieve_args(&v(&["k", "--count"])).is_err());
        assert!(parse_retrieve_args(&v(&["k", "--bogus"])).is_err());
        assert!(parse_retrieve_args(&v(&["k", "extra"])).is_err());
    }

    #[test]
    fn teach_line_names_the_mcp_tool_and_the_absolute_cli_path() {
        let line = teach_line("/opt/squeez/bin/squeez");
        assert!(line.contains("squeez_retrieve key=\"K\""), "{line}");
        assert!(line.contains("MCP squeez_retrieve"), "{line}");
        assert!(
            line.contains("Bash /opt/squeez/bin/squeez {retrieve K | stash-search WORDS}"),
            "{line}"
        );
        // The absolute path appears exactly once, and the line stays one line.
        assert_eq!(line.matches("/opt/squeez/bin/squeez").count(), 1, "{line}");
        assert!(line.ends_with('\n') && line.matches('\n').count() == 1, "one line: {line:?}");
        // Size guard: paid in every session's instruction block (~50 tokens).
        assert!(line.len() <= 170, "teach line grew to {} chars: {line}", line.len());
    }

    #[test]
    fn squeez_bin_is_absolute() {
        assert!(std::path::Path::new(&squeez_bin()).is_absolute(), "{}", squeez_bin());
    }
}
