//! Markdown is not special in the viewer path: `cat`/`head`/`tail`/`less`/`bat`
//! of a `.md` file are handled exactly like the same text in a `.txt` file. The
//! old prose compression (`compress_md`) no longer runs on viewer output.

use squeez::commands::{fs::FsHandler, Handler};
use squeez::config::Config;

fn md_like_lines(n: usize) -> Vec<String> {
    let mut lines = vec!["# Project Plan".to_string(), String::new()];
    for i in 0..n {
        match i % 10 {
            0 => lines.push(format!("## Section {}", i / 10 + 1)),
            1 => lines.push(String::new()),
            _ => lines.push(format!(
                "This is just really basically a simple paragraph {i} that you should basically read carefully."
            )),
        }
    }
    lines
}

#[test]
fn cat_markdown_output_equals_identical_text_output() {
    let cfg = Config::default();
    for viewer in ["cat", "head", "tail", "less", "bat"] {
        let md = FsHandler.compress(&format!("{viewer} plan.md"), md_like_lines(220), &cfg);
        let txt = FsHandler.compress(&format!("{viewer} plan.txt"), md_like_lines(220), &cfg);
        assert_eq!(md, txt, "`{viewer} plan.md` must match the plain-text output");
    }
}

#[test]
fn markdown_prose_is_not_compressed_in_the_viewer() {
    // The prose compressor would rewrite "basically" and "just really"; the
    // viewer must pass them through untouched.
    let out = FsHandler.compress("cat plan.md", md_like_lines(220), &Config::default());
    let joined = out.join("\n");
    assert!(joined.contains("basically read carefully"), "prose was rewritten: {joined}");
    assert!(!out.iter().any(|l| l.contains("[squeez")), "no viewer marker: {joined}");
}
