//! Test-only helpers shared by the rewriters' unit tests (`#[cfg(test)]`, T-298). A family's
//! `mod tests` imports them instead of keeping its own copy.

/// The lines of a listing given as string slices.
pub fn v(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|s| s.to_string()).collect()
}

/// The lines of a text, split at its newlines.
pub fn text_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}
