//! `lsmod` (T-315, rewrite.md entry 31, `docs/command-formats.md` section 2.4). The rows are
//! `lsmod_*` in `tests/testcase.csv`. Each original is the real output of `lsmod` on this machine,
//! through a pipeline where the row needs fewer or other lines (`head`, `grep`, `awk`, `sed`): the command field
//! is `lsmod`, which is what selects the family.
//!
//! The undo of Normal is the table with its cells compared, not re-padded: Normal is the original
//! with one space between the cells, so the only thing lost is the alignment padding (the entry's
//! stated loss). The Ultra numbers are computed here from the raw cells, independently of the family.

use crate::common;

use common::rewrite::*;
use common::testcase::load;
use squeez::rewrite::{for_command, render_command, Family, Level};

fn family() -> &'static dyn Family {
    for_command("lsmod").expect("lsmod has a family")
}

fn row(name: &str) -> common::testcase::Case {
    load().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no row `{name}`"))
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
}

/// The modules of a raw listing: name and size (in bytes), in listing order.
fn modules(raw: &[String]) -> Vec<(String, u64)> {
    raw[1..]
        .iter()
        .map(|l| {
            let cells: Vec<&str> = l.split_whitespace().collect();
            (cells[0].to_string(), cells[1].parse().unwrap())
        })
        .collect()
}

/// The Ultra lines the entry describes, computed from the modules: the count line, then the list
/// of all (20 or fewer), or the ten largest and the ten smallest (ties in listing order).
fn expected_ultra(mods: &[(String, u64)]) -> Vec<String> {
    let total: u64 = mods.iter().map(|m| m.1).sum();
    let noun = if mods.len() == 1 { "module" } else { "modules" };
    let mut out = vec![format!("{} {noun}, {} KiB", mods.len(), total / 1024)];
    let show = |v: &[&(String, u64)]| v.iter().map(|m| format!("{} {}", m.0, m.1)).collect::<Vec<_>>().join(", ");
    if mods.len() <= 20 {
        out.push(format!("all: {}", show(&mods.iter().collect::<Vec<_>>())));
        return out;
    }
    let mut desc: Vec<&(String, u64)> = mods.iter().collect();
    desc.sort_by(|a, b| b.1.cmp(&a.1));
    let mut asc: Vec<&(String, u64)> = mods.iter().collect();
    asc.sort_by(|a, b| a.1.cmp(&b.1));
    out.push(format!("largest: {}", show(&desc[..10])));
    out.push(format!("smallest: {}", show(&asc[..10])));
    out
}

/// The rows that are lsmod's table (the others keep their old path).
const TABLE_ROWS: [&str; 6] = ["lsmod_sample", "lsmod_head20", "lsmod_head21", "lsmod_long_used_by", "lsmod_no_users", "lsmod_equal_sizes"];

#[test]
fn normal_keeps_every_cell_and_the_facts_on_every_table_row() {
    for name in TABLE_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family();
        let normal = f.render("lsmod", &raw, Level::Normal).expect("a lsmod table renders in Normal");
        assert_normal_lossless(f, "lsmod", &raw);
        assert_eq!(normal.len(), raw.len(), "{name}: one line per line");
        for (r, n) in raw.iter().zip(&normal) {
            // Only the padding between the cells differs: the cells are the same, in the same order.
            assert_eq!(r.split_whitespace().collect::<Vec<_>>(), n.split_whitespace().collect::<Vec<_>>(), "{name}");
            assert_eq!(n, &n.split_whitespace().collect::<Vec<_>>().join(" "), "{name}: one space between cells");
        }
        assert_eq!(normal, lines_of(&c.normal), "{name}: the CSV cell is this Normal");
    }
}

#[test]
fn ultra_is_the_count_then_the_two_ends_or_all_of_them_and_is_never_larger_than_normal() {
    for name in TABLE_ROWS {
        let c = row(name);
        let raw = lines_of(&c.original);
        let f = family();
        let ultra = f.render("lsmod", &raw, Level::Ultra).expect("a lsmod table renders in Ultra");
        let normal = f.render("lsmod", &raw, Level::Normal).unwrap();
        assert_eq!(ultra, expected_ultra(&modules(&raw)), "{name}: the Ultra the entry describes");
        assert!(ultra.iter().map(|l| l.len() + 1).sum::<usize>() <= normal.iter().map(|l| l.len() + 1).sum::<usize>(), "{name}");
        assert_never_larger(f, "lsmod", &raw);
        assert_deterministic(f, "lsmod", &raw);
    }
}

#[test]
fn the_sample_is_the_entry_ultra_byte_for_byte() {
    let c = row("lsmod_sample");
    let ultra = render_command("lsmod", &lines_of(&c.original), Level::Ultra).unwrap();
    assert_eq!(ultra[0], "143 modules, 23988 KiB");
    assert_eq!(
        ultra[1],
        "largest: nvidia 11431936, nvidia_uvm 1818624, nvidia_modeset 1724416, kvm 1019904, drm 618496, kvm_intel 380928, aesni_intel 376832, snd_usb_audio 368640, snd_soc_core 335872, bridge 311296"
    );
    assert_eq!(
        ultra[2],
        "smallest: tcp_diag 16384, udp_diag 16384, iptable_raw 16384, xt_nat 16384, xt_conntrack 16384, stp 16384, llc 16384, ip6table_nat 16384, ip6table_filter 16384, iptable_nat 16384"
    );
    assert_eq!(ultra.iter().map(|l| l.len() + 1).sum::<usize>(), 391, "the entry's Ultra size");
}

#[test]
fn the_tie_at_the_cut_keeps_the_listing_order() {
    // bridge (listing line 11) and drm_kms_helper (line 117) are both 311296 bytes: the tenth of the
    // largest is bridge, the first of them in listing order.
    let c = row("lsmod_sample");
    let ultra = render_command("lsmod", &lines_of(&c.original), Level::Ultra).unwrap();
    assert!(ultra[1].ends_with("bridge 311296"), "{}", ultra[1]);
    assert!(!ultra[1].contains("drm_kms_helper"));
}

#[test]
fn equal_sizes_keep_the_listing_order_in_both_lists() {
    let c = row("lsmod_equal_sizes");
    let raw = lines_of(&c.original);
    let ultra = family().render("lsmod", &raw, Level::Ultra).unwrap();
    let first_ten: Vec<String> = modules(&raw).iter().take(10).map(|m| format!("{} {}", m.0, m.1)).collect();
    assert_eq!(ultra[1], format!("largest: {}", first_ten.join(", ")));
    assert_eq!(ultra[2], format!("smallest: {}", first_ten.join(", ")));
}

#[test]
fn twenty_or_fewer_is_one_list_and_exactly_twenty_one_is_the_two_ends() {
    let head20 = row("lsmod_head20");
    assert_eq!(modules(&lines_of(&head20.original)).len(), 20);
    let ultra = family().render("lsmod", &lines_of(&head20.original), Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 2, "the count and the one list");
    let head21 = row("lsmod_head21");
    assert_eq!(modules(&lines_of(&head21.original)).len(), 21);
    let ultra = family().render("lsmod", &lines_of(&head21.original), Level::Ultra).unwrap();
    assert_eq!(ultra.len(), 3, "the count and the two ends");
    assert!(ultra[1].starts_with("largest: "));
    assert!(ultra[2].starts_with("smallest: "));
}

#[test]
fn a_module_with_a_long_used_by_list_and_one_with_no_users_keep_their_cells() {
    let long = row("lsmod_long_used_by");
    let normal = family().render("lsmod", &lines_of(&long.original), Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l.starts_with("snd 106496 32 snd_hda_codec_generic,snd_seq,snd_seq_device,")), "the list is verbatim");
    let none = row("lsmod_no_users");
    let normal = family().render("lsmod", &lines_of(&none.original), Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l == "bpfilter 16384 0"), "a module with no users keeps its 0");
}

#[test]
fn a_listing_that_does_not_split_as_the_table_keeps_its_old_path() {
    for name in ["lsmod_not_split", "lsmod_header_only"] {
        let c = row(name);
        let raw = lines_of(&c.original);
        assert!(family().render("lsmod", &raw, Level::Normal).is_none(), "{name}: not the table");
        assert!(render_command("lsmod", &raw, Level::Normal).is_none(), "{name}: the command keeps its old path");
    }
}
