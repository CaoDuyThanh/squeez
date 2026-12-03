//! `terraform` (rewrite.md entry 22): one rewriter for each subcommand of the list in the
//! entry: `version`, `init`, `validate`, `fmt -check`, `plan`, `apply`, `destroy`,
//! `output`, `state list`, `show`. The plan, apply and destroy output is read by
//! `terraform_plan.rs`. Every other form (`workspace`, `providers`, `graph`, `console`,
//! `version -json`, `plan -json`, ...) is not matched, so it keeps today's path.
//!
//! Normal drops the fixed template sentences and keeps every fact: the provider lines,
//! the status line, the first sentence of the lock-file note, the diff of `fmt`, the
//! resource lines, the footer and the outputs. Ultra keeps the counts, the addresses,
//! the ids of the steps, the outputs and every failure (as one `error ...` line, the
//! code excerpt cut). An output that has none of its own shape is not understood:
//! `None`, so the listing is the generic lossless pass.

use super::columns::counted;
use super::paths::{is_program};
use super::terraform_plan;
use super::{Facts, Rewriter};
use crate::strategies::normal;

/// The Normal and Ultra listings of one output, and the facts both are built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub normal: Vec<String>,
    pub ultra: Vec<String>,
    pub facts: Vec<String>,
}

pub struct Terraform;

/// The words of a command after the `terraform` program, with env and `key=value`
/// words left out.
fn words(cmd: &str) -> Vec<&str> {
    let all: Vec<&str> = cmd
        .split_whitespace()
        .filter(|w| !w.contains('=') && *w != "env" && *w != "time")
        .collect();
    match all.split_first() {
        Some((first, rest)) if is_program(first, "terraform") => rest.to_vec(),
        _ => Vec::new(),
    }
}

impl Rewriter for Terraform {
    type Model = Listing;

    fn name(&self) -> &'static str {
        "terraform"
    }

    fn matches(&self, cmd: &str) -> bool {
        let w = words(cmd);
        let Some(sub) = w.first() else {
            return false;
        };
        let json = w.iter().any(|x| *x == "-json" || *x == "-raw");
        match *sub {
            "version" => !json,
            "init" | "validate" => true,
            "plan" | "apply" | "destroy" | "show" => !json,
            "output" => !json,
            "fmt" => w.contains(&"-check"),
            "state" => w.get(1) == Some(&"list"),
            _ => false,
        }
    }

    fn parse(&self, cmd: &str, lines: &[String]) -> Option<Listing> {
        let cleaned = normal::clean_lines(lines);
        let w = words(cmd);
        match *w.first()? {
            "version" => version(&cleaned),
            "init" => init(&cleaned),
            "validate" => validate(&cleaned),
            "fmt" => fmt(&cleaned),
            "plan" | "apply" | "destroy" => terraform_plan::listing(&cleaned),
            "output" => output(&cleaned),
            "state" => state_list(&cleaned),
            "show" => show(&cleaned),
            _ => None,
        }
    }

    fn normal(&self, l: &Listing) -> Vec<String> {
        l.normal.clone()
    }

    fn ultra(&self, l: &Listing) -> Vec<String> {
        l.ultra.clone()
    }

    /// The facts of the output, whatever its subcommand: the first listing that reads it.
    fn facts(&self, lines: &[String]) -> Option<Facts> {
        let cleaned = normal::clean_lines(lines);
        let found = [version, validate, fmt, init, state_list, show]
            .iter()
            .find_map(|read| read(&cleaned))
            .map(|l| l.facts)
            .or_else(|| terraform_plan::facts_any(&cleaned))
            .or_else(|| show_normal(&cleaned).map(|l| l.facts))
            .or_else(|| output(&cleaned).map(|l| l.facts))?;
        Some(found.into_iter().collect())
    }
}

// ── version ─────────────────────────────────────────────────────────────────────────

/// `terraform version`: the version and the platform, the newer release from the
/// notice, the download URL, and the providers (`+ provider addr version`).
fn version(lines: &[String]) -> Option<Listing> {
    if lines.first()?.contains(" on ") {
        return version_normal(lines);
    }
    let v = lines.first()?.strip_prefix("Terraform v")?;
    let platform = lines.get(1)?.strip_prefix("on ")?;
    let mut latest: Option<(String, String)> = None;
    let mut providers: Vec<(String, String)> = Vec::new();
    let mut i = 2;
    while i < lines.len() {
        let line = lines[i].as_str();
        if line.trim().is_empty() {
            i += 1;
        } else if line.starts_with("Your version of Terraform is out of date!") {
            let next = lines.get(i + 1)?;
            let body = next.strip_prefix("is ")?;
            let (new, after) = body.split_once(". You can update by downloading from ")?;
            latest = Some((new.to_string(), after.to_string()));
            i += 2;
        } else if let Some(p) = line.strip_prefix("+ provider ") {
            let (addr, ver) = p.split_once(' ')?;
            providers.push((addr.to_string(), ver.to_string()));
            i += 1;
        } else {
            return None;
        }
    }

    Some(version_listing(v, platform, latest.as_ref().map(|(n, u)| (n.as_str(), u.as_str())), &providers))
}

/// The Normal and Ultra forms and the facts of a version output.
fn version_listing(v: &str, platform: &str, latest: Option<(&str, &str)>, providers: &[(String, String)]) -> Listing {
    let head = match latest {
        Some((new, url)) => format!("Terraform v{v} < {new} newest on {platform} | update at {url}"),
        None => format!("Terraform v{v} on {platform}"),
    };
    let mut normal = vec![head];
    normal.extend(providers.iter().map(|(a, ver)| format!("+ provider {a} {ver}")));
    let ultra_head = match latest {
        Some((new, _)) => format!("Terraform v{v} < {new} newest"),
        None => format!("Terraform v{v}"),
    };
    let mut ultra = vec![ultra_head];
    ultra.extend(providers.iter().map(|(a, ver)| format!("provider {} {ver}", short_provider(a))));

    let mut facts = vec![format!("version v{v}"), format!("platform {platform}")];
    if let Some((new, url)) = latest {
        facts.push(format!("latest {new}"));
        facts.push(format!("url {url}"));
    }
    facts.extend(providers.iter().map(|(a, ver)| format!("provider {a} {ver}")));
    Listing { normal, ultra, facts }
}

/// The Normal form of `version`: `Terraform vX < new newest on platform | update at url`,
/// or `Terraform vX on platform`, then the provider lines.
fn version_normal(lines: &[String]) -> Option<Listing> {
    let head = lines.first()?.strip_prefix("Terraform v")?;
    let (v, latest, platform) = match head.split_once(" < ") {
        Some((v, rest)) => {
            let (new, rest) = rest.split_once(" newest on ")?;
            let (platform, url) = rest.split_once(" | update at ")?;
            (v, Some((new, url)), platform)
        }
        None => {
            let (v, platform) = head.split_once(" on ")?;
            (v, None, platform)
        }
    };
    let mut providers = Vec::new();
    for line in &lines[1..] {
        let p = line.strip_prefix("+ provider ")?;
        let (addr, ver) = p.split_once(' ')?;
        providers.push((addr.to_string(), ver.to_string()));
    }
    Some(version_listing(v, platform, latest, &providers))
}

/// `registry.terraform.io/hashicorp/null` is `hashicorp/null`.
fn short_provider(addr: &str) -> &str {
    addr.strip_prefix("registry.terraform.io/").unwrap_or(addr)
}

// ── init ────────────────────────────────────────────────────────────────────────────

/// The first sentence of the paragraph that starts at `lines[i]`. A paragraph ends at a
/// blank line or at a line that starts another part of the output (the Normal form has
/// no blank line between the note and the status line).
fn first_sentence(lines: &[String], i: usize) -> (String, usize) {
    let mut end = i;
    let mut text = String::new();
    while end < lines.len() && !lines[end].trim().is_empty() && (end == i || !starts_init_part(&lines[end])) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(lines[end].trim());
        end += 1;
    }
    let sentence = match text.find(". ") {
        Some(at) => text[..=at].to_string(),
        None => text,
    };
    (sentence, end)
}

/// A line that starts a part of `terraform init` output other than a paragraph's rest.
fn starts_init_part(line: &str) -> bool {
    line == "Terraform has been successfully initialized!"
        || line.starts_with("- ")
        || line.starts_with("Error: ")
        || line.starts_with("You may now begin")
        || line.starts_with("If you ever set")
}

fn skip_paragraph(lines: &[String], i: usize) -> usize {
    let mut end = i;
    while end < lines.len() && !lines[end].trim().is_empty() {
        end += 1;
    }
    end
}

/// `terraform init`: the provider lines, the lock-file note (its first sentence), the
/// status line. The progress headings and the hint paragraphs are template text.
fn init(lines: &[String]) -> Option<Listing> {
    let mut normal = Vec::new();
    let mut providers = Vec::new();
    let mut status = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        if line.trim().is_empty()
            || line == "Initializing the backend..."
            || line == "Initializing provider plugins..."
        {
            i += 1;
        } else if line.starts_with("Error: ") {
            let block = &lines[i..];
            let mut out = normal;
            out.extend(block.iter().filter(|l| !l.trim().is_empty()).cloned());
            return Some(Listing {
                normal: out,
                ultra: vec![terraform_plan::error_ultra(block)],
                facts: vec![format!("error {}", non_blank(block))],
            });
        } else if let Some(body) = line.strip_prefix("- ") {
            normal.push(line.to_string());
            if let Some(p) = body.strip_prefix("Installed ") {
                let mut parts = p.split_whitespace();
                let (name, ver) = (parts.next()?, parts.next()?);
                providers.push(format!("{name} {ver}"));
            } else if body == "terraform.io/builtin/terraform is built in to Terraform" {
                providers.push("terraform.io/builtin/terraform (built in)".to_string());
            }
            i += 1;
        } else if line.starts_with("Terraform has created a lock file") || line.starts_with("Terraform has made some changes") {
            let (sentence, end) = first_sentence(lines, i);
            normal.push(sentence);
            i = end;
        } else if line == "Terraform has been successfully initialized!" {
            normal.push(line.to_string());
            status = true;
            i += 1;
        } else if line.starts_with("You may now begin working") || line.starts_with("If you ever set or change") {
            i = skip_paragraph(lines, i);
        } else {
            return None;
        }
    }
    if !status {
        return None;
    }
    let ultra = if providers.is_empty() {
        "init ok".to_string()
    } else {
        format!("init ok | providers: {}", providers.join(", "))
    };
    let facts: Vec<String> = normal.iter().map(|l| format!("init {l}")).collect();
    Some(Listing { normal, ultra: vec![ultra], facts })
}

// ── validate ────────────────────────────────────────────────────────────────────────

/// `terraform validate`: the success line, or a failure block.
fn validate(lines: &[String]) -> Option<Listing> {
    let first = lines.iter().position(|l| !l.trim().is_empty())?;
    let body: &[String] = {
        let end = lines.iter().rposition(|l| !l.trim().is_empty())? + 1;
        &lines[first..end]
    };
    if body == ["Success! The configuration is valid."] {
        return Some(Listing {
            normal: vec!["Success! The configuration is valid.".to_string()],
            ultra: vec!["valid".to_string()],
            facts: vec!["valid".to_string()],
        });
    }
    if body[0].starts_with("Error: ") {
        let normal_lines: Vec<String> = body.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
        return Some(Listing {
            facts: vec![format!("error {}", non_blank(body))],
            ultra: vec![terraform_plan::error_ultra(body)],
            normal: normal_lines,
        });
    }
    None
}

// ── fmt -check ──────────────────────────────────────────────────────────────────────

/// `terraform fmt -check -diff`: the files that need formatting, each with its diff. The
/// Normal form is the output itself (the diff is the fact); Ultra names the files and
/// counts their changed lines.
fn fmt(lines: &[String]) -> Option<Listing> {
    let mut files: Vec<(String, usize, usize)> = Vec::new();
    for line in lines {
        let line = line.as_str();
        if let Some(name) = line.strip_prefix("--- old/") {
            // The name line before the header has already started this file.
            if files.last().map(|f| f.0.as_str()) != Some(name) {
                files.push((name.to_string(), 0, 0));
            }
        } else if line.starts_with("+++ ") || line.starts_with("@@ ") || line.starts_with(' ') || line.is_empty() {
            // a header, a hunk, a context line or a gap: counted nowhere
        } else if line.starts_with('+') {
            files.last_mut()?.1 += 1;
        } else if line.starts_with('-') {
            files.last_mut()?.2 += 1;
        } else if line.contains(' ') {
            return None;
        } else {
            files.push((line.to_string(), 0, 0));
        }
    }
    if files.is_empty() {
        return None;
    }
    let n = files.len();
    let verb = if n == 1 { "needs" } else { "need" };
    let listed: Vec<String> = files
        .iter()
        .map(|(f, a, d)| if *a == 0 && *d == 0 { f.clone() } else { format!("{f} (+{a} -{d})") })
        .collect();
    let ultra = format!("fmt: {} {verb} formatting: {}", counted(n, "file", "files"), listed.join(", "));
    let facts = files.iter().map(|(f, a, d)| format!("fmt {f} +{a} -{d}")).collect();
    Some(Listing { normal: lines.to_vec(), ultra: vec![ultra], facts })
}

// ── output ──────────────────────────────────────────────────────────────────────────

/// `terraform output`: `name = value` lines. Already the smallest form: both modes keep
/// them as they are.
fn output(lines: &[String]) -> Option<Listing> {
    let body: Vec<String> = lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
    if body.is_empty() {
        return None;
    }
    let facts = body.iter().map(|l| format!("output {l}")).collect();
    Some(Listing { normal: body.clone(), ultra: body, facts })
}

// ── state list ──────────────────────────────────────────────────────────────────────

/// `terraform state list`: one address per line. Ultra: the count and the addresses.
fn state_list(lines: &[String]) -> Option<Listing> {
    let body: Vec<String> = lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect();
    if body.is_empty() || body.iter().any(|l| l.contains(' ') || !l.contains('.')) {
        return None;
    }
    let ultra = format!("{}: {}", counted(body.len(), "resource", "resources"), body.join(", "));
    let facts = body.iter().map(|l| format!("address {l}")).collect();
    Some(Listing { normal: body, ultra: vec![ultra], facts })
}

// ── show ────────────────────────────────────────────────────────────────────────────

/// `terraform show`: each resource as one line `addr: key=value ...`, the outputs on one
/// line. Ultra: the count, the addresses and the outputs.
fn show(lines: &[String]) -> Option<Listing> {
    let mut resources: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        if line.trim().is_empty() {
            i += 1;
        } else if let Some(addr) = line.strip_prefix("# ").and_then(|r| r.strip_suffix(':')) {
            let head = lines.get(i + 1)?;
            if !head.starts_with("resource \"") || !head.ends_with('{') {
                return None;
            }
            let mut attrs = Vec::new();
            i += 2;
            loop {
                let l = lines.get(i)?;
                if l == "}" {
                    break;
                }
                let (k, v) = l.trim().split_once(" = ")?;
                attrs.push((k.trim().to_string(), v.to_string()));
                i += 1;
            }
            resources.push((addr.to_string(), attrs));
            i += 1;
        } else if line == "Outputs:" {
            i += 1;
            while i < lines.len() && lines[i].trim().is_empty() {
                i += 1;
            }
            while i < lines.len() && !lines[i].trim().is_empty() {
                outputs.push(lines[i].clone());
                i += 1;
            }
        } else {
            return None;
        }
    }
    if resources.is_empty() && outputs.is_empty() {
        return None;
    }
    let mut normal: Vec<String> = resources
        .iter()
        .map(|(addr, attrs)| {
            let items: Vec<String> = attrs.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{addr}: {}", items.join(" "))
        })
        .collect();
    if !outputs.is_empty() {
        normal.push(format!("Outputs: {}", outputs.join("; ")));
    }
    let addrs: Vec<&str> = resources.iter().map(|(a, _)| a.as_str()).collect();
    let mut ultra = if resources.is_empty() {
        String::new()
    } else {
        format!("{}: {}", counted(resources.len(), "resource", "resources"), addrs.join(", "))
    };
    if !outputs.is_empty() {
        if !ultra.is_empty() {
            ultra.push_str(" | ");
        }
        ultra.push_str(&format!("outputs: {}", outputs.join("; ")));
    }
    let mut facts: Vec<String> = resources
        .iter()
        .map(|(addr, attrs)| {
            let items: Vec<String> = attrs.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("show {addr} {}", items.join(" "))
        })
        .collect();
    facts.extend(outputs.iter().map(|o| format!("output {o}")));
    Some(Listing { normal, ultra: vec![ultra], facts })
}

/// The Normal form of `show`: `addr: key=value ...` per resource, `Outputs: ...`.
fn show_normal(lines: &[String]) -> Option<Listing> {
    let mut facts = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(items) = line.strip_prefix("Outputs: ") {
            for item in terraform_plan::split_top(items, ';') {
                facts.push(format!("output {item}"));
            }
            continue;
        }
        let (addr, body) = line.split_once(": ")?;
        if addr.contains(' ') || !addr.contains('.') {
            return None;
        }
        let items = terraform_plan::split_top(body, ' ');
        for item in &items {
            let (key, _) = item.split_once('=')?;
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                return None;
            }
        }
        facts.push(format!("show {addr} {}", items.join(" ")));
    }
    if facts.is_empty() {
        return None;
    }
    Some(Listing { normal: lines.to_vec(), ultra: lines.to_vec(), facts })
}

/// The non-blank lines of a block, joined: the facts of a failure.
fn non_blank(block: &[String]) -> String {
    block.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}
