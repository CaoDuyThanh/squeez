//! `terraform plan`, `apply` and `destroy` output (rewrite.md entry 22).
//!
//! The output is read into: the refresh lines (`x: Refreshing state... [id=...]`), the
//! resource blocks (`  # addr will be created | updated in-place | destroyed | must be
//! replaced | will be replaced, as requested`, then the resource's attribute lines up
//! to `    }`), the footer (`Plan: ...` or `No changes.`), the `Changes to Outputs:`
//! list, the `-out` notes, the apply progress (`x: Creating...`, `x: Creation complete
//! after Ns [id=...]`, `Still creating...`, provisioner lines), the `Apply complete!` /
//! `Destroy complete!` line, the `Outputs:` section and a failure (`Error: ...`, kept to
//! the end). The intro sentence, the legend, the `Terraform will perform` line and the
//! `Terraform has compared` / `Note:` paragraphs are template text and are not read.
//! Anything else is not understood: `None` (the listing is not this layout).
//!
//! Normal: one line per resource (`create addr: attr=value ...`, `update addr: attr:
//! old -> new, ...`, `replace addr (forces replacement: attr | as requested): ...`,
//! `destroy addr: attr=value ...`), the footer, the output changes, the notes, one line
//! per apply step (`created addr [id=...] Ns`), the complete line, the outputs on one
//! line. A failure is kept whole, without its blank lines.
//!
//! Ultra: `Plan: ... | create a, b | update c | outputs: name` (or `no changes`), or for
//! an apply `Apply complete: ... | outputs: name = value`; the address list per action is
//! capped at [`ADDRESS_CAP`]. A failure is one line: `error <file>:<line>: <title>: <message>`.

use super::columns::more_marker;
use super::terraform::Listing;

/// How many addresses Ultra prints per action before `(+N more)`.
pub const ADDRESS_CAP: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Create,
    Update,
    Replace,
    Destroy,
}

impl Verb {
    fn word(self) -> &'static str {
        match self {
            Verb::Create => "create",
            Verb::Update => "update",
            Verb::Replace => "replace",
            Verb::Destroy => "destroy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Unchanged: the value as printed.
    Same(String),
    /// `+ key = value`.
    Added(String),
    /// `- key = value`.
    Removed(String),
    /// `~ key = old -> new`.
    Changed { old: String, new: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    pub key: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub addr: String,
    pub verb: Verb,
    /// `replace` requested with `-replace=...` (as opposed to forced by a change).
    pub requested: bool,
    /// The `# (because ...)` reason of a destroy (or a create or update of a moved resource).
    pub reason: Option<String>,
    pub attrs: Vec<Attr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Created,
    Updated,
    Destroyed,
}

impl Done {
    fn word(self) -> &'static str {
        match self {
            Done::Created => "created",
            Done::Updated => "updated",
            Done::Destroyed => "destroyed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// One finished step: `created addr [id=...] Ns`, with the Still creating count.
    Step { done: Done, addr: String, id: String, dur: String, still: usize },
    /// A provisioner line, kept as printed.
    Verbatim(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub sign: char,
    pub name: String,
    /// The value part as printed (`"x"`, or `"old" -> "new"`, or `-> null`).
    pub rest: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub refresh: Vec<String>,
    pub blocks: Vec<Block>,
    /// `Plan: ...` or `No changes. Your infrastructure matches the configuration.`
    pub footer: Option<String>,
    pub changes: Vec<Change>,
    pub saved: Option<String>,
    pub apply_cmd: Option<String>,
    pub progress: Vec<Progress>,
    /// `Apply complete! ...` or `Destroy complete! ...`.
    pub complete: Option<String>,
    /// The `Outputs:` section, `name = value` as printed.
    pub outputs: Vec<String>,
    /// The failure block (`Error: ...` to the end), as printed.
    pub error: Option<Vec<String>>,
}

pub fn parse_run(lines: &[String]) -> Option<Run> {
    let mut run = Run::default();
    let mut pending: Vec<(String, Done, String, usize)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if line.starts_with("Terraform used the selected providers") {
            while i < lines.len() && !lines[i].starts_with("Terraform will perform") && !lines[i].starts_with("No changes.") {
                i += 1;
            }
            continue;
        }
        if line.starts_with("Terraform will perform") || line.starts_with("Terraform has compared") || line.starts_with("and found no differences") {
            i += 1;
            continue;
        }
        if line.starts_with("Note: ") {
            // The hint paragraph after a plan without -out: template text.
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("  # ") {
            let block = parse_block(rest, lines, &mut i)?;
            run.blocks.push(block);
            i += 1;
            continue;
        }
        if line.starts_with("Plan: ") || line.starts_with("No changes.") {
            if run.footer.is_some() {
                return None;
            }
            run.footer = Some(line.to_string());
            i += 1;
            continue;
        }
        if line == "Changes to Outputs:" {
            i += 1;
            while i < lines.len() && lines[i].len() > 4 && lines[i].starts_with("  ") && "+-~".contains(lines[i].as_bytes()[2] as char) {
                let sign = lines[i].as_bytes()[2] as char;
                let body = &lines[i][4..];
                let (name, rest) = body.split_once(" = ")?;
                run.changes.push(Change { sign, name: name.to_string(), rest: rest.to_string() });
                i += 1;
            }
            continue;
        }
        if line.starts_with('─') {
            i += 1;
            continue;
        }
        if let Some(path) = line.strip_prefix("Saved the plan to: ") {
            run.saved = Some(path.to_string());
            i += 1;
            while i < lines.len() && lines[i].trim().is_empty() {
                i += 1;
            }
            if i < lines.len() && lines[i].starts_with("To perform exactly") {
                i += 1;
            }
            if i < lines.len() && lines[i].starts_with("    terraform apply") {
                run.apply_cmd = Some(lines[i].trim().to_string());
                i += 1;
            }
            continue;
        }
        if line.starts_with("Apply complete!") || line.starts_with("Destroy complete!") {
            run.complete = Some(line.to_string());
            i += 1;
            continue;
        }
        if line == "Outputs:" {
            i += 1;
            while i < lines.len() && lines[i].trim().is_empty() {
                i += 1;
            }
            while i < lines.len() && !lines[i].trim().is_empty() {
                if !lines[i].contains(" = ") || lines[i].starts_with(' ') {
                    return None;
                }
                run.outputs.push(lines[i].clone());
                i += 1;
            }
            continue;
        }
        if line.starts_with("Error: ") {
            run.error = Some(lines[i..].to_vec());
            break;
        }
        if let Some((addr, rest)) = line.split_once(": ") {
            if rest.starts_with("Refreshing state...") {
                run.refresh.push(line.to_string());
                i += 1;
                continue;
            }
            if rest.starts_with("Provisioning with ") {
                i += 1;
                continue;
            }
            if is_provisioner(addr) {
                run.progress.push(Progress::Verbatim(line.to_string()));
                i += 1;
                continue;
            }
            if !addr.contains(' ') && addr.contains('.') {
                apply_step(addr, rest, &mut run, &mut pending)?;
                i += 1;
                continue;
            }
        }
        return None;
    }
    let understood = !run.blocks.is_empty()
        || run.footer.is_some()
        || run.complete.is_some()
        || !run.progress.is_empty()
        || run.error.is_some();
    understood.then_some(run)
}

/// One apply step line `addr: rest`. The start (`Creating...`, `Destroying... [id=]`,
/// `Modifying... [id=]`) is pending until its `complete` line.
fn apply_step(addr: &str, rest: &str, run: &mut Run, pending: &mut Vec<(String, Done, String, usize)>) -> Option<()> {
    if rest == "Creating..." {
        pending.push((addr.to_string(), Done::Created, String::new(), 0));
    } else if let Some(tail) = rest.strip_prefix("Destroying... ") {
        pending.push((addr.to_string(), Done::Destroyed, id_of(tail), 0));
    } else if let Some(tail) = rest.strip_prefix("Modifying... ") {
        pending.push((addr.to_string(), Done::Updated, id_of(tail), 0));
    } else if let Some(tail) = rest.strip_prefix("Still creating... ") {
        let _ = tail;
        let entry = pending.iter_mut().rev().find(|p| p.0 == addr)?;
        entry.3 += 1;
    } else if let Some(tail) = rest.strip_prefix("Creation complete after ") {
        let (done, id, still) = take_pending(pending, addr, Done::Created)?;
        run.progress.push(Progress::Step { done, addr: addr.to_string(), id: id_or(tail, id), dur: dur_of(tail)?, still });
    } else if let Some(tail) = rest.strip_prefix("Destruction complete after ") {
        let (done, id, still) = take_pending(pending, addr, Done::Destroyed)?;
        run.progress.push(Progress::Step { done, addr: addr.to_string(), id, dur: dur_of(tail)?, still });
    } else if let Some(tail) = rest.strip_prefix("Modifications complete after ") {
        let (done, id, still) = take_pending(pending, addr, Done::Updated)?;
        run.progress.push(Progress::Step { done, addr: addr.to_string(), id: id_or(tail, id), dur: dur_of(tail)?, still });
    } else {
        return None;
    }
    Some(())
}

fn take_pending(pending: &mut Vec<(String, Done, String, usize)>, addr: &str, done: Done) -> Option<(Done, String, usize)> {
    let at = pending.iter().rposition(|p| p.0 == addr && p.1 == done)?;
    let (_, done, id, still) = pending.remove(at);
    Some((done, id, still))
}

/// The `[id=...]` of a step line, without the brackets.
fn id_of(tail: &str) -> String {
    tail.split_once("[id=").and_then(|(_, r)| r.strip_suffix(']')).unwrap_or("").to_string()
}

/// The id of a completion line, else the id the start line had.
fn id_or(tail: &str, pending_id: String) -> String {
    let id = id_of(tail);
    if id.is_empty() {
        pending_id
    } else {
        id
    }
}

/// The duration of a completion line: `after 12s [id=...]` gives `12s`.
fn dur_of(tail: &str) -> Option<String> {
    tail.split_whitespace().next().map(str::to_string)
}

/// A block: `rest` is the header after `  # `, `lines[*i]` is that header line. On
/// return `*i` is the closing `    }` line.
fn parse_block(rest: &str, lines: &[String], i: &mut usize) -> Option<Block> {
    let (addr, verb, requested) = if let Some(addr) = rest.strip_suffix(" must be replaced") {
        (addr, Verb::Replace, false)
    } else {
        let (addr, what) = rest.split_once(" will be ")?;
        match what {
            "created" => (addr, Verb::Create, false),
            "updated in-place" => (addr, Verb::Update, false),
            "destroyed" => (addr, Verb::Destroy, false),
            "replaced, as requested" => (addr, Verb::Replace, true),
            _ => return None,
        }
    };
    *i += 1;
    // `# (because ...)` says why a resource is destroyed (or changed by a move): a fact.
    let reason = lines
        .get(*i)
        .and_then(|l| l.trim_start().strip_prefix("# (because "))
        .and_then(|r| r.strip_suffix(')'))
        .map(str::to_string);
    if reason.is_some() {
        *i += 1;
    }
    let head = lines.get(*i)?;
    // The resource line is `  + resource ...` or `-/+ resource ...` (a replacement).
    if !head.contains(" resource \"") || !head.ends_with('{') {
        return None;
    }
    *i += 1;
    let mut attrs = Vec::new();
    loop {
        let line = lines.get(*i)?;
        if line == "    }" {
            break;
        }
        let t = line.trim_start();
        if t.starts_with("# ") {
            *i += 1;
            continue;
        }
        let (sign, body) = split_sign(t);
        let (key, value) = match body.strip_suffix(" = {") {
            // An object: its attribute lines follow, up to the closing brace at this indent.
            Some(key) => {
                let mut parts = Vec::new();
                *i += 1;
                loop {
                    let inner = lines.get(*i)?;
                    let it = inner.trim_start();
                    if it.starts_with('}') {
                        break;
                    }
                    let (isign, ibody) = split_sign(it);
                    if isign == '~' {
                        return None;
                    }
                    let (k, v) = ibody.split_once(" = ")?;
                    parts.push(format!("{} = {v}", k.trim()));
                    *i += 1;
                }
                let closing = lines.get(*i)?.trim_start();
                (key.trim().to_string(), format!("{{{}}}{}", parts.join(", "), &closing[1..]))
            }
            None => {
                let (key, value) = body.split_once(" = ")?;
                (key.trim().to_string(), value.to_string())
            }
        };
        let kind = match sign {
            '~' => {
                let (old, new) = value.split_once(" -> ")?;
                Kind::Changed { old: old.to_string(), new: new.to_string() }
            }
            '+' => Kind::Added(value),
            '-' => Kind::Removed(value.strip_suffix(" -> null").unwrap_or(&value).to_string()),
            _ => Kind::Same(value),
        };
        attrs.push(Attr { key, kind });
        *i += 1;
    }
    Some(Block { addr: addr.to_string(), verb, requested, reason, attrs })
}

/// The sign of an attribute line (`+`, `~`, `-` or none) and the text after it.
fn split_sign(t: &str) -> (char, &str) {
    for (sign, prefix) in [('+', "+ "), ('~', "~ "), ('-', "- ")] {
        if let Some(body) = t.strip_prefix(prefix) {
            return (sign, body);
        }
    }
    (' ', t)
}

fn value_of(kind: &Kind) -> String {
    match kind {
        Kind::Same(v) | Kind::Added(v) | Kind::Removed(v) => v.clone(),
        Kind::Changed { new, .. } => new.clone(),
    }
}

/// The Normal line of one resource block.
fn block_line(b: &Block) -> String {
    match b.verb {
        Verb::Create | Verb::Destroy => {
            let attrs: Vec<String> = b.attrs.iter().map(|a| format!("{}={}", a.key, value_of(&a.kind))).collect();
            format!("{} {}{}: {}", b.verb.word(), b.addr, reason_text(b), attrs.join(" "))
        }
        Verb::Update => {
            let changed: Vec<String> = b.attrs.iter().filter_map(change_text).collect();
            format!("update {}{}: {}", b.addr, reason_text(b), changed.join(", "))
        }
        Verb::Replace => {
            let forced: Vec<&str> = b
                .attrs
                .iter()
                .filter(|a| matches!(&a.kind, Kind::Changed { new, .. } if new != "(known after apply)"))
                .map(|a| a.key.as_str())
                .collect();
            let why = if b.requested { "as requested".to_string() } else { format!("forces replacement: {}", forced.join(", ")) };
            let changed: Vec<String> = b.attrs.iter().filter_map(|a| change_text(a).or_else(|| added_text(a)).or_else(|| removed_text(a))).collect();
            format!("replace {} ({why}): {}", b.addr, changed.join(", "))
        }
    }
}

/// ` (because R)` when the block has a reason.
fn reason_text(b: &Block) -> String {
    b.reason.as_ref().map(|r| format!(" (because {r})")).unwrap_or_default()
}

/// `key: old -> new` for a changed attribute, else nothing.
fn change_text(a: &Attr) -> Option<String> {
    match &a.kind {
        Kind::Changed { old, new } => Some(format!("{}: {old} -> {new}", a.key)),
        _ => None,
    }
}

/// `key: value -> null` for an attribute removed in a replacement (`- key = value`).
fn removed_text(a: &Attr) -> Option<String> {
    match &a.kind {
        Kind::Removed(v) => Some(format!("{}: {v} -> null", a.key)),
        _ => None,
    }
}

/// `key=value` for an attribute added in a replacement (`+ key = value`).
fn added_text(a: &Attr) -> Option<String> {
    match &a.kind {
        Kind::Added(v) => Some(format!("{}={v}", a.key)),
        _ => None,
    }
}

fn plan_counts(footer: &str) -> String {
    footer.trim_end_matches('.').to_string()
}

fn changes_line(changes: &[Change]) -> Option<String> {
    if changes.is_empty() {
        return None;
    }
    let items: Vec<String> = changes.iter().map(|c| format!("{} {} = {}", c.sign, c.name, c.rest)).collect();
    Some(format!("Changes to Outputs: {}", items.join("; ")))
}

fn progress_line(p: &Progress) -> String {
    match p {
        Progress::Step { done, addr, id, dur, still } => {
            let mut s = format!("{} {addr} [id={id}] {dur}", done.word());
            if *still > 0 {
                s.push_str(&format!(" (still creating x{still})"));
            }
            s
        }
        Progress::Verbatim(s) => s.clone(),
    }
}

fn error_normal(block: &[String]) -> Vec<String> {
    block.iter().filter(|l| !l.trim().is_empty()).cloned().collect()
}

/// `error <file>:<line>: <title>: <message>`: the title, the location, and every other
/// non-excerpt line joined. The code excerpt (`   6:   input = ...`) is not a fact of
/// the error.
pub fn error_ultra(block: &[String]) -> String {
    let title = block[0].strip_prefix("Error: ").unwrap_or(&block[0]).to_string();
    let mut loc = None;
    let mut parts: Vec<String> = Vec::new();
    for line in &block[1..] {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(rest) = t.strip_prefix("on ") {
            if let Some((file, after)) = rest.split_once(" line ") {
                let num: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                loc = Some(format!("{file}:{num}"));
                continue;
            }
        }
        if t.starts_with(|c: char| c.is_ascii_digit()) && t.contains(": ") && line.starts_with("   ") {
            continue;
        }
        parts.push(t.trim_end().to_string());
    }
    let message = if parts.is_empty() { String::new() } else { format!(": {}", parts.join(" ")) };
    match loc {
        Some(l) => format!("error {l}: {title}{message}"),
        None => format!("error: {title}{message}"),
    }
}

/// The Normal and Ultra listings of a plan, apply or destroy run.
pub fn listing(lines: &[String]) -> Option<Listing> {
    let run = parse_run(lines)?;
    let mut normal: Vec<String> = run.refresh.clone();
    for b in &run.blocks {
        normal.push(block_line(b));
    }
    if let Some(f) = &run.footer {
        normal.push(f.clone());
    }
    if let Some(c) = changes_line(&run.changes) {
        normal.push(c);
    }
    if let Some(saved) = &run.saved {
        match &run.apply_cmd {
            Some(cmd) => normal.push(format!("Saved the plan to: {saved}; apply with: {cmd}")),
            None => normal.push(format!("Saved the plan to: {saved}")),
        }
    }
    for p in &run.progress {
        normal.push(progress_line(p));
    }
    if let Some(c) = &run.complete {
        normal.push(c.clone());
    }
    if !run.outputs.is_empty() {
        normal.push(format!("Outputs: {}", run.outputs.join("; ")));
    }
    if let Some(err) = &run.error {
        normal.extend(error_normal(err));
    }

    let ultra = if let Some(err) = &run.error {
        vec![error_ultra(err)]
    } else if let Some(c) = &run.complete {
        let mut line = c.replacen("! Resources: ", ": ", 1).trim_end_matches('.').to_string();
        if !run.outputs.is_empty() {
            line.push_str(&format!(" | outputs: {}", run.outputs.join("; ")));
        }
        vec![line]
    } else if run.footer.as_deref().is_some_and(|f| f.starts_with("No changes.")) && run.blocks.is_empty() {
        vec!["no changes".to_string()]
    } else {
        let mut groups: Vec<(Verb, Vec<&str>)> = Vec::new();
        for b in &run.blocks {
            match groups.iter_mut().find(|(v, _)| *v == b.verb) {
                Some((_, addrs)) => addrs.push(&b.addr),
                None => groups.push((b.verb, vec![&b.addr])),
            }
        }
        let mut line = match &run.footer {
            Some(f) => plan_counts(f),
            None => "no changes".to_string(),
        };
        for (verb, addrs) in &groups {
            let shown: Vec<&str> = addrs.iter().take(ADDRESS_CAP).copied().collect();
            let more = addrs.len().saturating_sub(ADDRESS_CAP);
            let tail = if more > 0 { format!(" ({})", more_marker(more)) } else { String::new() };
            line.push_str(&format!(" | {} {}{tail}", verb.word(), shown.join(", ")));
        }
        if !run.changes.is_empty() {
            let names: Vec<&str> = run.changes.iter().map(|c| c.name.as_str()).collect();
            line.push_str(&format!(" | outputs: {}", names.join(", ")));
        }
        vec![line]
    };

    let facts = facts_of(&run);
    Some(Listing { normal, ultra, facts })
}

/// The facts of a run: each block (verb, address, attributes), the footer, the output
/// changes, the apply steps, the outputs and a failure, in order.
fn facts_of(run: &Run) -> Vec<String> {
    let mut f = Vec::new();
    for l in &run.refresh {
        f.push(format!("refresh {l}"));
    }
    for b in &run.blocks {
        // Unchanged attributes are not printed in Normal, so they are not facts.
        let attrs: Vec<String> = b.attrs.iter().filter(|a| !matches!(a.kind, Kind::Same(_))).map(attr_fact).collect();
        let because = b.reason.as_ref().map(|r| format!(" because {r}")).unwrap_or_default();
        f.push(format!("{} {}{because} {}", verb_fact(b), b.addr, attrs.join(" ")));
    }
    if let Some(footer) = &run.footer {
        f.push(format!("footer {footer}"));
    }
    for c in &run.changes {
        f.push(format!("output-change {} {} {}", c.sign, c.name, c.rest));
    }
    if let Some(s) = &run.saved {
        f.push(format!("saved {s}"));
    }
    if let Some(c) = &run.apply_cmd {
        f.push(format!("apply {c}"));
    }
    for p in &run.progress {
        match p {
            Progress::Step { done, addr, id, dur, still } => f.push(format!("step {} {addr} {id} {dur} {still}", done.word())),
            Progress::Verbatim(s) => f.push(format!("verbatim {s}")),
        }
    }
    if let Some(c) = &run.complete {
        f.push(format!("complete {c}"));
    }
    for o in &run.outputs {
        f.push(format!("output {o}"));
    }
    if let Some(err) = &run.error {
        let text: Vec<&str> = err.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        f.push(format!("error {}", text.join(" ")));
    }
    f
}

fn verb_fact(b: &Block) -> &'static str {
    match (b.verb, b.requested) {
        (Verb::Replace, true) => "replace-requested",
        _ => b.verb.word(),
    }
}

fn attr_fact(a: &Attr) -> String {
    match &a.kind {
        Kind::Added(v) => format!("+{}={v}", a.key),
        Kind::Removed(v) => format!("-{}={v}", a.key),
        Kind::Changed { old, new } => format!("~{}={old}->{new}", a.key),
        Kind::Same(v) => format!("={}={v}", a.key),
    }
}

// ── the Normal layout read back: the same facts from the Normal text ─────────────────

/// Splits `s` at `sep` outside quotes and parentheses; the pieces are trimmed and the
/// empty ones dropped.
pub(super) fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut start) = (0i32, false, 0usize);
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' | '{' | '[' if !quoted => depth += 1,
            ')' | '}' | ']' if !quoted => depth -= 1,
            c if c == sep && !quoted && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// `create`, `update`, `replace` or `destroy` line of the Normal layout.
fn normal_block(word: &str, rest: &str) -> Option<Block> {
    let (addr, why, reason, body) = if word == "replace" {
        let (head, body) = rest.split_once("): ")?;
        let (addr, why) = head.split_once(" (")?;
        (addr, Some(why), None, body)
    } else {
        let (head, body) = rest.split_once(": ")?;
        let (addr, reason) = match head.split_once(" (because ") {
            Some((addr, reason)) => (addr, Some(reason.strip_suffix(')')?)),
            None => (head, None),
        };
        (addr, None, reason, body)
    };
    let verb = match word {
        "create" => Verb::Create,
        "update" => Verb::Update,
        "replace" => Verb::Replace,
        "destroy" => Verb::Destroy,
        _ => return None,
    };
    let requested = why == Some("as requested");
    let mut attrs = Vec::new();
    match verb {
        Verb::Create | Verb::Destroy => {
            for item in split_top(body, ' ') {
                let (key, value) = item.split_once('=')?;
                let kind = if verb == Verb::Create { Kind::Added(value.to_string()) } else { Kind::Removed(value.to_string()) };
                attrs.push(Attr { key: key.to_string(), kind });
            }
        }
        Verb::Update | Verb::Replace => {
            for item in split_top(body, ',') {
                if let Some((key, change)) = item.split_once(": ").filter(|(_, c)| c.contains(" -> ")) {
                    let (old, new) = change.split_once(" -> ")?;
                    let kind = if verb == Verb::Replace && new == "null" {
                        Kind::Removed(old.to_string())
                    } else {
                        Kind::Changed { old: old.to_string(), new: new.to_string() }
                    };
                    attrs.push(Attr { key: key.to_string(), kind });
                } else {
                    let (key, value) = item.split_once('=')?;
                    attrs.push(Attr { key: key.to_string(), kind: Kind::Added(value.to_string()) });
                }
            }
        }
    }
    Some(Block { addr: addr.to_string(), verb, requested, reason: reason.map(str::to_string), attrs })
}

/// `addr (local-exec)`: the name of a provisioner's line. A replacement's reason
/// (`addr (forces replacement: a, b)`) has spaces in its parentheses and is not one.
fn is_provisioner(addr: &str) -> bool {
    match addr.split_once(" (") {
        Some((name, paren)) => {
            !name.contains(' ') && paren.ends_with(')') && !paren[..paren.len() - 1].contains(' ')
        }
        None => false,
    }
}

/// `created addr [id=X] 12s (still creating x1)`, `updated ...`, `destroyed ...`.
fn normal_step(line: &str) -> Option<Progress> {
    let (done, rest) = [("created ", Done::Created), ("updated ", Done::Updated), ("destroyed ", Done::Destroyed)]
        .iter()
        .find_map(|(w, d)| line.strip_prefix(w).map(|r| (*d, r)))?;
    let (addr, tail) = rest.split_once(" [id=")?;
    let (id, after) = tail.split_once(']')?;
    let after = after.trim();
    let (dur, still_part) = match after.split_once(' ') {
        Some((d, r)) => (d, r),
        None => (after, ""),
    };
    let still = still_part
        .strip_prefix("(still creating x")
        .and_then(|n| n.strip_suffix(')'))
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    Some(Progress::Step { done, addr: addr.to_string(), id: id.to_string(), dur: dur.to_string(), still })
}

/// The Normal form of a plan, apply or destroy, read back into the same run as the raw.
fn parse_normal_run(lines: &[String]) -> Option<Run> {
    let mut run = Run::default();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if line.contains(": Refreshing state...") {
            run.refresh.push(line.to_string());
        } else if let Some((word, rest)) = ["create", "update", "replace", "destroy"]
            .iter()
            .find_map(|w| line.strip_prefix(&format!("{w} ")).map(|r| (*w, r)))
        {
            run.blocks.push(normal_block(word, rest)?);
        } else if line.starts_with("Plan: ") || line.starts_with("No changes.") {
            run.footer = Some(line.to_string());
        } else if let Some(items) = line.strip_prefix("Changes to Outputs: ") {
            for item in split_top(items, ';') {
                let sign = item.chars().next()?;
                let body = item[sign.len_utf8()..].trim_start();
                let (name, rest) = body.split_once(" = ")?;
                run.changes.push(Change { sign, name: name.to_string(), rest: rest.to_string() });
            }
        } else if let Some(text) = line.strip_prefix("Saved the plan to: ") {
            match text.split_once("; apply with: ") {
                Some((path, cmd)) => {
                    run.saved = Some(path.to_string());
                    run.apply_cmd = Some(cmd.to_string());
                }
                None => run.saved = Some(text.to_string()),
            }
        } else if line.starts_with("Apply complete!") || line.starts_with("Destroy complete!") {
            run.complete = Some(line.to_string());
        } else if let Some(items) = line.strip_prefix("Outputs: ") {
            run.outputs.extend(split_top(items, ';').into_iter().map(str::to_string));
        } else if line.starts_with("Error: ") {
            run.error = Some(lines[i..].iter().filter(|l| !l.trim().is_empty()).cloned().collect());
            break;
        } else if let Some(step) = normal_step(line) {
            run.progress.push(step);
        } else if line.split_once(": ").is_some_and(|(addr, _)| is_provisioner(addr)) {
            run.progress.push(Progress::Verbatim(line.to_string()));
        } else {
            return None;
        }
        i += 1;
    }
    let understood = !run.blocks.is_empty()
        || run.footer.is_some()
        || run.complete.is_some()
        || !run.progress.is_empty()
        || run.error.is_some();
    understood.then_some(run)
}

/// The facts of a plan, apply or destroy output in either form: the raw output, or its
/// Normal rendering. Both give the same facts when the rendering is lossless.
pub fn facts_any(lines: &[String]) -> Option<Vec<String>> {
    match parse_run(lines) {
        Some(run) => Some(facts_of(&run)),
        None => parse_normal_run(lines).map(|run| facts_of(&run)),
    }
}
