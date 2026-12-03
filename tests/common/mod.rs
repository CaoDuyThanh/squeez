#![allow(dead_code)]

pub mod git_layout;
pub mod rewrite;
pub mod testcase;

/// The lines of a captured text, as owned strings: the one helper the integration tests use.
pub fn text_lines(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}
