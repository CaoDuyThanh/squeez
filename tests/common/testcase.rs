//! The table of cases, `tests/testcase.csv` (T-274): a std-only reader shared by
//! the harness (`test_testcase_csv.rs`) and the family tests that check rows.
//!
//! CSV rules (RFC 4180):
//! - header `name,command,flag,original,normal,ultra`; six columns; LF line ends
//! - a field holding `,`, `"` or a newline is quoted; a `"` inside is written `""`
//! - a newline inside quotes is data, so the stored text is exact (a final LF included)
//! - CR is data only inside quotes. Outside quotes it is an error, so a CRLF
//!   checkout fails loudly instead of changing every expected byte
//! - a quote opens a field only at its start; after a closing quote only `,` or LF may follow
//! - the file ends with LF
//!
//! `flag` is `key=value;key=value` with the same keys as config.ini. Its keys are
//! not checked: an unknown key is ignored, as in config.ini.

#![allow(dead_code)]

use std::path::PathBuf;

pub const HEADER: [&str; 6] = ["name", "command", "flag", "original", "normal", "ultra"];
/// Cells that may not be empty. `flag` may be.
pub const REQUIRED: [&str; 5] = ["name", "command", "original", "normal", "ultra"];

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// Record number in the file. The header is record 1.
    pub row: usize,
    pub name: String,
    pub command: String,
    pub flag: String,
    pub original: String,
    pub normal: String,
    pub ultra: String,
}

/// Splits the text into records, each as (record number, fields).
pub fn records(text: &str) -> Result<Vec<(usize, Vec<String>)>, String> {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        FieldStart,
        Plain,
        Quoted,
        AfterQuote,
    }
    let mut out = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut state = State::FieldStart;
    let mut record = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if state == State::Quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => state = State::AfterQuote,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            ',' => {
                fields.push(std::mem::take(&mut field));
                state = State::FieldStart;
            }
            '\n' => {
                fields.push(std::mem::take(&mut field));
                out.push((record, std::mem::take(&mut fields)));
                record += 1;
                state = State::FieldStart;
            }
            '\r' => return Err(format!("row {record}: CR outside quotes (line ends must be LF)")),
            '"' if state == State::FieldStart => state = State::Quoted,
            '"' => return Err(format!("row {record}: quote inside an unquoted field")),
            _ if state == State::AfterQuote => {
                return Err(format!("row {record}: text after a closing quote"))
            }
            _ => {
                field.push(c);
                state = State::Plain;
            }
        }
    }
    if state == State::Quoted {
        return Err(format!("row {record}: quoted field never closes"));
    }
    if state != State::FieldStart || !fields.is_empty() || !field.is_empty() {
        return Err(format!("row {record}: the file must end with LF"));
    }
    Ok(out)
}

/// The `flag` cell: `key=value` pairs separated by `;`. Empty is fine.
pub fn check_flag(flag: &str) -> Result<(), String> {
    for pair in flag.split(';').filter(|p| !p.trim().is_empty()) {
        if !pair.contains('=') {
            return Err(format!("`{pair}` is not key=value"));
        }
    }
    Ok(())
}

pub fn parse_cases(text: &str) -> Result<Vec<Case>, String> {
    let mut records = records(text)?.into_iter();
    match records.next() {
        Some((_, header)) if header.iter().map(String::as_str).eq(HEADER) => {}
        Some((_, header)) => {
            return Err(format!(
                "row 1: header is `{}`, expected `{}`",
                header.join(","),
                HEADER.join(",")
            ))
        }
        None => return Err("the file is empty, expected a header row".to_string()),
    }
    let mut cases = Vec::new();
    let mut names: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut keys: std::collections::HashMap<(String, String, String), usize> =
        std::collections::HashMap::new();
    for (row, fields) in records {
        if fields.len() != HEADER.len() {
            return Err(format!("row {row}: {} columns, expected 6", fields.len()));
        }
        for (i, column) in HEADER.iter().enumerate() {
            if REQUIRED.contains(column) && fields[i].is_empty() {
                return Err(format!("row {row}: empty `{column}` cell"));
            }
        }
        check_flag(&fields[2]).map_err(|e| format!("row {row}: flag: {e}"))?;
        let case = Case {
            row,
            name: fields[0].clone(),
            command: fields[1].clone(),
            flag: fields[2].clone(),
            original: fields[3].clone(),
            normal: fields[4].clone(),
            ultra: fields[5].clone(),
        };
        if let Some(first) = names.insert(case.name.clone(), row) {
            return Err(format!(
                "row {row}: duplicate name `{}` (first at row {first})",
                case.name
            ));
        }
        let key = (case.command.clone(), case.flag.clone(), case.original.clone());
        if let Some(first) = keys.insert(key, row) {
            return Err(format!(
                "row {row}: duplicate case `{}`, same command, flag and original as row {first}",
                case.name
            ));
        }
        cases.push(case);
    }
    Ok(cases)
}

/// Every row of `tests/testcase.csv`. A parse error panics: the file is broken.
pub fn load() -> Vec<Case> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testcase.csv");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    parse_cases(&text).unwrap_or_else(|e| panic!("tests/testcase.csv: {e}"))
}
