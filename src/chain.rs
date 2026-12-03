//! Chained commands with `echo` markers (T-316, rewrite.md entry 33).
//!
//! `echo '== status'; git status; echo '== log'; git log -n 5` prints a marker line before each
//! command. `parse` reads the markers from the command, `split_output` cuts the output at the marker
//! lines, and `compress_chain` renders each section with `filter::compress` for its own command: a
//! section is what `squeez filter` gives for that command alone. The command is never changed.
//!
//! The logic is pure (no I/O) and lives here; the state-statement rule (`cd`, `export`, `NAME=value`)
//! is `filter::is_state_statement`, the program name of a section is `filter::extract_name`, as ever.
//! This module adds one quote-aware scanner of its own, because `filter.rs` has no quote-aware split.

use std::collections::{HashMap, HashSet};

use crate::config::Config;
use crate::filter::is_state_statement;
use crate::strategies::normal::bytes;

/// One marker and the command it precedes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The line the command's marker prints.
    pub marker: String,
    /// The command as written (`git log -n 5`).
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub sections: Vec<Section>,
    /// Every join between the statements is `&&`: a command that fails stops the chain, so the
    /// later markers may never print.
    pub all_and: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Join {
    Start,
    Semi,
    And,
    /// `||`: the next statement runs only when this one fails.
    OrElse,
}

/// One separator found by [`cuts`]: where it starts, its length, and what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cut {
    at: usize,
    len: usize,
    kind: CutKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutKind {
    /// `;` or a newline: a statement ends.
    Semi,
    /// `&&`: a statement ends.
    And,
    /// `||`: a statement ends (the chain parser does not handle it).
    OrElse,
    /// `|` or `|&`: a pipeline stage ends.
    Pipe,
    /// A `#` that starts a word: the rest of its line is a comment, not a statement.
    Comment,
}

/// Whether the `#` at `i` starts a word: a comment only there, so `a#b` and `$#` are text.
fn starts_word(b: &[u8], i: usize) -> bool {
    i == 0 || matches!(b[i - 1], b' ' | b'\t' | b'\n' | b';' | b'&' | b'|')
}

/// The index of the `)` closing the `(` at `open`, skipping quoted text. None when it is not closed.
fn close_of_substitution(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = open;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if q == b'"' && c == b'\\' {
                i += 1;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'\\' => i += 1,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// The index of the backtick closing the one at `open`. None when it is not closed.
fn close_of_backtick(b: &[u8], open: usize) -> Option<usize> {
    let mut i = open + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// The separators of `cmd` outside quotes, `$(…)` and backticks, in one pass: `;`, newline and `&&`
/// (statement ends), `||` (statement end), `|` (pipeline stage end) and a comment. None for a construct
/// the splitter does not handle: a background `&`, a subshell or process substitution, a heredoc, an
/// unbalanced quote or substitution. Redirections (`2>&1`, `>f`) are kept.
fn cuts(cmd: &str) -> Option<Vec<Cut>> {
    let b = cmd.as_bytes();
    let mut out = Vec::new();
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if q == b'"' && c == b'\\' {
                i += 1;
            }
            i += 1;
            continue;
        }
        match c {
            b'\'' | b'"' => quote = Some(c),
            b'\\' => i += 1,
            b'$' if b.get(i + 1) == Some(&b'(') => i = close_of_substitution(b, i + 1)?,
            b'`' => i = close_of_backtick(b, i)?,
            b'\n' | b';' => out.push(Cut { at: i, len: 1, kind: CutKind::Semi }),
            b'&' if b.get(i + 1) == Some(&b'&') => {
                out.push(Cut { at: i, len: 2, kind: CutKind::And });
                i += 1;
            }
            b'&' if i > 0 && matches!(b[i - 1], b'>' | b'<') => {}
            b'&' if b.get(i + 1) == Some(&b'>') => {}
            b'|' if b.get(i + 1) == Some(&b'|') => {
                out.push(Cut { at: i, len: 2, kind: CutKind::OrElse });
                i += 1;
            }
            b'|' if b.get(i + 1) == Some(&b'&') => {
                out.push(Cut { at: i, len: 2, kind: CutKind::Pipe });
                i += 1;
            }
            b'|' => out.push(Cut { at: i, len: 1, kind: CutKind::Pipe }),
            b'#' if starts_word(b, i) => {
                let end = b[i..].iter().position(|&x| x == b'\n').map_or(b.len(), |p| i + p);
                out.push(Cut { at: i, len: end - i, kind: CutKind::Comment });
                i = end;
                continue;
            }
            b'&' | b'(' | b')' => return None,
            b'<' if b.get(i + 1) == Some(&b'<') => return None,
            _ => {}
        }
        i += 1;
    }
    if quote.is_some() {
        return None;
    }
    Some(out)
}

/// The statements of `cmd` for the chain parser: split at `;`, newlines and `&&`, pipes kept inside a
/// statement, with the join before each. None for `||` and a comment too: a chain is only split at
/// its markers, so the parser takes no such command (see [`dispatch_statements`]).
pub(crate) fn statements(cmd: &str) -> Option<Vec<(&str, Join)>> {
    split_statements(cmd, false)
}

/// The statements of `cmd` for dispatch (T-336): as [`statements`], but `||` joins the statements it
/// separates, and a comment ends its line.
pub(crate) fn dispatch_statements(cmd: &str) -> Option<Vec<(&str, Join)>> {
    split_statements(cmd, true)
}

fn split_statements(cmd: &str, dispatch: bool) -> Option<Vec<(&str, Join)>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut join = Join::Start;
    for cut in cuts(cmd)? {
        match cut.kind {
            CutKind::Pipe => continue,
            CutKind::OrElse | CutKind::Comment if !dispatch => return None,
            _ => {}
        }
        out.push((&cmd[start..cut.at], join));
        match cut.kind {
            CutKind::And => join = Join::And,
            CutKind::OrElse => join = Join::OrElse,
            CutKind::Semi => join = Join::Semi,
            // A comment ends the statement before it; the join before the next one is kept.
            CutKind::Comment | CutKind::Pipe => {}
        }
        start = cut.at + cut.len;
    }
    out.push((&cmd[start..], join));
    Some(out)
}

/// The text after the last `|` of `statement` outside quotes and substitutions, trimmed. None when
/// the statement has no pipe, or the splitter does not handle it.
pub(crate) fn last_pipe_stage(statement: &str) -> Option<&str> {
    let last = cuts(statement)?.into_iter().rfind(|c| c.kind == CutKind::Pipe)?;
    Some(statement[last.at + last.len..].trim())
}

/// Words that open a compound command: such a chain is not handled.
const COMPOUND_WORDS: &[&str] =
    &["for", "while", "until", "if", "then", "else", "elif", "fi", "do", "done", "case", "esac", "select", "function"];

/// A word of a statement with its quotes removed. `dirty` when the shell would expand or interpret
/// it (a variable, a glob, a brace, a redirect, an escape, a pipe).
#[derive(Debug, PartialEq, Eq)]
struct Word {
    text: String,
    dirty: bool,
}

fn add(cur: &mut Option<Word>, text: &str, dirty: bool) {
    let w = cur.get_or_insert_with(|| Word { text: String::new(), dirty: false });
    w.text.push_str(text);
    w.dirty |= dirty;
}

/// The words of a statement. A quoted part is literal, except that a double-quoted `$`, backtick or
/// backslash makes the word dirty.
fn words(stmt: &str) -> Vec<Word> {
    let chars: Vec<char> = stmt.chars().collect();
    let mut out = Vec::new();
    let mut cur: Option<Word> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' => {
                if let Some(w) = cur.take() {
                    out.push(w);
                }
                i += 1;
            }
            '\'' | '"' => {
                let end = chars[i + 1..].iter().position(|&x| x == c).map_or(chars.len(), |p| i + 1 + p);
                let text: String = chars[i + 1..end].iter().collect();
                let dirty = c == '"' && text.contains(['$', '`', '\\']);
                add(&mut cur, &text, dirty);
                i = end + 1;
            }
            '\\' => {
                let next = chars.get(i + 1).map(|c| c.to_string()).unwrap_or_default();
                add(&mut cur, &next, true);
                i += 2;
            }
            '$' | '`' | '*' | '?' | '[' | ']' | '{' | '}' | '~' | '>' | '<' | '|' | '&' | '#' | '(' | ')' => {
                add(&mut cur, &c.to_string(), true);
                i += 1;
            }
            _ => {
                add(&mut cur, &c.to_string(), false);
                i += 1;
            }
        }
    }
    if let Some(w) = cur {
        out.push(w);
    }
    out
}

enum Kind {
    /// `cd`, `export`, `NAME=value`: changes state, prints nothing.
    Setup,
    /// `echo 'x'` or `printf 'x\n'`: prints the marker line `x`.
    Marker(String),
    /// Any other command: its output follows the marker before it.
    Command,
}

/// The marker a literal `echo` or `printf` prints. Not a marker: options (`-e`, `-n`), variables,
/// globs, redirects, pipes, an empty text, and a printf format with `%` or any escape but `\n`.
fn marker(program: &str, args: &[Word]) -> Option<String> {
    let text = match program {
        "echo" => {
            if args.is_empty() || args.iter().any(|w| w.dirty || w.text.starts_with('-')) {
                return None;
            }
            args.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
        }
        _ => {
            let [format] = args else { return None };
            if format.dirty {
                return None;
            }
            let body = format.text.strip_suffix("\\n")?;
            if body.contains(['%', '\\']) {
                return None;
            }
            body.to_string()
        }
    };
    (!text.is_empty()).then_some(text)
}

/// What one non-empty statement is. None: the chain is not handled.
fn classify(text: &str) -> Option<Kind> {
    if text.starts_with('{') {
        return None;
    }
    let ws = words(text);
    let first = ws.first()?;
    if COMPOUND_WORDS.contains(&first.text.as_str()) {
        return None;
    }
    if is_state_statement(text) {
        return Some(Kind::Setup);
    }
    match first.text.as_str() {
        program @ ("echo" | "printf") if !first.dirty => marker(program, &ws[1..]).map(Kind::Marker),
        _ => Some(Kind::Command),
    }
}

/// The markers and commands of a chain. None unless every real command is preceded by its own
/// marker, no marker is left without a command, the markers are distinct, and there is at least
/// one section. A real command before the first marker is not a section.
pub fn parse(cmd: &str) -> Option<Chain> {
    let stmts = statements(cmd)?;
    let joins: Vec<Join> = stmts.iter().filter(|(s, _)| !s.trim().is_empty()).map(|(_, j)| *j).collect();
    let all_and = joins.iter().skip(1).all(|j| *j == Join::And);
    let mut sections: Vec<Section> = Vec::new();
    let mut pending: Option<String> = None;
    for (stmt, _) in &stmts {
        let text = stmt.trim();
        if text.is_empty() {
            continue;
        }
        match classify(text)? {
            Kind::Setup => {}
            Kind::Marker(m) => {
                if pending.replace(m).is_some() {
                    return None;
                }
            }
            Kind::Command => {
                let marker = pending.take()?;
                sections.push(Section { marker, command: text.to_string() });
            }
        }
    }
    if pending.is_some() || sections.is_empty() {
        return None;
    }
    let mut seen = HashSet::new();
    if !sections.iter().all(|s| seen.insert(s.marker.as_str())) {
        return None;
    }
    Some(Chain { sections, all_and })
}

/// The output cut at the markers: `head` is what comes before the first marker, `sections[k]` the
/// lines after marker `k` up to the next one (the last found section runs to the end).
#[derive(Debug, PartialEq, Eq)]
pub struct Split<'a> {
    pub head: &'a [String],
    pub sections: Vec<&'a [String]>,
}

/// Cut `lines` at the markers of `chain`, in one pass. A marker must be a whole line, printed in
/// command order, exactly once: a marker repeated (also by the command's own output), out of order,
/// or missing gives None, except that a chain joined only by `&&` may stop early (a failed command),
/// and the sections found so far are then the split. None too when no marker is found, or when the
/// next marker is glued to the end of a line (the line before had no final newline: it did print).
pub fn split_output<'a>(chain: &Chain, lines: &'a [String]) -> Option<Split<'a>> {
    let index: HashMap<&str, usize> =
        chain.sections.iter().enumerate().map(|(k, s)| (s.marker.as_str(), k)).collect();
    let mut at: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(&k) = index.get(line.as_str()) {
            if k != at.len() {
                return None;
            }
            at.push(i);
        } else if let Some(next) = chain.sections.get(at.len()) {
            // The marker still to come printed glued to the end of a line (the line before had no
            // final newline): the cut cannot be trusted, so the output is not split.
            if line.ends_with(next.marker.as_str()) {
                return None;
            }
        }
    }
    if at.is_empty() || (at.len() < chain.sections.len() && !chain.all_and) {
        return None;
    }
    let sections = (0..at.len())
        .map(|k| {
            let end = at.get(k + 1).copied().unwrap_or(lines.len());
            &lines[at[k] + 1..end]
        })
        .collect();
    Some(Split { head: &lines[..at[0]], sections })
}

/// The rendering of a chain: the head as it is, then each marker line and the rendering of its
/// section (`filter::compress` for its command, in `config`'s mode). None when the command is not a
/// chain or the output does not split: the output is then handled as before.
pub fn compress_chain(cmd: &str, lines: &[String], config: &Config) -> Option<Vec<String>> {
    let chain = parse(cmd)?;
    let split = split_output(&chain, lines)?;
    let mut out: Vec<String> = split.head.to_vec();
    for (section, body) in chain.sections.iter().zip(&split.sections) {
        out.push(section.marker.clone());
        out.extend(crate::filter::compress(&section.command, body.to_vec(), config));
    }
    (bytes(&out) <= bytes(lines)).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sec(m: &str, c: &str) -> Section {
        Section { marker: m.into(), command: c.into() }
    }

    fn sections(cmd: &str) -> Vec<(String, String)> {
        parse(cmd).expect("a chain").sections.into_iter().map(|s| (s.marker, s.command)).collect()
    }

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(String::from).collect()
    }

    // ── S2: command parsing ───────────────────────────────────────────────────

    #[test]
    fn single_and_double_quoted_markers() {
        assert_eq!(
            sections("echo '== status'; git status; echo '== log'; git log -n 5"),
            vec![("== status".into(), "git status".into()), ("== log".into(), "git log -n 5".into())]
        );
        assert_eq!(sections("echo \"== status\"; git status"), vec![("== status".into(), "git status".into())]);
    }

    #[test]
    fn separators_and_hash_inside_quotes_do_not_split() {
        assert_eq!(
            sections("echo '== a; b && c | d # e'; git status"),
            vec![("== a; b && c | d # e".into(), "git status".into())]
        );
        assert_eq!(sections("echo \"it's == x\"; git status"), vec![("it's == x".into(), "git status".into())]);
        assert_eq!(sections("echo 'say \"hi\"'; git status"), vec![("say \"hi\"".into(), "git status".into())]);
    }

    #[test]
    fn echo_without_quotes_joins_its_words() {
        assert_eq!(sections("echo == status; git status"), vec![("== status".into(), "git status".into())]);
    }

    #[test]
    fn printf_with_a_newline_format() {
        assert_eq!(sections("printf '== x\\n'; git status"), vec![("== x".into(), "git status".into())]);
    }

    #[test]
    fn echo_options_variables_globs_redirects_and_substitutions_are_not_markers() {
        for cmd in [
            "echo -e '== a'; git status",
            "echo -n '== a'; git status",
            "echo \"$HOME\"; git status",
            "echo $HOME; git status",
            "echo \"== $X\"; git status",
            "echo == *; git status",
            "echo '== a' > out.txt; git status",
            "echo '== a' >out.txt; git status",
            "echo '== a' | cat; git status",
            "printf '== %s\\n' x; git status",
            "printf '== a'; git status",
            "echo '== a'; cat <<EOF\nx\nEOF",
        ] {
            assert!(parse(cmd).is_none(), "not a marker: {cmd}");
        }
    }

    #[test]
    fn compound_subshell_background_and_or_are_not_handled() {
        for cmd in [
            "echo '== a'; for f in x; do git status; done",
            "echo '== a'; while true; do git status; done",
            "echo '== a'; if true; then git status; fi",
            "echo '== a'; (cd sub; git status)",
            "echo '== a'; git status &",
            "echo '== a' & git status",
            "echo '== a' || git status",
            "echo '== a'; git status # note",
            "echo '== a'; echo $(date); git status",
            "echo '== a'; echo `date`; git status",
        ] {
            assert!(parse(cmd).is_none(), "not handled: {cmd}");
        }
    }

    #[test]
    fn a_real_command_before_the_first_marker_or_a_trailing_marker_is_not_handled() {
        assert!(parse("git status; echo '== log'; git log").is_none());
        assert!(parse("echo '== status'; git status; echo '== log'").is_none());
        assert!(parse("echo '== a'; echo '== b'; git status").is_none(), "a marker with no command");
        assert!(parse("git status; git log").is_none(), "a chain without markers");
    }

    #[test]
    fn setup_words_between_sections_are_skipped() {
        assert_eq!(
            sections("cd sub; echo '== a'; git status; export X=1; FOO=2; echo '== b'; git log"),
            vec![("== a".into(), "git status".into()), ("== b".into(), "git log".into())]
        );
    }

    #[test]
    fn newline_separated_chains() {
        assert_eq!(
            sections("echo '== a'\ngit status\necho '== b'\ngit log\n"),
            vec![("== a".into(), "git status".into()), ("== b".into(), "git log".into())]
        );
    }

    #[test]
    fn a_chain_joined_only_by_and_may_stop_early() {
        assert!(parse("echo '== a' && git status && echo '== b' && git log").unwrap().all_and);
        assert!(!parse("echo '== a' && git status; echo '== b' && git log").unwrap().all_and);
        assert!(!parse("echo '== a'; git status").unwrap().all_and);
    }

    #[test]
    fn a_repeated_marker_in_the_command_is_not_handled() {
        assert!(parse("echo '== a'; git status; echo '== a'; git log").is_none());
    }

    #[test]
    fn a_heredoc_is_not_handled_but_a_redirect_of_a_command_is() {
        assert!(parse("echo '== a'; git commit -F - <<EOF\nmsg\nEOF").is_none());
        assert_eq!(
            sections("echo '== a'; git status 2>&1; echo '== b'; git log >/dev/null"),
            vec![("== a".into(), "git status 2>&1".into()), ("== b".into(), "git log >/dev/null".into())]
        );
    }

    // ── S3: output splitting ──────────────────────────────────────────────────

    fn chain(cmd: &str) -> Chain {
        parse(cmd).expect("a chain")
    }

    #[test]
    fn output_splits_at_its_markers() {
        let c = chain("echo '== a'; git status; echo '== b'; git log");
        let out = lines("== a\nx\n== b\ny\nz");
        let split = split_output(&c, &out).unwrap();
        assert_eq!(split.head.len(), 0);
        assert_eq!(split.sections, vec![&out[1..2], &out[3..5]]);
    }

    #[test]
    fn a_missing_marker_in_a_semicolon_chain_is_not_split() {
        let c = chain("echo '== a'; git status; echo '== b'; git log");
        assert!(split_output(&c, &lines("== a\nx")).is_none());
        assert!(split_output(&c, &lines("x\ny")).is_none());
    }

    #[test]
    fn a_marker_twice_is_not_split_even_when_the_command_prints_it() {
        let c = chain("echo '== a'; cat notes; echo '== b'; git log");
        assert!(split_output(&c, &lines("== a\n== a\n== b\n")).is_none());
        assert!(split_output(&c, &lines("== a\n== b\n== b\n")).is_none());
    }

    #[test]
    fn markers_out_of_order_are_not_split() {
        let c = chain("echo '== a'; git status; echo '== b'; git log");
        assert!(split_output(&c, &lines("== b\n== a\n")).is_none());
    }

    #[test]
    fn an_empty_section_is_a_section() {
        let c = chain("echo '== a'; true; echo '== b'; git log");
        let out = lines("== a\n== b\ny");
        let split = split_output(&c, &out).unwrap();
        assert!(split.sections[0].is_empty());
        assert_eq!(split.sections[1], &out[2..]);
    }

    #[test]
    fn a_section_without_a_trailing_newline_leaves_its_marker_on_the_line_before() {
        let c = chain("echo '== a'; cat notes; echo '== b'; git log");
        // `x== b` is not the marker line: the marker is missing.
        assert!(split_output(&c, &lines("== a\nx== b\ny")).is_none());
    }

    #[test]
    fn crlf_output_is_not_split() {
        let c = chain("echo '== a'; git status; echo '== b'; git log");
        let out = vec!["== a\r".to_string(), "x".into(), "== b\r".into(), "y".into()];
        assert!(split_output(&c, &out).is_none());
    }

    #[test]
    fn an_and_chain_stopped_early_splits_what_was_found() {
        let c = chain("echo '== a' && ls /missing && echo '== b' && git log");
        let out = lines("== a\nls: cannot access '/missing'");
        let split = split_output(&c, &out).unwrap();
        assert_eq!(split.sections, vec![&out[1..2]], "the last found section runs to the end");
        assert!(split_output(&chain("echo '== a'; ls /missing; echo '== b'; git log"), &out).is_none());
    }

    #[test]
    fn a_missing_marker_glued_to_the_end_of_a_line_is_not_split() {
        // `cat` printed no final newline, so `== c` is glued to its last line: `== c` did print.
        let c = chain("echo '== a' && git status && echo '== b' && cat notes && echo '== c' && git log -n 3");
        let glued = lines("== a\nx\n== b\nno newline at end== c\nlog line");
        assert!(split_output(&c, &glued).is_none());
        // The same for a glued marker right after the last found marker's line.
        let c = chain("echo '== a' && cat notes && echo '== b' && git log");
        assert!(split_output(&c, &lines("== a\nno newline at end== b\nlog line")).is_none());
        // Markers printed as whole lines split as before.
        let whole = lines("== a\nx\n== b\nlog line");
        assert!(split_output(&c, &whole).is_some());
    }

    #[test]
    fn stderr_text_stays_in_its_section() {
        let c = chain("echo '== a'; git status; echo '== b'; git log");
        let out = lines("== a\nfatal: not a repo\n== b\nx");
        let split = split_output(&c, &out).unwrap();
        assert_eq!(split.sections[0], &out[1..2]);
    }

    #[test]
    fn text_before_the_first_marker_is_the_head() {
        let c = chain("echo '== a'; git status");
        let out = lines("setup line\n== a\nx");
        let split = split_output(&c, &out).unwrap();
        assert_eq!(split.head, &out[..1]);
        assert_eq!(split.sections, vec![&out[2..3]]);
    }

    #[test]
    fn a_compound_of_sections_is_built_without_a_section_for_setup() {
        assert_eq!(chain("cd x; echo '== a'; whoami").sections, vec![sec("== a", "whoami")]);
    }

    // ── T-336: the splitter used by dispatch ───────────────────────────────────

    #[test]
    fn a_substitution_is_one_word_for_the_splitter() {
        assert_eq!(statements("ls $(echo a; echo b)").map(|s| s.len()), Some(1));
        assert_eq!(statements("ls `echo a; echo b`").map(|s| s.len()), Some(1));
        assert_eq!(statements("ls $(echo ')'); pwd").map(|s| s.len()), Some(2));
        assert!(statements("ls $(echo a").is_none(), "an unclosed substitution");
    }

    /// T-336 review: the chain parser still rejects `||` and comments; dispatch joins at `||` and ends
    /// a line at a comment, and a `#` inside a word or quotes is text.
    #[test]
    fn or_else_and_comments_stay_rejected_for_the_chain_parser() {
        assert!(statements("echo '== a'; git status || true").is_none());
        assert!(statements("echo '== a'; git status # note").is_none());
    }

    #[test]
    fn dispatch_statements_join_at_or_else_and_end_at_a_comment() {
        let texts = |cmd: &str| -> Vec<String> {
            dispatch_statements(cmd)
                .expect("handled")
                .iter()
                .map(|(s, _)| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        assert_eq!(texts("git status || true"), vec!["git status", "true"]);
        assert_eq!(texts("git status  # tree"), vec!["git status"]);
        assert_eq!(texts("git status # tree\ngit log"), vec!["git status", "git log"]);
        assert_eq!(texts("cargo test a#b"), vec!["cargo test a#b"]);
        assert_eq!(texts("echo 'a # b'; git status"), vec!["echo 'a # b'", "git status"]);
        assert!(dispatch_statements("a & b").is_none(), "a background job stays rejected");
    }

    #[test]
    fn a_pipe_is_a_stage_boundary_only_outside_quotes_and_substitutions() {
        assert_eq!(last_pipe_stage("cargo build 2>&1 | grep error"), Some("grep error"));
        assert_eq!(last_pipe_stage("a | b | c"), Some("c"));
        assert_eq!(last_pipe_stage("demo show 'a | head'"), None);
        assert_eq!(last_pipe_stage("ls $(a | b)"), None);
        assert_eq!(last_pipe_stage("a || b"), None, "an or-else is not a pipe");
    }
}
