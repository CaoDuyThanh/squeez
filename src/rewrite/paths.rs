//! Paths and program names that several rewrite families read the same way (T-298).
//!
//! `base_name` and `is_program` answer "which program is this command word?" for the
//! `matches` of every family (`/usr/bin/docker` is `docker`). `common_dir` is the directory
//! a list of files shares, cut at a `/`: eslint's file heading and grep's shared directory.

/// The last component of a path or command word: `/usr/bin/docker` gives `docker`.
pub fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether a command word names the program `name`, with or without its directory.
pub fn is_program(word: &str, name: &str) -> bool {
    base_name(word) == name
}

/// The directory (with its trailing slash) every path in `paths` lives in; empty when they
/// share none.
pub fn common_dir<'a>(mut paths: impl Iterator<Item = &'a str>) -> &'a str {
    let Some(first) = paths.next() else { return "" };
    let mut end = first.len();
    for p in paths {
        let shared = first
            .bytes()
            .zip(p.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        end = end.min(shared);
    }
    // `/` is one byte, so `i + 1` is a char boundary even when `end` is not.
    match first.as_bytes()[..end].iter().rposition(|&b| b == b'/') {
        Some(i) => &first[..=i],
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_word_names_its_program_with_or_without_a_directory() {
        assert!(is_program("docker", "docker"));
        assert!(is_program("/usr/bin/docker", "docker"));
        assert!(!is_program("docker-compose", "docker"));
        assert!(!is_program("/usr/bin/docker-compose", "docker"));
        assert_eq!(base_name("a/b/c"), "c");
        assert_eq!(base_name("plain"), "plain");
        assert_eq!(base_name(""), "");
    }

    #[test]
    fn the_shared_directory_is_cut_at_a_slash() {
        assert_eq!(common_dir(["a/b/x.rs", "a/b/y.rs"].into_iter()), "a/b/");
        assert_eq!(common_dir(["a/bc/x", "a/bd/y"].into_iter()), "a/");
        assert_eq!(common_dir(["a/b/x", "a/b"].into_iter()), "a/");
        assert_eq!(common_dir(["x.rs", "y.rs"].into_iter()), "");
        assert_eq!(common_dir(["a/x.rs"].into_iter()), "a/");
        assert_eq!(common_dir(std::iter::empty()), "");
    }
}
