//! `lsmod` (rewrite.md entry 31, T-315, `docs/command-formats.md` section 2.4). The table is
//! `Module Size Used by`, one module per line; the used-by list is the last cell and is kept verbatim.
//!
//! Normal: the same lines with one space between the cells (the padding is the only loss).
//! Ultra: `N modules, T KiB` (the sizes summed, in whole KiB), then the ten largest and the ten
//! smallest modules as `name size` (ties keep the listing order). With 20 modules or fewer, one
//! `all:` line lists every module in listing order instead. A listing that does not split as
//! the table (no header, a line without its size or its used-by cell) is not this layout: unchanged.

use super::columns::{counted, is_digits, split_fields};
use super::paths::is_program;
use super::{Facts, Rewriter};

/// The header line, as lsmod prints it (and as Normal keeps it: one space between the cells).
const HEADER: &str = "Module Size Used by";
/// Modules listed by each of the two Ultra lists (largest, smallest).
const ULTRA_TOP: usize = 10;
/// With this many modules or fewer, Ultra lists them all instead of the two ends.
const ULTRA_ALL_MAX: usize = 20;

pub struct Lsmod;

/// One module: its name, its size in bytes, and its used-by list (`0`, or `a,b` after the count).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub size: u64,
    pub used_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub modules: Vec<Module>,
}

/// The table of a listing, or `None` when its lines are not lsmod's.
fn parse_listing(lines: &[String]) -> Option<Listing> {
    let (header, rows) = lines.split_first()?;
    let (cells, tail) = split_fields(header, 2)?;
    if cells != ["Module", "Size"] || tail != "Used by" || rows.is_empty() {
        return None;
    }
    let modules = rows
        .iter()
        .map(|l| {
            let (cells, used_by) = split_fields(l, 2)?;
            let size = cells[1];
            if !is_digits(size) {
                return None;
            }
            Some(Module { name: cells[0].to_string(), size: size.parse().ok()?, used_by: used_by.to_string() })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Listing { modules })
}

/// `name size`, the Ultra form of a module.
fn named(m: &Module) -> String {
    format!("{} {}", m.name, m.size)
}

impl Rewriter for Lsmod {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "lsmod"
    }

    fn matches(&self, cmd: &str) -> bool {
        cmd.split_whitespace().next().is_some_and(|w| is_program(w, "lsmod"))
    }

    fn parse(&self, _cmd: &str, lines: &[String]) -> Option<Listing> {
        parse_listing(lines)
    }

    fn normal(&self, m: &Listing) -> Vec<String> {
        std::iter::once(HEADER.to_string())
            .chain(m.modules.iter().map(|x| format!("{} {} {}", x.name, x.size, x.used_by)))
            .collect()
    }

    fn ultra(&self, m: &Listing) -> Vec<String> {
        let total: u64 = m.modules.iter().map(|x| x.size).sum();
        let mut out = vec![format!("{}, {} KiB", counted(m.modules.len(), "module", "modules"), total / 1024)];
        let list = |mods: &[&Module]| mods.iter().map(|x| named(x)).collect::<Vec<_>>().join(", ");
        let in_order: Vec<&Module> = m.modules.iter().collect();
        if m.modules.len() <= ULTRA_ALL_MAX {
            out.push(format!("all: {}", list(&in_order)));
            return out;
        }
        // Stable sorts: equal sizes keep the listing order.
        let mut largest = in_order.clone();
        largest.sort_by(|a, b| b.size.cmp(&a.size));
        let mut smallest = in_order;
        smallest.sort_by(|a, b| a.size.cmp(&b.size));
        out.push(format!("largest: {}", list(&largest[..ULTRA_TOP])));
        out.push(format!("smallest: {}", list(&smallest[..ULTRA_TOP])));
        out
    }

    /// The facts are the modules: name, size and used-by list. Read from the table or from its
    /// Normal form (the same cells, one space apart).
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = Rewriter::clean(self, lines);
        let listing = parse_listing(&cleaned)?;
        Some(listing.modules.iter().map(|x| format!("module|{}|{}|{}", x.name, x.size, x.used_by)).collect())
    }

    /// A listing that is not lsmod's table keeps its old path (no generic cut).
    fn generic_fallback(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::testutil::text_lines;

    fn table(rows: &[(&str, u64, &str)]) -> String {
        let mut s = String::from("Module                  Size  Used by\n");
        for (n, size, used) in rows {
            s.push_str(&format!("{n:<22} {size:>7}  {used}\n"));
        }
        s
    }

    #[test]
    fn normal_is_one_space_between_the_cells() {
        let text = table(&[("tcp_diag", 16384, "0"), ("inet_diag", 24576, "2 tcp_diag,udp_diag")]);
        let m = parse_listing(&text_lines(&text)).unwrap();
        assert_eq!(Lsmod.normal(&m), text_lines("Module Size Used by\ntcp_diag 16384 0\ninet_diag 24576 2 tcp_diag,udp_diag"));
    }

    #[test]
    fn twenty_modules_or_fewer_are_listed_in_full() {
        let rows: Vec<(String, u64, &str)> = (0..20).map(|i| (format!("m{i}"), 16384 + i, "0")).collect();
        let text = table(&rows.iter().map(|(n, s, u)| (n.as_str(), *s, *u)).collect::<Vec<_>>());
        let m = parse_listing(&text_lines(&text)).unwrap();
        let ultra = Lsmod.ultra(&m);
        assert_eq!(ultra.len(), 2, "the count line and one list");
        assert!(ultra[1].starts_with("all: m0 16384, m1 16385"), "{}", ultra[1]);
    }

    #[test]
    fn more_than_twenty_modules_give_the_ten_largest_and_the_ten_smallest_with_ties_in_listing_order() {
        // 21 modules: sizes 16384 (eleven of them) and 20480 (ten): the smallest ten are the first
        // ten 16384s, the largest ten the ten 20480s, and the eleventh 16384 is in neither list.
        let rows: Vec<(String, u64, &str)> =
            (0..21).map(|i| (format!("m{i:02}"), if i < 11 { 16384 } else { 20480 }, "0")).collect();
        let text = table(&rows.iter().map(|(n, s, u)| (n.as_str(), *s, *u)).collect::<Vec<_>>());
        let m = parse_listing(&text_lines(&text)).unwrap();
        let ultra = Lsmod.ultra(&m);
        assert_eq!(ultra[0], format!("21 modules, {} KiB", (11 * 16384 + 10 * 20480) / 1024));
        assert_eq!(ultra[1], "largest: m11 20480, m12 20480, m13 20480, m14 20480, m15 20480, m16 20480, m17 20480, m18 20480, m19 20480, m20 20480");
        assert_eq!(ultra[2], "smallest: m00 16384, m01 16384, m02 16384, m03 16384, m04 16384, m05 16384, m06 16384, m07 16384, m08 16384, m09 16384");
    }

    #[test]
    fn a_row_that_does_not_split_is_not_this_layout() {
        assert!(parse_listing(&text_lines("Module Size Used by\ntcp_diag 16384\n")).is_none(), "no used-by cell");
        assert!(parse_listing(&text_lines("Module Size Used by\ntcp_diag big 0\n")).is_none(), "a size that is not a number");
        assert!(parse_listing(&text_lines("Name Size Used by\ntcp_diag 16384 0\n")).is_none(), "another header");
        assert!(parse_listing(&text_lines("Module Size Used by\n")).is_none(), "no modules");
        assert!(!Lsmod.generic_fallback());
    }

    #[test]
    fn matches_lsmod_only() {
        assert!(Lsmod.matches("lsmod"));
        assert!(Lsmod.matches("/usr/sbin/lsmod"));
        assert!(!Lsmod.matches("modprobe lsmod"));
    }
}
