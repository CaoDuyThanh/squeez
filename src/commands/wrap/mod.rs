use crate::config::Config;
use crate::context;
use crate::filter;
use crate::{json_util, session};
use std::path::Path;
#[cfg(unix)]
use std::sync::atomic::Ordering;

mod extract;
mod shell;
mod spawn;

pub(crate) use shell::*;
pub(crate) use spawn::*;
pub use extract::*;



pub fn run(cmd_str: &str) -> i32 {
    #[cfg(unix)]
    setup_signals();
    #[cfg(windows)]
    super::wrap_win32::stop_std_handle_inheritance();
    let config = Config::load();

    if !config.enabled || config.is_bypassed(cmd_str) || is_streaming(cmd_str) {
        return passthrough(cmd_str);
    }

    if config.plan_mode_passthrough
        && std::env::var("SQUEEZ_PLAN_MODE").as_deref() == Ok("1")
    {
        return passthrough(cmd_str);
    }

    // ── Context engine pre-pass ────────────────────────────────────────
    let sessions_dir_pp = session::sessions_dir();
    let used_tokens = session::CurrentSession::load(&sessions_dir_pp)
        .map(|c| c.total_tokens)
        .unwrap_or(0);
    let (mut ctx, intensity, eff_cfg) =
        context::pre_pass(&config, &sessions_dir_pp, used_tokens);
    // The program whose output this is, as handler stats key it (#285).
    let handler_name = {
        let n = crate::filter::dispatch_name(cmd_str);
        if n.is_empty() { cmd_str.split_whitespace().next().unwrap_or("cmd").to_string() } else { n }
    };
    // Auto mode (T-245): this command's key draws its level from a learned
    // P(ultra). Any other mode is fixed by config, and context usage never
    // enters the choice. A command with no layout family is the "other" category
    // (T-427): no draw, Normal, cut to its learned shrink share (`shrink`).
    let (intensity, eff_cfg, auto_key, shrink) = if config.mode == crate::config::Mode::Auto {
        let chosen = crate::economy::auto_mode::begin_call(
            &sessions_dir_pp,
            cmd_str,
            &config,
            crate::economy::auto_mode::next_rand(),
        );
        let level = match chosen.mode {
            crate::config::Mode::Ultra => context::intensity::Intensity::Ultra,
            _ => context::intensity::Intensity::Normal,
        };
        let mut c = context::intensity::scale(&config, level);
        c.mode = chosen.mode;
        let shrink = chosen.other.then_some(chosen.p_ultra);
        (level, c, Some(chosen.key), shrink)
    } else {
        (intensity, eff_cfg, None, None)
    };
    let ultra = intensity == context::intensity::Intensity::Ultra;
    if ultra {
        ctx.note_intensity_ultra();
    }



    // ── Formatting environment (E3) ──────────────────────────────────────
    // Env vars only (LC_ALL, GIT_PAGER, NO_COLOR, FORCE_COLOR), applied through
    // Command::env(). The command string is never changed, in either mode: an
    // appended flag changes what the tool prints, so squeez wrap runs exactly
    // the command the agent asked for.
    let flag_force_tier = config.flag_force.as_str();
    let env_vars: &[(&str, &str)] = if flag_force_tier == "off" {
        &[]
    } else {
        crate::commands::flag_force::ENV_VARS
    };
    // Tell the command it is running for an agent (AI_AGENT convention),
    // unless something already did. Inherited by the child process.
    if flag_force_tier != "off" {
        if let Some(v) = crate::commands::flag_force::agent_signal(|k| std::env::var(k).ok()) {
            std::env::set_var("AI_AGENT", v);
        }
    }

    let timeout_secs = crate::config::resolve_wrap_timeout_secs(
        config.wrap_timeout_secs,
        std::env::var("SQUEEZ_WRAP_TIMEOUT_SECS").ok().as_deref(),
    );

    let (exit_code, combined) = match spawn_and_capture(cmd_str, env_vars, timeout_secs) {
        SpawnOutcome::Fatal(code) => return code,
        SpawnOutcome::Ok { exit_code, combined } => (exit_code, combined),
    };

    // Content-class calibrated estimate (R2); flat path via class_density=false. The output is
    // estimated with the input's class (T-429): a cut that drops prose comments can flip its own
    // class to Dense and count more tokens than the input it came from.
    let input_class = config.class_density.then(|| crate::tokens::classify(&combined));
    let input_tokens = if let Some(class) = input_class {
        crate::tokens::estimate_with_class(class, &combined, config.tokenizer_scale)
    } else {
        crate::tokens::estimate_scaled(&combined, config.tokenizer_scale)
    };
    let lines: Vec<String> = combined.lines().map(String::from).collect();
    let orig_line_count = lines.len();
    // A rewriter renders the command when one matches (docs/command-formats.md).
    // The rest goes through `filter::compress`: the generic lossless pass in
    // Normal, and in Ultra the remaining handler or the generic renderer. The
    // reporters, the summary envelope, the single-file view and the success
    // collapse are gone (T-271).
    // An "other" call starts from its Normal output, chain sections included (`filter::compress`
    // in Normal mode), and is cut to its share of the raw bytes (T-427).
    // `other_cut`: the shrink dropped something from the Normal output (a cut that changes nothing
    // is no loss, so it is not stashed).
    let mut other_cut = false;
    let compressed = match shrink {
        Some(share) => {
            let input = crate::strategies::normal::bytes(&lines);
            let base = filter::compress(cmd_str, lines.clone(), &eff_cfg);
            let shrunk = crate::rewrite::generic::shrink_lines(base.clone(), input, share);
            other_cut = shrunk != base;
            filter::guard(shrunk, &lines)
        }
        None => filter::compress(cmd_str, lines, &eff_cfg),
    };

    let output_str = compressed.join("\n");
    let output_tokens = if let Some(class) = input_class {
        crate::tokens::estimate_with_class(class, &output_str, config.tokenizer_scale)
    } else {
        crate::tokens::estimate_scaled(&output_str, config.tokenizer_scale)
    };

    // ── Net-win gate (R4) ──────────────────────────────────────────────
    // The `# squeez` header itself costs ~15-25 tokens. When the call saved
    // less than `net_win_min_tokens` — whether compression ran and barely
    // helped, or didn't apply at all (a -0% no-op is a save of zero by
    // definition) — the call is a net loss: emit the original output and
    // suppress the header line instead. Advisories (compact, burst, cache-idle,
    // cache-ratio) are recorded, never printed, so they do not change this call.
    // Degenerate compression: a handler/filter stripped the output to nothing
    // (e.g. output that was entirely progress/spinner/timestamp lines) while the
    // command DID produce content. Emitting the empty result would drop that
    // content outright and the header would claim a false -100%. Treat it as a
    // non-win passthrough so the verbatim original is emitted and the misleading
    // header is suppressed. Redundancy/success-collapse always leave a non-empty
    // marker, so they never land here.
    let degenerate_empty = output_str.trim().is_empty() && !combined.trim().is_empty();

    // ── Preservation guard (runtime) ────────────────────────────────────
    // `economy::preservation` scores how many navigation anchors (file
    // paths, `file:line` refs, error markers, test verdicts) survived
    // compression. It used to run only in `benchmark`, which meant the
    // guard we describe publicly did not exist in production. A
    // high-reduction call that dropped most anchors is the regime where the
    // model re-investigates — so instead of weakening the compression, we
    // guarantee the original stays one `squeez_retrieve` away and say so in
    // the header. Gated on reduction >= 90% to keep the anchor scan off the
    // common path.
    // Lossy = the compressed output dropped or rewrote content beyond the
    // lossless steps. Only lossy output is stashed (see `should_stash`).
    // Normal output is lossless by construction, so it is never stashed.
    // A shrunk "other" output is lossy too: its dropped runs are one marker away (T-427).
    let lossy = if shrink.is_some() {
        other_cut
    } else {
        ultra && is_lossy_output(&combined, &output_str, eff_cfg.dedup_min)
    };
    let stash_eligible = should_stash(
        lossy,
        config.retrieve_enabled,
        combined.trim().is_empty(),
    );
    // The header is compression-attributable overhead: it exists only because
    // compression ran, so its cost belongs inside the win/loss decision. It is
    // costed with the key's shape when the call will be stashed. The key is
    // unknown until the stash succeeds, so this is an estimate.
    let header_cost = crate::tokens::estimate(&format_header(
        &handler_name,
        input_tokens,
        output_tokens,
        orig_line_count,
        stash_eligible.then_some("0000000000000000"),
    ));

    // A lossy output with retrieval switched off would ship with no key, so it
    // ships as the original instead (nothing is lost, nothing is pointed at).
    let net_win_gate = degenerate_empty
        || (lossy && !config.retrieve_enabled)
        || is_net_loss(
            input_tokens,
            output_tokens,
            header_cost,
            config.net_win_min_tokens,
        );

    // ── Reversible compression: stash the original so the model can recover it ──
    // When a large output was meaningfully compressed, save the verbatim
    // original to a content-addressed blob and surface a retrieve marker. This
    // is the safety net that lets compression be aggressive: the dropped lines
    // are one `squeez_retrieve` away instead of gone. Success collapse always
    // stashes regardless of line count -- a collapsed `ok git push (...)` on
    // a 6-line output still needs a recovery path, the usual size gates exist
    // to bound the (very different) compression-worth-it decision.
    let (retrieve_key, stash_refused) = if stash_eligible && !net_win_gate {
        context::retrieve::prune(config.retrieve_ttl_days.saturating_mul(86_400));
        match context::retrieve::store_guarded(&combined) {
            Ok(id) => {
                context::retrieve::record_origin(&id, &handler_name);
                // Auto mode: an Ultra stash opens a pending outcome for its key.
                if let (Some(key), true) = (&auto_key, ultra || other_cut) {
                    crate::economy::auto_mode::record_stash_in(&sessions_dir_pp, key, &id);
                }
                (Some(id), None)
            }
            Err(reason) => (None, Some(reason)),
        }
    } else {
        (None, None)
    };
    // No stash means no recovery path, so compressing would silently destroy
    // the dropped lines — the sensitive-content guard refused to persist a
    // credential-shaped output, or the write failed. Fail open: ship the
    // verbatim original, as a gated passthrough does, and say why (#226).
    let net_win_gate = net_win_gate || stash_refused.is_some();

    // Session accounting records what is actually emitted — zero savings on
    // a gated passthrough, and the marker counts against the win when it
    // ships.
    // Compressed output shipped: the text changed and the gate let it through.
    // Anything else (gated, refused, degenerate, or unchanged) ships the raw
    // command output and carries no squeez header.
    let shipped_compressed = !net_win_gate && output_str.trim_end() != combined.trim_end();
    // The header is part of what the model reads, so it counts against the
    // win whenever it ships.
    let emitted_tokens = if shipped_compressed {
        output_tokens.saturating_add(header_cost)
    } else {
        input_tokens
    };


    // A command that references a conventionally-sensitive path (.env,
    // ~/.ssh/id_rsa, .netrc, ...). Warn-only; recorded as an advisory.
    let sensitive_path_warning = context::sensitive::path_denylist_match(cmd_str).map(|pat| {
        format!("cmd references a sensitive-looking path (\"{pat}\") — verify no secrets before sharing this output")
    });

    // ── Artifact capture + session tracking ───────────────────────────────
    let files      = extract_file_paths(&combined);
    let errors     = extract_errors(&combined);
    let git_events = extract_git_events(cmd_str, &combined);
    let test_sum   = extract_test_summary(&combined);

    let pressure_warning = record_bash_event(
        &sessions_dir_pp,
        BashEvent {
            cmd: cmd_str,
            in_tk: input_tokens,
            out_tk: emitted_tokens,
            files: &files,
            errors: &errors,
            git: &git_events,
            test_summary: &test_sum,
            config: &config,
            real_ctx_tokens: ctx.real_ctx_tokens,
        },
    );

    // The header names the program that produced the output, not the first word:
    // `S=/x && cargo test` is `cargo`, not `S=/x`.
    let cmd_name = handler_name.as_str();

    // ── Overhead accounting (E1) ────────────────────────────────────────────
    // Every squeez-authored line the model has to read (header, warnings,
    // nudges, retrieve marker) costs tokens independent of any compression
    // win. Collected here so `squeez_session_efficiency` can report the
    // honest net_saved = tokens_saved - overhead_tokens.
    let mut overhead_lines: Vec<String> = Vec::new();

    // The header is printed exactly when compressed output ships. A gated,
    // degenerate, refused, unchanged or passthrough call prints nothing, so its
    // output is the raw command output byte-for-byte.
    if shipped_compressed {
        let header = format_header(
            cmd_name,
            input_tokens,
            output_tokens,
            orig_line_count,
            retrieve_key.as_deref(),
        );
        println!("{}", header);
        overhead_lines.push(header);
    }
    // Advisories are not tool output. The marker allowlist (protocol.rs) is the
    // only squeez text a call may emit, so nothing below prints. Each advisory
    // is recorded for the statusline, `squeez status` and `squeez doctor`.
    let now = session::unix_now();
    let mut advisories_out: Vec<(&str, String)> = Vec::new();
    if let Some(w) = pressure_warning.clone() {
        advisories_out.push(("context_pressure", w));
    }
    advisories_out.extend(crate::economy::advisories::economy(&ctx, &config));
    if config.cache_idle_warn_secs > 0 && ctx.last_activity_ts > 0 {
        let idle = now.saturating_sub(ctx.last_activity_ts);
        if let Some(w) = crate::economy::advisories::cache_idle_text(idle, config.cache_idle_warn_secs) {
            advisories_out.push(("cache_idle", w));
        }
    }
    // Cache-read:I/O ratio (G1). Once per session, via the cross-process claim.
    if ctx.real_cache_read_tokens > 10_000 && !ctx.nudged_keys.iter().any(|k| k == "cache_ratio_warn") {
        let io = ctx.real_ctx_tokens.saturating_sub(ctx.real_cache_read_tokens).max(1);
        if let Some(w) = crate::economy::advisories::cache_ratio_text(ctx.real_cache_read_tokens, io) {
            if session::claim_nudge(&sessions_dir_pp, "cache_ratio_warn") {
                ctx.nudged_keys.push("cache_ratio_warn".to_string());
                advisories_out.push(("cache_ratio", w));
            }
        }
    }
    // Warnings observers queued (quota, call rate, sub-agent totals, canary, …).
    for w in ctx.drain_warnings() {
        let kind = crate::economy::advisories::classify(&w);
        advisories_out.push((kind, w));
    }
    if let Some(w) = sensitive_path_warning {
        advisories_out.push(("sensitive_path", w));
    }
    if let Some(reason) = &stash_refused {
        advisories_out.push((
            "stash_refused",
            format!("original not stashed ({reason}) — shown uncompressed so nothing is lost"),
        ));
    }
    for (kind, text) in &advisories_out {
        crate::economy::advisories::record(&sessions_dir_pp, kind, text, now);
    }
    if net_win_gate {
        // Gated passthrough: the header would cost more than compression
        // saved, so the model gets the verbatim original.
        if !combined.is_empty() {
            print!("{}", combined);
            if !combined.ends_with('\n') {
                println!();
            }
        }
    } else if !output_str.is_empty() {
        println!("{}", output_str);
    }

    // ── Context engine post-pass ───────────────────────────────────────
    // Call log for `squeez_recent_calls`: every call is logged, so the log says
    // what ran, not what was deduped (T-263).
    let call_n = ctx.next_call_n();
    ctx.record_call(cmd_str, crate::context::hash::fnv1a_64(output_str.as_bytes()), output_str.len(), call_n);
    let access = detect_file_access(cmd_str);
    for f in &files {
        ctx.note_file(f, access.clone());
    }
    ctx.note_errors(&errors);
    ctx.note_git(&git_events);
    ctx.note_tool_tokens("Bash", input_tokens as u64);
    // Token economy: record burn rate (what was actually emitted)
    ctx.note_burn(emitted_tokens as u64);

    // ── Auto-curation nudges (item 1) ──────────────────────────────
    // The nudge text is advisory, not tool output: recorded, not printed.
    let nudges = crate::economy::nudge::evaluate(
        &mut ctx, cmd_str, &files, access, &errors, &config,
    );
    for n in &nudges {
        crate::economy::advisories::record(&sessions_dir_pp, "nudge", n, now);
    }
    // Quota/plan-limit escalation (CF-3) for bash output (curl 429s etc.).
    // Queued warnings print on the next wrap call.
    crate::economy::nudge::note_quota_errors(&mut ctx, "Bash", &combined, &config);

    // Loaded before the command ran: must not undo a session that started
    // while it was running.
    ctx.save_unless_superseded(&sessions_dir_pp);
    // ── Continuous handler calibration (item 2) ────────────────────────
    // Keyed by the program that produced the output, not the first word: a
    // table of `cd`, `export` and `VAR=1` entries says nothing about handlers
    // and fills up fast (#285).
    if config.handler_stats_enabled {
        let mut stats = crate::economy::handler_stats::HandlerStats::load(&sessions_dir_pp);
        stats.record(&handler_name, input_tokens as u64, emitted_tokens as u64);
        stats.save(&sessions_dir_pp);
    }

    // ── Overhead accounting (E1) ─────────────────────────────────────────
    // Tally what this call actually cost the model to read in squeez-authored
    // lines, independent of the compression accounting above.
    if !overhead_lines.is_empty() {
        let overhead_est = crate::tokens::estimate(&overhead_lines.join("\n")) as u64;
        if overhead_est > 0 {
            if let Some(mut current) = session::CurrentSession::load(&sessions_dir_pp) {
                current.overhead_tokens = current.overhead_tokens.saturating_add(overhead_est);
                current.save(&sessions_dir_pp);
            }
        }
    }

    exit_code
}

/// Did this call save less than it cost?
///
/// `marker_cost` is the retrieve marker's size when the call is eligible to
/// ship one, and 0 otherwise. Counting it here is the point: the marker only
/// exists because compression ran, so a call whose saving is smaller than
/// its own marker is a net loss no matter what the reduction percentage
/// says. `min_tokens == 0` disables the gate entirely.
///
/// The case this used to decide was success collapse (removed in T-271),
/// which stashed regardless of size: a 6-line `git commit` collapsing to one
/// line saved far less than the ~40-token marker announcing the stash.
pub(crate) fn is_net_loss(
    input_tokens: usize,
    output_tokens: usize,
    marker_cost: usize,
    min_tokens: usize,
) -> bool {
    min_tokens > 0
        && input_tokens
            .saturating_sub(output_tokens)
            .saturating_sub(marker_cost)
            < min_tokens
}

/// The one-line `# squeez` header. `input` is the raw token estimate, `output`
/// what the compressed text costs. A key is present iff the original was
/// stashed; the key is the only retrieval pointer a call emits.
///
/// Shared by the emitted header and by the pre-gate cost estimate, so the two
/// cannot drift apart.
pub(crate) fn format_header(
    cmd: &str,
    input: usize,
    output: usize,
    lines: usize,
    key: Option<&str>,
) -> String {
    let base = format!("# squeez [{cmd}] {input}→{output} tok ({lines} lines)");
    match key {
        Some(k) => format!("{base} | squeez_retrieve key=\"{k}\""),
        None => base,
    }
}

/// Whether a call's compressed output is stashed. Lossy output must be
/// recoverable, so it is always stashed while retrieval is on. Lossless output
/// (and anything blank) is never stashed.
pub(crate) fn should_stash(lossy: bool, retrieve_enabled: bool, combined_blank: bool) -> bool {
    lossy && retrieve_enabled && !combined_blank
}

/// Whether `output` (the joined compressed text) dropped or rewrote content
/// beyond the lossless steps. Those steps are ANSI/progress stripping and
/// repeat collapse, so the output is lossless iff it equals that pass over
/// `combined` (the raw command output). Any other transform (truncation,
/// grouping, summarising, log templates, success collapse) is lossy.
pub(crate) fn is_lossy_output(combined: &str, output: &str, dedup_min: usize) -> bool {
    let lines: Vec<String> = combined.lines().map(String::from).collect();
    let lossless = crate::strategies::dedup::apply(
        crate::strategies::smart_filter::apply(lines),
        dedup_min,
    );
    lossless.join("\n") != output
}

fn passthrough(cmd: &str) -> i32 {
    let mut last_err = None;
    for (program, flag) in shell_candidates() {
        let (mut command, _script) = shell_command(&program, flag, cmd);
        match command.status() {
            Ok(status) => return status.code().unwrap_or(1),
            Err(e) => last_err = Some(format!("{program}: {e}")),
        }
    }
    eprintln!(
        "squeez: {}",
        last_err.unwrap_or_else(|| "no usable shell".to_string())
    );
    std::process::exit(1);
}

fn is_streaming(cmd: &str) -> bool {
    let name = cmd.split_whitespace().next().unwrap_or("");
    let follow_cmds = ["tail", "docker", "kubectl"];
    follow_cmds.iter().any(|c| name.contains(c))
        && cmd.split_whitespace().any(|a| a == "-f" || a == "--follow")
}

/// Infer the file access type from the shell command name.
/// Defaults to `Read` when ambiguous (most bash-extracted file paths are reads).
fn detect_file_access(cmd: &str) -> crate::context::cache::FileAccess {
    use crate::context::cache::FileAccess;
    let first = cmd.split_whitespace().next().unwrap_or("");
    let name = first.rsplit('/').next().unwrap_or(first);
    match name {
        "rm" | "unlink" | "rmdir" => FileAccess::Deleted,
        "tee" => FileAccess::Write,
        "cat" | "head" | "tail" | "less" | "more" | "bat" => FileAccess::Read,
        _ => {
            // Redirection operators in the full command → write.
            if cmd.contains(" > ") || cmd.contains(" >> ") {
                FileAccess::Write
            } else {
                FileAccess::Read
            }
        }
    }
}

#[cfg(unix)]
fn setup_signals() {
    unsafe {
        libc::signal(libc::SIGTERM, forward_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, forward_signal as *const () as libc::sighandler_t);
    }
}

#[cfg(unix)]
extern "C" fn forward_signal(sig: libc::c_int) {
    let pid = CHILD_PID.load(Ordering::SeqCst);
    if pid > 0 {
        unsafe {
            libc::kill(-pid, sig);
        }
    }
}


/// One bash call's accounting, as `record_bash_event` takes it. Borrowed: the
/// caller keeps the strings it already has.
pub(crate) struct BashEvent<'a> {
    pub cmd: &'a str,
    pub in_tk: usize,
    pub out_tk: usize,
    pub files: &'a [String],
    pub errors: &'a [String],
    pub git: &'a [String],
    pub test_summary: &'a str,
    pub config: &'a Config,
    pub real_ctx_tokens: u64,
}

/// Adds one bash call to the session ledger (`current.json` + the JSONL log)
/// and returns a context-pressure warning when one is due. Shared with
/// `squeez track-filter`, which logs output a host compressed via `squeez filter`.
pub(crate) fn record_bash_event(dir: &Path, event: BashEvent<'_>) -> Option<String> {
    let BashEvent {
        cmd,
        in_tk,
        out_tk,
        files,
        errors,
        git,
        test_summary,
        config,
        real_ctx_tokens,
    } = event;
    let mut current = session::CurrentSession::load(dir)?;

    current.total_tokens += out_tk as u64;
    if in_tk > out_tk {
        current.tokens_saved += (in_tk - out_tk) as u64;
    }

    let event = format!(
        "{{\"type\":\"bash\",\"cmd\":\"{}\",\"in_tk\":{},\"out_tk\":{},\
\"files\":{},\"errors\":{},\"git\":{},\"test_summary\":\"{}\",\"ts\":{}}}",
        json_util::escape_str(cmd),
        in_tk, out_tk,
        json_util::str_array(files),
        json_util::str_array(errors),
        json_util::str_array(git),
        json_util::escape_str(test_summary),
        session::unix_now(),
    );
    session::append_event(dir, &current.session_file, &event);

    // Real measured context (CF-1) is authoritative over squeez's own byte
    // counters: total_tokens is a cumulative monotonic sum of all tool I/O, not
    // context occupancy, so on a long session it balloons past the true context
    // and would falsely trip the critical warning. Use the measured value when
    // present. Budget keys off the real window detected from the transcript
    // model id, honoring `context_window_tokens` config first (CF-2).
    let ctx = crate::context::cache::SessionContext::load(dir);
    let effective_used = if real_ctx_tokens > 0 {
        real_ctx_tokens
    } else {
        current.total_tokens
    };
    let budget = crate::context::intensity::budget_for(config, ctx.real_ctx_window);
    let pct = effective_used * 100 / budget.max(1);

    let warning = if !current.state_warned {
        // Tier-2: State-First Pattern suggestion at critical pressure.
        let critical = if pct >= 90 {
            true
        } else {
            crate::economy::burn_rate::calls_remaining(&ctx, config)
                .map(|r| r <= config.state_warn_calls)
                .unwrap_or(false)
        };
        if critical {
            current.state_warned = true;
            if crate::context::intensity::window_is_assumed(config, ctx.real_ctx_window) {
                // The host never proved this session's real window, so `pct` may
                // be off by 5x (200K assumed vs. an actual 1M model — issue
                // #199). Telling the user to /clear on that unproven number risks
                // discarding a session with 800K of real headroom left, so this
                // stays informational instead of an imperative "critical" alarm.
                Some(format!(
                    "ℹ️  squeez: {}% of an assumed 200K window ({}K tokens) — the \
                     host doesn't report the real context window, so this may be a \
                     false alarm on a larger-context model.{}",
                    pct.min(100),
                    effective_used / 1000,
                    crate::context::intensity::ASSUMED_WINDOW_NOTE,
                ))
            } else {
                Some(format!(
                    "🚨 squeez: context critical ({}%) — save state before clearing:\n\
                     \n\
                     Write `.claude/session_state.md` with:\n\
                     ## Current Objective\n\
                     <what you're solving now>\n\
                     ## Files Read\n\
                     <paths + what was learned>\n\
                     ## Decisions Taken\n\
                     <why approach X not Y>\n\
                     ## Next Steps\n\
                     <immediate plan>\n\
                     \n\
                     Then run `/clear` to reset context (or `/compact [describe focus area]` for a focused summary).",
                    pct.min(100),
                ))
            }
        } else {
            None
        }
    } else {
        None
    };

    current.save(dir);
    warning
}

#[cfg(test)]
mod tests {
    use super::{
        is_cmd_shell, is_net_loss, is_rooted, is_wsl_launcher, pick_program,
        needs_script_file, format_header, is_lossy_output, should_stash, shell_choice, ScriptFile, MSYS_ARG_SAFE_LEN,
    };
    use std::path::{Path, PathBuf};

    /// Nothing is on PATH — the bare-Windows case.
    fn nothing(_: &str) -> Option<String> {
        None
    }
    /// git-bash is installed, which is the normal state on any machine running
    /// one of these agent CLIs on Windows.
    fn has_bash(p: &str) -> Option<String> {
        (p == "bash").then(|| "C:/Program Files/Git/bin/bash.exe".to_string())
    }

    /// T-318: the agent writes bash, so on Unix bash runs the command when it is
    /// on PATH. Before, every Unix run went to `sh` (dash), which rejects
    /// bash-only syntax.
    #[test]
    fn unix_prefers_bash_when_it_is_on_path() {
        let unix_bash = |p: &str| (p == "bash").then(|| "/usr/bin/bash".to_string());
        assert_eq!(shell_choice(None, false, unix_bash), ("/usr/bin/bash".to_string(), "-c"));
    }

    #[test]
    fn unix_falls_back_to_sh_when_bash_is_missing() {
        assert_eq!(shell_choice(None, false, nothing), ("sh".to_string(), "-c"));
    }

    #[test]
    fn unix_override_wins_over_bash_on_path() {
        assert_eq!(shell_choice(Some("zsh".into()), false, has_bash).0, "zsh");
        assert_eq!(shell_choice(Some("/bin/dash".into()), false, has_bash), ("/bin/dash".to_string(), "-c"));
    }

    /// #208: cmd.exe re-executed commands the agent had written for bash, so
    /// quotes, `$(…)`, backticks, `$HOME` and `;` all came out wrong — silently.
    #[test]
    fn windows_prefers_bash_when_it_is_on_path() {
        assert_eq!(
            shell_choice(None, true, has_bash),
            ("C:/Program Files/Git/bin/bash.exe".to_string(), "-c")
        );
    }

    /// The resolved ABSOLUTE path must come back, not the bare name: the shell
    /// that gets spawned has to be the same file the probe approved.
    #[test]
    fn windows_returns_the_resolved_path_not_the_bare_name() {
        let (program, _) = shell_choice(None, true, has_bash);
        assert!(program.ends_with("bash.exe"), "{program}");
        assert!(program.contains('/'), "must be a path, not a bare name: {program}");
    }

    #[test]
    fn windows_falls_back_to_cmd_without_a_posix_shell() {
        assert_eq!(shell_choice(None, true, nothing), ("cmd".to_string(), "/C"));
    }

    #[test]
    fn windows_accepts_sh_when_bash_is_absent() {
        assert_eq!(
            shell_choice(None, true, |p| (p == "sh").then(|| "C:/msys64/usr/bin/sh.exe".into())),
            ("C:/msys64/usr/bin/sh.exe".to_string(), "-c")
        );
    }

    // ── PATH resolution ──────────────────────────────────────────────────

    /// `%SystemRoot%\System32\bash.exe` is the WSL launcher, which runs the
    /// command inside a Linux distro where the host's drive paths and toolchain
    /// do not exist — silently wrong output, i.e. the exact class #208 is about.
    /// It also normally precedes git-bash on PATH.
    #[test]
    fn wsl_launcher_is_recognised() {
        assert!(is_wsl_launcher(r"C:\Windows\System32\bash.exe"));
        assert!(is_wsl_launcher("C:/Windows/System32/bash.exe"));
        assert!(is_wsl_launcher(r"C:\WINDOWS\SYSNATIVE\BASH.EXE"));
        assert!(!is_wsl_launcher(r"C:\Program Files\Git\bin\bash.exe"));
        assert!(!is_wsl_launcher("C:/msys64/usr/bin/bash.exe"));
    }

    /// `%LOCALAPPDATA%\Microsoft\WindowsApps\bash.exe` is the App Execution
    /// Alias stub the WSL Windows feature installs — same failure mode as the
    /// System32 launcher, different path, and it also normally precedes
    /// git-bash on PATH (issue #214).
    #[test]
    fn wsl_app_execution_alias_stub_is_recognised() {
        assert!(is_wsl_launcher(
            r"C:\Users\dev\AppData\Local\Microsoft\WindowsApps\bash.exe"
        ));
        assert!(is_wsl_launcher(
            "C:/Users/dev/AppData/Local/Microsoft/WindowsApps/bash.exe"
        ));
        assert!(is_wsl_launcher(
            r"C:\USERS\DEV\APPDATA\LOCAL\MICROSOFT\WINDOWSAPPS\BASH.EXE"
        ));
        assert!(!is_wsl_launcher(r"C:\Program Files\Git\bin\bash.exe"));
    }

    #[test]
    fn path_scan_skips_the_wsl_launcher_and_takes_git_bash() {
        let dirs = [
            PathBuf::from("C:/Windows/System32"),
            PathBuf::from("C:/Program Files/Git/bin"),
        ];
        let found = pick_program(dirs.into_iter(), "bash.exe", |_| true);
        assert_eq!(found, Some("C:/Program Files/Git/bin/bash.exe".to_string()));
    }

    #[test]
    fn path_scan_skips_the_windows_apps_alias_and_takes_git_bash() {
        let dirs = [
            PathBuf::from(r"C:\Users\dev\AppData\Local\Microsoft\WindowsApps"),
            PathBuf::from("C:/Program Files/Git/bin"),
        ];
        let found = pick_program(dirs.into_iter(), "bash.exe", |_| true);
        assert_eq!(found, Some("C:/Program Files/Git/bin/bash.exe".to_string()));
    }

    /// A trailing `;` in PATH yields an EMPTY entry, and joining onto it gives
    /// a RELATIVE path — which would probe the agent's current repo for a file
    /// named `bash.exe` and then run it as the shell for every command.
    #[test]
    fn path_scan_ignores_relative_entries() {
        let dirs = [PathBuf::from(""), PathBuf::from("relative/bin")];
        assert_eq!(pick_program(dirs.into_iter(), "bash.exe", |_| true), None);
    }

    /// Anchoring must be judged by the Windows rules even when the check runs
    /// on Unix, which is why `Path::is_absolute` cannot be used.
    #[test]
    fn rooted_covers_both_platforms_regardless_of_host() {
        assert!(is_rooted("/usr/bin"));
        assert!(is_rooted(r"C:\Windows\System32"));
        assert!(is_rooted("C:/Program Files/Git/bin"));
        assert!(is_rooted(r"\\server\share\bin"));
        assert!(!is_rooted(""));
        assert!(!is_rooted("relative/bin"));
        assert!(!is_rooted("bin"));
    }

    #[test]
    fn path_scan_returns_none_when_nothing_matches() {
        let dirs = [PathBuf::from("C:/nowhere")];
        assert_eq!(pick_program(dirs.into_iter(), "bash.exe", |_: &Path| false), None);
    }

    #[test]
    fn squeez_shell_overrides_every_platform() {
        assert_eq!(
            shell_choice(Some("zsh".into()), false, nothing),
            ("zsh".to_string(), "-c")
        );
        assert_eq!(
            shell_choice(Some("C:/Program Files/Git/bin/bash.exe".into()), true, nothing),
            ("C:/Program Files/Git/bin/bash.exe".to_string(), "-c")
        );
    }

    /// An override back to cmd must come with cmd's flag, not `-c`.
    #[test]
    fn squeez_shell_pointing_at_cmd_gets_the_cmd_flag() {
        assert_eq!(
            shell_choice(Some("cmd".into()), true, has_bash),
            ("cmd".to_string(), "/C")
        );
        assert_eq!(
            shell_choice(Some(r"C:\Windows\System32\cmd.exe".into()), true, has_bash).1,
            "/C"
        );
    }

    /// An unset variable reaches us as `Some("")` in some shells; treat blank
    /// as "not set" rather than trying to exec an empty program name.
    #[test]
    fn a_blank_override_is_ignored() {
        assert_eq!(
            shell_choice(Some("   ".into()), true, has_bash).0,
            "C:/Program Files/Git/bin/bash.exe"
        );
        assert_eq!(shell_choice(Some("".into()), false, nothing), ("sh".to_string(), "-c"));
    }

    #[test]
    fn only_cmd_is_a_cmd_shell() {
        assert!(is_cmd_shell("cmd"));
        assert!(is_cmd_shell("CMD.EXE"));
        assert!(is_cmd_shell(r"C:\Windows\System32\cmd.exe"));
        assert!(!is_cmd_shell("bash"));
        assert!(!is_cmd_shell("/bin/sh"));
        assert!(!is_cmd_shell("C:/Program Files/Git/bin/bash.exe"));
    }

    // ── Script-file staging (issue #262) ────────────────────────────────────

    const GIT_BASH: &str = "C:/Program Files/Git/bin/bash.exe";

    #[test]
    fn long_or_backslashed_commands_are_staged_for_a_windows_posix_shell() {
        let long = "x".repeat(MSYS_ARG_SAFE_LEN + 1);
        assert!(needs_script_file(&long, true, GIT_BASH));
        assert!(needs_script_file(r"ls C:\\Users", true, GIT_BASH));
        assert!(needs_script_file(r"echo a\b", true, r"C:\Git\usr\bin\sh.exe"));
        assert!(needs_script_file(r"echo a\b", true, "bash"));
    }

    #[test]
    fn ordinary_commands_keep_the_dash_c_argument() {
        assert!(!needs_script_file("git status", true, GIT_BASH));
        assert!(!needs_script_file(&"x".repeat(MSYS_ARG_SAFE_LEN), true, GIT_BASH));
    }

    #[test]
    fn staging_is_limited_to_windows_and_to_shells_that_run_script_files() {
        let long = "x".repeat(MSYS_ARG_SAFE_LEN + 1);
        // Unix argv is lossless.
        assert!(!needs_script_file(&long, false, "sh"));
        assert!(!needs_script_file(r"echo a\b", false, "sh"));
        // cmd and a SQUEEZ_SHELL such as pwsh do not take a .sh file.
        assert!(!needs_script_file(r"dir C:\Users", true, "cmd"));
        assert!(!needs_script_file(r"dir C:\Users", true, r"C:\Program Files\PowerShell\7\pwsh.exe"));
    }

    #[test]
    fn staged_script_holds_the_command_and_is_removed_afterwards() {
        let cmd = r"printf '%s\n' 'a\\\\b'";
        let script = ScriptFile::stage(cmd).unwrap();
        let path = script.0.clone();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), cmd);
        drop(script);
        assert!(!path.exists());
    }


    /// What the marker actually costs, measured the same way the gate does.
    fn marker_cost() -> usize {
        crate::tokens::estimate(&format_header("git", 500, 100, 60, Some("0000000000000000")))
    }

    #[test]
    fn header_is_one_line_and_carries_the_key_only_when_stashed() {
        assert_eq!(
            format_header("git", 11228, 227, 1007, Some("cf575c8784869941")),
            "# squeez [git] 11228→227 tok (1007 lines) | squeez_retrieve key=\"cf575c8784869941\""
        );
        assert_eq!(
            format_header("git", 500, 300, 120, None),
            "# squeez [git] 500→300 tok (120 lines)"
        );
        assert!(!format_header("git", 1, 1, 1, None).contains('\n'));
    }

    #[test]
    fn only_lossy_output_is_stashed_and_only_while_retrieval_is_on() {
        // A 5-line Ultra-compressed output is lossy: stashed and keyed.
        assert!(should_stash(true, true, false));
        // Lossless output (Normal) is never stashed.
        assert!(!should_stash(false, true, false));
        // Retrieval off: nothing is stashed (the gate ships the original instead).
        assert!(!should_stash(true, false, false));
        // Blank output is never stashed.
        assert!(!should_stash(true, true, true));
    }

    #[test]
    fn noise_strip_and_repeat_collapse_are_lossless_other_transforms_are_not() {
        let raw = "\x1b[32mok\x1b[0m line\nsame\nsame\nsame\nsame\nsame\nlast";
        let lossless = crate::strategies::dedup::apply(
            crate::strategies::smart_filter::apply(raw.lines().map(String::from).collect()),
            2,
        )
        .join("\n");
        assert!(!is_lossy_output(raw, &lossless, 2), "noise strip + dedup must stay lossless");
        // Dropping a line the command printed is a lossy transform.
        assert!(is_lossy_output(raw, "ok line", 2));
    }

    #[test]
    fn the_marker_is_expensive_enough_to_matter() {
        // If this ever drops near zero the gate below stops meaning anything.
        assert!(marker_cost() >= 20, "marker cost collapsed to {}", marker_cost());
    }

    #[test]
    fn a_saving_smaller_than_the_marker_is_a_net_loss() {
        let cost = marker_cost();
        // Saves 30 tokens, then spends `cost` announcing it.
        let (input, output) = (100, 70);
        assert!(
            is_net_loss(input, output, cost, 24),
            "30 saved minus a {cost}-token marker must not count as a win"
        );
        // The identical saving with no marker to ship is a genuine win.
        assert!(!is_net_loss(input, output, 0, 24));
    }

    #[test]
    fn a_saving_that_clears_both_marker_and_threshold_passes() {
        assert!(!is_net_loss(1000, 100, marker_cost(), 24));
    }

    #[test]
    fn zero_threshold_disables_the_gate() {
        assert!(!is_net_loss(100, 99, marker_cost(), 0));
    }

    #[test]
    fn saturating_arithmetic_survives_an_inflating_call() {
        // Compression that made the output BIGGER must gate, not underflow.
        assert!(is_net_loss(10, 500, 0, 24));
    }
}
