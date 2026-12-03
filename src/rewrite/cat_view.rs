//! `cat`, `head`, `tail`, `less`, `more` and `bat` of ONE file
//! (`docs/command-formats.md` section 2.5, and `context/single_file.rs`, T-260).
//!
//! The viewer command must name one file. The output is the file's text: Normal
//! keeps it verbatim. Ultra is the T-260 view (the first 30 lines, a heading or
//! signature outline with line numbers, the last 10 lines); a file of 40 lines or
//! fewer is its own Ultra. The full text stays under the header's retrieve key.
//!
//! A viewer that fails (`cat: x: No such file or directory`) is not understood:
//! `None`, so the generic renderer shows the error.

use crate::context::single_file;
use crate::rewrite::{Facts, Rewriter};
use crate::strategies::normal;

/// The file's path (from the command) and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub path: String,
    pub lines: Vec<String>,
}

pub struct CatView;

impl Rewriter for CatView {
    type Model = View;

    fn name(&self) -> &'static str {
        "cat_view"
    }

    fn matches(&self, cmd: &str) -> bool {
        single_file::viewed_path(cmd).is_some()
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<View> {
        let path = single_file::viewed_path(cmd)?;
        if lines.first().is_some_and(|l| is_viewer_error(l)) {
            return None;
        }
        Some(View { path, lines: lines.to_vec() })
    }

    fn normal(&self, v: &View) -> Vec<String> {
        v.lines.clone()
    }

    fn ultra(&self, v: &View) -> Vec<String> {
        single_file::view(&v.lines, &v.path).unwrap_or_else(|| v.lines.clone())
    }

    /// The text itself is the fact set: Normal is the same lines.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        if cleaned.first().is_some_and(|l| is_viewer_error(l)) {
            return None;
        }
        Some(cleaned.into_iter().map(|l| format!("line:{l}")).collect())
    }
}

fn is_viewer_error(l: &str) -> bool {
    let commands = ["cat: ", "head: ", "tail: ", "less: ", "more: ", "bat: "];
    commands.iter().any(|p| l.starts_with(p))
        && (l.contains("No such file") || l.contains("Is a directory") || l.contains("Permission denied"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::{for_command, Level};

    fn lines(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("line {i}")).collect()
    }

    fn render(cmd: &str, raw: &[String], level: Level) -> Option<Vec<String>> {
        for_command(cmd)?.render(cmd, raw, level)
    }

    #[test]
    fn normal_is_the_file_verbatim() {
        let raw = lines(50);
        assert_eq!(render("head -n 50 notes.txt", &raw, Level::Normal).unwrap(), raw);
    }

    #[test]
    fn ultra_is_the_t260_view_for_a_long_file_and_the_file_for_a_short_one() {
        let raw: Vec<String> = (0..500).map(|i| format!("# Section {i}")).collect();
        let ultra = render("cat CHANGELOG.md", &raw, Level::Ultra).unwrap();
        assert!(ultra.iter().any(|l| l.starts_with("── outline:")), "{ultra:?}");
        assert_eq!(ultra.last().unwrap(), "# Section 499");
        let short = lines(10);
        assert_eq!(render("cat x.md", &short, Level::Ultra).unwrap(), short);
    }

    #[test]
    fn a_viewer_error_and_a_multi_file_command_are_not_this_family() {
        assert!(CatView.parse("cat missing.md", &["cat: missing.md: No such file or directory".into()]).is_none());
        assert!(!CatView.matches("cat a.md b.md"));
        assert!(!CatView.matches("cat"));
        assert!(CatView.matches("tail -n 20 log.txt"));
    }

    #[test]
    fn garbage_with_no_viewer_is_not_parsed() {
        assert!(CatView.parse("ls -la", &lines(3)).is_none());
    }
}
