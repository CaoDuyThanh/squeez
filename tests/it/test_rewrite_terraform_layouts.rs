//! `terraform` layouts (rewrite.md entry 22), checked on the real captures of the case
//! table (`tf_*` and `terraform_version` rows of tests/testcase.csv).
//!
//! R3: the facts of a Normal rendering are rebuilt here by an independent reader of the
//! Normal text and compared with the facts of the raw output read by an independent
//! reader of the raw text. What Normal drops is stated in `dropped` below. Ultra keeps
//! the counts, the addresses, the outputs and every failure in full.

use crate::common;

use common::rewrite::assert_normal_lossless;
use common::text_lines;
use common::testcase::load;
use squeez::rewrite::{for_command, Family, Level};
use std::collections::BTreeSet;
use squeez::strategies::normal::bytes;


fn family(cmd: &str) -> &'static dyn Family {
    for_command(cmd).expect("the terraform row has a family")
}

/// Every `tf_*` row and the `terraform_version` row.
fn tf_rows() -> Vec<(String, String, Vec<String>)> {
    load()
        .into_iter()
        .filter(|c| c.name.starts_with("tf_") || c.name == "terraform_version")
        .map(|c| (c.name.clone(), c.command.clone(), text_lines(&c.original)))
        .collect()
}

/// Rows of plan, apply and destroy (the resource blocks and the footer).
fn plan_rows() -> Vec<(String, String, Vec<String>)> {
    tf_rows()
        .into_iter()
        .filter(|(n, _, _)| {
            ["tf_plan", "tf_apply", "tf_destroy"].iter().any(|p| n.starts_with(p))
                && !n.starts_with("tf_plan_ansi")
                && n != "tf_plan_out"
        })
        .collect()
}


// ── R3: an independent reader of the raw output and of the Normal text ──────────────

/// Canonical facts: one string per fact, the same shape from both readers.
type Facts = BTreeSet<String>;

/// The raw output, read on its own: resource blocks with their attributes, the footer,
/// the output changes, the apply steps, the outputs, and a failure.
fn raw_facts(raw: &[String]) -> Facts {
    let mut facts = Facts::new();
    let mut i = 0;
    let mut pending: Vec<(String, String, usize)> = Vec::new(); // (addr, id, still)
    while i < raw.len() {
        let line = raw[i].as_str();
        if let Some(body) = line.strip_prefix("  # ") {
            let (addr, verb) = if let Some(a) = body.strip_suffix(" must be replaced") {
                (a, "replace")
            } else {
                let (a, what) = body.split_once(" will be ").expect("a block header");
                let verb = match what {
                    "created" => "create",
                    "updated in-place" => "update",
                    "destroyed" => "destroy",
                    "replaced, as requested" => "replace-requested",
                    other => panic!("an unknown action {other}"),
                };
                (a, verb)
            };
            let mut attrs = Vec::new();
            i += 1;
            // The optional `# (because ...)` reason, then the resource line.
            let mut reason = String::new();
            if let Some(r) = raw[i].trim_start().strip_prefix("# (because ") {
                reason = format!(" because {}", r.trim_end_matches(')'));
                i += 1;
            }
            i += 1; // resource line
            while raw[i] != "    }" {
                let t = raw[i].trim_start();
                if !t.starts_with("# ") {
                    let (sign, body) = match t.chars().next() {
                        Some(c @ ('+' | '-' | '~')) if t[1..].starts_with(' ') => (c, &t[2..]),
                        _ => (' ', t),
                    };
                    let (key, value) = body.split_once(" = ").expect("an attribute");
                    let key = key.trim();
                    match sign {
                        '+' => attrs.push(format!("{key}+{value}")),
                        '-' => attrs.push(format!("{key}-{}", value.trim_end_matches(" -> null"))),
                        '~' => {
                            let (old, new) = value.split_once(" -> ").expect("a change");
                            attrs.push(format!("{key}~{old}->{new}"));
                        }
                        _ => {} // unchanged: not printed by Normal, not a fact
                    }
                }
                i += 1;
            }
            attrs.sort();
            facts.insert(format!("{verb} {addr}{reason} {}", attrs.join(" ")));
        } else if line.starts_with("Plan: ") || line.starts_with("No changes.") {
            facts.insert(format!("footer {line}"));
        } else if line == "Changes to Outputs:" {
            i += 1;
            while i < raw.len() && raw[i].starts_with("  ") && raw[i].len() > 4 && "+-~".contains(raw[i].as_bytes()[2] as char) {
                facts.insert(format!("change {}", raw[i][2..].trim()));
                i += 1;
            }
            continue;
        } else if line == "Outputs:" {
            i += 1;
            while i < raw.len() && raw[i].is_empty() {
                i += 1;
            }
            while i < raw.len() && !raw[i].is_empty() {
                facts.insert(format!("output {}", raw[i]));
                i += 1;
            }
            continue;
        } else if line.starts_with("Apply complete!") || line.starts_with("Destroy complete!") {
            facts.insert(format!("complete {line}"));
        } else if let Some((addr, rest)) = line.split_once(": ") {
            if rest.starts_with("Refreshing state...") {
                facts.insert(format!("refresh {line}"));
            } else if addr.contains(" (") {
                facts.insert(format!("verbatim {line}"));
            } else if let Some(tail) = rest.strip_prefix("Creating...") {
                let _ = tail;
                pending.push((addr.to_string(), String::new(), 0));
            } else if let Some(tail) = rest.strip_prefix("Destroying... [id=") {
                pending.push((addr.to_string(), tail.trim_end_matches(']').to_string(), 0));
            } else if let Some(tail) = rest.strip_prefix("Modifying... [id=") {
                pending.push((addr.to_string(), tail.trim_end_matches(']').to_string(), 0));
            } else if rest.starts_with("Still creating...") {
                if let Some(p) = pending.iter_mut().rev().find(|p| p.0 == addr) {
                    p.2 += 1;
                }
            } else if let Some(tail) = rest.strip_prefix("Creation complete after ") {
                let p = pending.iter().rposition(|p| p.0 == addr).map(|at| pending.remove(at));
                let id = tail.split("[id=").nth(1).map(|s| s.trim_end_matches(']').to_string()).unwrap_or_else(|| p.as_ref().map(|p| p.1.clone()).unwrap_or_default());
                let still = p.map(|p| p.2).unwrap_or(0);
                facts.insert(format!("step created {addr} {id} {} {still}", tail.split_whitespace().next().unwrap_or("")));
            } else if let Some(tail) = rest.strip_prefix("Destruction complete after ") {
                let p = pending.iter().rposition(|p| p.0 == addr).map(|at| pending.remove(at));
                let id = p.as_ref().map(|p| p.1.clone()).unwrap_or_default();
                facts.insert(format!("step destroyed {addr} {id} {} 0", tail.split_whitespace().next().unwrap_or("")));
            } else if let Some(tail) = rest.strip_prefix("Modifications complete after ") {
                let p = pending.iter().rposition(|p| p.0 == addr).map(|at| pending.remove(at));
                let id = p.as_ref().map(|p| p.1.clone()).unwrap_or_default();
                facts.insert(format!("step updated {addr} {id} {} 0", tail.split_whitespace().next().unwrap_or("")));
            }
        }
        i += 1;
    }
    facts
}

/// The Normal text, read on its own, into the same canonical facts.
fn normal_facts(normal: &[String]) -> Facts {
    let mut facts = Facts::new();
    for line in normal {
        if line.is_empty() {
            continue;
        }
        if line.contains(": Refreshing state...") {
            facts.insert(format!("refresh {line}"));
        } else if let Some(rest) = ["create ", "update ", "replace ", "destroy "].iter().find_map(|p| line.strip_prefix(p)) {
            let verb = line.split(' ').next().unwrap();
            // A replacement's reason has `: ` inside its parentheses: the head ends at `): `.
            let (head, body) = if verb == "replace" && rest.contains(" (") {
                let (h, b) = rest.split_once("): ").expect("a replacement line");
                (format!("{h})"), b)
            } else {
                let (h, b) = rest.split_once(": ").expect("a block line");
                (h.to_string(), b)
            };
            let head = head.as_str();
            // `(because R)` is a reason; `(as requested)` and `(forces replacement: ...)`
            // are the replacement's kind, read from the raw verb below, not facts of their own.
            let mut verb = verb;
            let (addr, reason) = match head.split_once(" (because ") {
                Some((a, r)) => (a, format!(" because {}", r.trim_end_matches(')'))),
                None => match head.split_once(" (") {
                    Some((a, why)) if why.trim_end_matches(')') == "as requested" => {
                        verb = "replace-requested";
                        (a, String::new())
                    }
                    Some((a, why)) if why.starts_with("forces replacement") => (a, String::new()),
                    Some((a, why)) => (a, format!(" ({})", why.trim_end_matches(')'))),
                    None => (head, String::new()),
                },
            };
            let mut attrs = Vec::new();
            for item in split_items(body, verb) {
                if let Some((k, change)) = item.split_once(": ").filter(|(_, c)| c.contains(" -> ")) {
                    let (old, new) = change.split_once(" -> ").unwrap();
                    if new == "null" && verb == "replace" {
                        attrs.push(format!("{k}-{old}"));
                    } else {
                        attrs.push(format!("{k}~{old}->{new}"));
                    }
                } else {
                    let (k, v) = item.split_once('=').expect("key=value");
                    let sign = if verb == "destroy" { '-' } else { '+' };
                    attrs.push(format!("{k}{sign}{v}"));
                }
            }
            attrs.sort();
            facts.insert(format!("{verb} {addr}{reason} {}", attrs.join(" ")));
        } else if line.starts_with("Plan: ") || line.starts_with("No changes.") {
            facts.insert(format!("footer {line}"));
        } else if line.contains(" (") && line.contains("): ") {
            facts.insert(format!("verbatim {line}"));
        } else if let Some(items) = line.strip_prefix("Changes to Outputs: ") {
            for item in items.split("; ") {
                facts.insert(format!("change {item}"));
            }
        } else if let Some(items) = line.strip_prefix("Outputs: ") {
            for item in items.split("; ") {
                facts.insert(format!("output {item}"));
            }
        } else if line.starts_with("Apply complete!") || line.starts_with("Destroy complete!") {
            facts.insert(format!("complete {line}"));
        } else if let Some(rest) = line.strip_prefix("created ").or(line.strip_prefix("destroyed ")).or(line.strip_prefix("updated ")) {
            let verb = line.split(' ').next().unwrap();
            let verb = match verb {
                "created" => "created",
                "destroyed" => "destroyed",
                _ => "updated",
            };
            let (addr, tail) = rest.split_once(" [id=").expect("a step");
            let (id, after) = tail.split_once(']').unwrap();
            let after = after.trim();
            let (dur, still) = match after.split_once(' ') {
                Some((d, s)) => (d, s.trim_start_matches("(still creating x").trim_end_matches(')').to_string()),
                None => (after, "0".to_string()),
            };
            let verb = if verb == "created" { "created" } else { verb };
            facts.insert(format!("step {verb} {addr} {id} {dur} {}", if still.is_empty() { "0" } else { &still }));
        }
    }
    facts
}

/// The items of a Normal block: space-separated `key=value` for create and destroy, comma
/// separated `key: old -> new` for update and replace; quotes and brackets keep their
/// spaces.
fn split_items(body: &str, verb: &str) -> Vec<String> {
    let sep = if verb == "create" || verb == "destroy" { ' ' } else { ',' };
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut start) = (0i32, false, 0usize);
    for (i, c) in body.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' | '{' if !quoted => depth += 1,
            ')' | '}' if !quoted => depth -= 1,
            c if c == sep && !quoted && depth == 0 => {
                out.push(body[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(body[start..].trim().to_string());
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// What Normal drops, by design (rewrite.md entry 22): the intro sentence and the legend
/// of plan and apply, the `Terraform will perform` line, the `(N unchanged attribute
/// hidden)` line, the `Creating...` / `Provisioning with` progress lines, the `─` rule,
/// the `Note:` and `Terraform has compared` paragraphs, and the alignment padding. The
/// unchanged attributes of an update are dropped too (they are not changes).
#[test]
fn normal_rebuilds_the_facts_of_the_raw_output_on_every_plan_apply_and_destroy_row() {
    let rows = plan_rows();
    assert_eq!(rows.len(), 13, "the plan, apply and destroy rows: {:?}", rows.iter().map(|r| &r.0).collect::<Vec<_>>());
    for (name, cmd, raw) in rows {
        let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
        let want = raw_facts(&raw);
        let got = normal_facts(&normal);
        assert_eq!(got, want, "{name}: the facts of the Normal text are the facts of the raw output");
    }
}

#[test]
fn the_framework_facts_oracle_holds_on_every_terraform_row() {
    for (name, cmd, raw) in tf_rows() {
        if for_command(&cmd).is_none() {
            continue;
        }
        let f = family(&cmd);
        if f.render(&cmd, &raw, Level::Normal).is_none() {
            continue;
        }
        assert_normal_lossless(f, &cmd, &raw);
        let _ = name;
    }
}

#[test]
fn the_version_undoes_to_the_original_exactly() {
    // `Terraform v1.11.3 < 1.17.2 newest on linux_amd64 | update at URL` back to the three
    // lines and the notice of the real output: nothing is lost.
    let (_, cmd, raw) = tf_rows().into_iter().find(|r| r.0 == "terraform_version").expect("the version row");
    let normal = family(&cmd).render(&cmd, &raw, Level::Normal).expect("parses");
    let head = normal[0].strip_prefix("Terraform v").expect("header");
    let (v, rest) = head.split_once(" < ").expect("a notice");
    let (new, rest) = rest.split_once(" newest on ").expect("newest");
    let (platform, url) = rest.split_once(" | update at ").expect("update");
    let undone = vec![
        format!("Terraform v{v}"),
        format!("on {platform}"),
        String::new(),
        "Your version of Terraform is out of date! The latest version".to_string(),
        format!("is {new}. You can update by downloading from {url}"),
    ];
    assert_eq!(undone, raw, "undoing the version layout gives the real output back");
}

// ── Ultra keeps the counts, the addresses, the outputs and the failures ─────────────

#[test]
fn ultra_keeps_the_counts_the_addresses_and_the_outputs() {
    for (name, cmd, raw) in plan_rows() {
        let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).expect("parses").join("\n");
        // Per action, Ultra keeps the first ADDRESS_CAP addresses and says how many more.
        let mut per_action: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        for line in &raw {
            // Apply and destroy print the summary only, as the entry's apply sample does; the
            // addresses of a plan are in its Ultra line.
            if let Some(body) = line.strip_prefix("  # ").filter(|_| name.starts_with("tf_plan")) {
                let addr = body.split(" will be ").next().unwrap().trim_end_matches(" must be replaced").to_string();
                let action = if body.contains("created") { "create" } else if body.contains("destroyed") { "destroy" } else { "replace" };
                per_action.entry(action).or_default().push(addr);
            }
            if let Some(counts) = line.strip_prefix("Plan: ").filter(|_| name.starts_with("tf_plan")) {
                let counts = counts.trim_end_matches('.');
                assert!(ultra.contains(counts), "{name}: Ultra keeps the counts {counts:?}:\n{ultra}");
            }
            if let Some(counts) = line.strip_prefix("Apply complete! Resources: ") {
                let counts = counts.trim_end_matches('.');
                let short = line.replacen("! Resources: ", ": ", 1);
                assert!(ultra.contains(&short) || ultra.contains(counts), "{name}: Ultra keeps {counts:?}:\n{ultra}");
            }
        }
        for (action, addrs) in &per_action {
            for (k, addr) in addrs.iter().enumerate() {
                if k < 10 {
                    assert!(ultra.contains(addr.as_str()), "{name}: Ultra keeps the address {addr}:\n{ultra}");
                }
            }
            if addrs.len() > 10 {
                assert!(ultra.contains(&format!("{action} ")) && ultra.contains(&format!(" (+{} more)", addrs.len() - 10)), "{name}: Ultra says how many more {action}s:\n{ultra}");
            }
        }
        if raw.iter().any(|l| l == "Outputs:") {
            let out = raw.iter().skip_while(|l| *l != "Outputs:").skip(1).find(|l| l.contains(" = ")).expect("an output");
            assert!(ultra.contains(out.as_str()), "{name}: Ultra keeps the output {out:?}:\n{ultra}");
        }
    }
}

#[test]
fn ultra_keeps_each_failure_in_full_on_every_error_row() {
    let cases = [
        ("tf_validate_error", vec!["error ", "Reference to undeclared input variable", "An input variable with the name \"nope\" has not been declared. Did you mean \"name\"?"]),
        ("tf_apply_error", vec!["error main.tf:6: local-exec provisioner error", "Error running command 'exit 1': exit status 1. Output:"]),
        ("tf_init_lock_change", vec!["error: Failed to query available provider packages", "locked provider registry.terraform.io/hashicorp/null 3.3.2 does not match configured version constraint 3.2.4; must use terraform init -upgrade to allow selection of new versions"]),
    ];
    for (name, needles) in cases {
        let (_, cmd, raw) = tf_rows().into_iter().find(|r| r.0 == name).expect("the error row");
        let ultra = family(&cmd).render(&cmd, &raw, Level::Ultra).expect("parses").join("\n");
        for n in needles {
            assert!(ultra.contains(n), "{name}: Ultra keeps {n:?}:\n{ultra}");
        }
    }
}

#[test]
fn ultra_is_never_larger_than_normal_on_any_terraform_row() {
    for (name, cmd, raw) in tf_rows() {
        let Some(f) = for_command(&cmd) else { continue };
        let Some(normal) = f.render(&cmd, &raw, Level::Normal) else { continue };
        let ultra = f.render(&cmd, &raw, Level::Ultra).expect("parses");
        assert!(bytes(&ultra) <= bytes(&normal), "{name}: Ultra is larger than Normal");
    }
}

#[test]
fn the_forms_outside_the_list_are_not_this_layout() {
    for cmd in ["terraform version -json", "terraform workspace list", "terraform providers", "terraform graph", "terraform console"] {
        assert!(for_command(cmd).is_none(), "{cmd} is not matched by the terraform family");
    }
}

#[test]
fn a_plan_with_a_replacement_names_it_as_requested_or_forced() {
    let (_, cmd, raw) = tf_rows().into_iter().find(|r| r.0 == "tf_plan_replace").expect("the replace row");
    let normal = family(&cmd).render(&cmd, &raw, Level::Normal).unwrap();
    assert!(normal.iter().any(|l| l.starts_with("replace terraform_data.a (as requested): ")), "{normal:?}");
    let (_, cmd, raw) = tf_rows().into_iter().find(|r| r.0 == "tf_plan_forces").expect("the forced row");
    let normal = family(&cmd).render(&cmd, &raw, Level::Normal).unwrap();
    assert!(
        normal.iter().any(|l| l.starts_with("replace terraform_data.f (forces replacement: triggers_replace): ")),
        "{normal:?}"
    );
}
