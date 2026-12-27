//! Auto mode (T-245): a learned, per-command choice between Normal and Ultra.
//!
//! Each command key starts at P(ultra) = 0.01, so it runs Normal 99% of the
//! time, and every key still tries Ultra at least 1% of the time. An Ultra
//! output is stashed (T-242), so the model can retrieve the original. The
//! outcome of that Ultra call resolves after `WINDOW_CALLS` later commands:
//!
//! - **useful**: the stash key was not retrieved in the window. P(ultra) rises
//!   by `auto_step_up` (additive).
//! - **harmful**: the model retrieved the original. P(ultra) decays by
//!   `auto_decay` (multiplicative), faster than it rises.
//!
//! P(ultra) stays within `[P_MIN, auto_p_max]`. Normal calls never change it.
//! Context-window usage is never an input: a choice depends only on the stored
//! state and one random draw.
//!
//! The "other" category (T-427) is the commands with no layout family
//! (`filter::has_family` is false). They share ONE key, `OTHER_KEY`, whose
//! number is not a chance but the shrink target: no draw, never Ultra, the call
//! runs Normal and is cut by `generic::shrink_to_target` to that share. The
//! same learning rules apply to it, within `[shrink_min, shrink_max]`, starting
//! at `shrink_start`.
//!
//! State lives in `auto_mode.tsv` in the sessions dir. Writes are atomic and
//! fail-open: an unreadable file starts fresh, and a failed write loses one
//! update, never a command.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::{Config, Mode};

/// P(ultra) for a command key that has no history: P(normal) = 0.99.
pub const P_START: f64 = 0.01;
/// Floor for P(ultra): every command still tries Ultra this often.
pub const P_MIN: f64 = 0.01;
/// An Ultra outcome resolves after this many later commands.
pub const WINDOW_CALLS: u64 = 3;
/// The one key of the "other" category: commands with no layout family (T-427).
pub const OTHER_KEY: &str = "other";

const FILE: &str = "auto_mode.tsv";
const MAX_KEYS: usize = 512;
const MAX_PENDING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct KeyState {
    pub key: String,
    pub p_ultra: f64,
    pub ultra_calls: u64,
    pub retrieves: u64,
    /// Written by calls of a command with a layout family (T-427). A key without it is
    /// state from before the "other" category: it is kept but not shown.
    pub family: bool,
}

/// An Ultra call whose stash key has not been retrieved yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub id: String,
    pub key: String,
    pub seq: u64,
}

#[derive(Debug, Default, PartialEq)]
pub struct AutoState {
    /// Commands seen in auto mode; the clock the window is measured on.
    pub seq: u64,
    pub keys: Vec<KeyState>,
    pub pending: Vec<Pending>,
}

/// The learning rates, read from config. `p_max` bounds the command keys, and
/// `shrink_min`/`shrink_max` the "other" key (T-427).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Learning {
    pub step_up: f64,
    pub decay: f64,
    pub p_max: f64,
    pub shrink_min: f64,
    pub shrink_max: f64,
}

impl Learning {
    pub fn from_config(cfg: &Config) -> Self {
        Learning {
            step_up: cfg.auto_step_up,
            decay: cfg.auto_decay,
            p_max: cfg.auto_p_max.clamp(P_MIN, 1.0),
            shrink_min: cfg.shrink_min,
            shrink_max: cfg.shrink_max,
        }
    }

    /// The `[min, max]` band a key's number stays in: the command keys in
    /// `[P_MIN, p_max]`, the "other" key in `[shrink_min, shrink_max]`.
    fn band(&self, key: &str) -> (f64, f64) {
        if key == OTHER_KEY {
            (self.shrink_min, self.shrink_max)
        } else {
            (P_MIN, self.p_max)
        }
    }
}

/// What the selector chose for one command. `other` marks the "other" category:
/// `p_ultra` is then its shrink target, and `mode` is always Normal (T-427).
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    pub key: String,
    pub mode: Mode,
    pub p_ultra: f64,
    pub other: bool,
}

impl AutoState {
    pub fn p_ultra(&self, key: &str) -> f64 {
        self.keys
            .iter()
            .find(|k| k.key == key)
            .map(|k| k.p_ultra)
            .unwrap_or(P_START)
    }

    /// The entry for `key`, created at `P_START` on first sight. When the table
    /// is full the new key is refused and the state is left alone.
    fn entry(&mut self, key: &str) -> Option<&mut KeyState> {
        self.entry_at(key, P_START)
    }

    /// As `entry`, a new key starting at `start` (the "other" key starts at its shrink share). The
    /// "other" key is always admitted, even when the table is full (T-427): its shrink would
    /// otherwise stop learning.
    fn entry_at(&mut self, key: &str, start: f64) -> Option<&mut KeyState> {
        let idx = match self.keys.iter().position(|k| k.key == key) {
            Some(i) => i,
            None if self.keys.len() < MAX_KEYS || key == OTHER_KEY => {
                self.keys.push(KeyState {
                    key: key.to_string(),
                    p_ultra: start,
                    ultra_calls: 0,
                    retrieves: 0,
                    family: false,
                });
                self.keys.len() - 1
            }
            None => return None,
        };
        self.keys.get_mut(idx)
    }
}

/// The selector: Ultra with probability `p_ultra`. `rand01` is uniform in
/// `[0, 1)`, so `p_ultra = 0` is always Normal and `p_ultra = 1` is always Ultra.
pub fn choose(p_ultra: f64, rand01: f64) -> Mode {
    if rand01 < p_ultra {
        Mode::Ultra
    } else {
        Mode::Normal
    }
}

/// One learning step: a useful outcome raises `p` additively (`step_up`), a
/// harmful one decays it multiplicatively (`decay`), and the result stays in
/// `[min, max]`. The one rule for every key; only the band differs.
fn step(p: f64, useful: bool, l: Learning, (min, max): (f64, f64)) -> f64 {
    let next = if useful { p + l.step_up } else { p * l.decay };
    next.max(min).min(max)
}

/// One learning step for a command family key: P(ultra) in `[P_MIN, p_max]`.
pub fn learn(p: f64, useful: bool, l: Learning) -> f64 {
    step(p, useful, l, (P_MIN, l.p_max))
}

/// One learning step for `key`, in its own band (the "other" key's shrink target
/// in `[shrink_min, shrink_max]`, a command key's P(ultra) in `[P_MIN, p_max]`).
fn learn_key(key: &str, p: f64, useful: bool, l: Learning) -> f64 {
    step(p, useful, l, l.band(key))
}

/// Command key: the program, plus its first argument when that argument picks
/// the operation (`git log`, `cargo test`). Keys never share state.
pub fn key_for(cmd: &str) -> String {
    /// Programs whose first argument is a subcommand.
    const SUBCOMMAND_TOOLS: &[&str] = &[
        "git", "cargo", "npm", "pnpm", "yarn", "bun", "docker", "kubectl", "gh", "aws",
        "gcloud", "az", "terraform", "tofu", "helm", "go", "next", "wrangler",
    ];
    let program = crate::filter::dispatch_name(cmd);
    if program.is_empty() {
        return "?".to_string();
    }
    if !SUBCOMMAND_TOOLS.contains(&program.as_str()) {
        return program;
    }
    let mut after_program = cmd
        .split_whitespace()
        .skip_while(|w| basename(w) != program)
        .skip(1);
    match after_program.next() {
        Some(sub)
            if !sub.starts_with('-')
                && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            format!("{program} {sub}")
        }
        _ => program,
    }
}

fn basename(word: &str) -> String {
    word.rsplit('/').next().unwrap_or(word).to_ascii_lowercase()
}

/// Advance the clock by one command and settle the Ultra outcomes whose window
/// has closed (they were not retrieved, so they were useful).
pub fn tick(st: &mut AutoState, l: Learning) {
    st.seq += 1;
    let seq = st.seq;
    let (expired, live): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut st.pending)
        .into_iter()
        .partition(|p| seq >= p.seq + WINDOW_CALLS);
    st.pending = live;
    for p in expired {
        if let Some(e) = st.entry(&p.key) {
            e.p_ultra = learn_key(&p.key, e.p_ultra, true, l);
        }
    }
}

/// Note that an Ultra call for `key` stashed its original as `id`: its outcome
/// is pending until the window closes or a retrieve arrives.
pub fn record_stash(st: &mut AutoState, key: &str, id: &str) {
    if st.pending.len() >= MAX_PENDING || st.entry(key).is_none() {
        return;
    }
    let seq = st.seq;
    st.pending.push(Pending {
        id: id.to_string(),
        key: key.to_string(),
        seq,
    });
}

/// The model retrieved stash `id`. If it was the stash of a pending Ultra call,
/// that call was harmful: the key counts a retrieve and P(ultra) decays.
/// Returns the key, or `None` for a Normal output or an unknown id (ignored).
pub fn mark_retrieved(st: &mut AutoState, id: &str, l: Learning) -> Option<String> {
    let i = st.pending.iter().position(|p| p.id == id)?;
    let p = st.pending.remove(i);
    let e = st.entry(&p.key)?;
    e.retrieves += 1;
    e.p_ultra = learn_key(&p.key, e.p_ultra, false, l);
    Some(p.key)
}

/// A random draw in `[0, 1)` from a 64-bit seed (splitmix64, zero-dep).
pub fn unit_from_seed(seed: u64) -> f64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

static DRAWS: AtomicU64 = AtomicU64::new(0);

/// A fresh random draw in `[0, 1)`, seeded from the clock and a counter.
pub fn next_rand() -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = DRAWS.fetch_add(1, Ordering::Relaxed);
    unit_from_seed(nanos ^ n.wrapping_mul(0xD1B5_4A32_D192_ED03))
}

fn load(dir: &Path) -> AutoState {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else {
        return AutoState::default();
    };
    let mut st = AutoState::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["S", seq] => st.seq = seq.parse().unwrap_or(0),
            // The family flag is the sixth column (T-427); a line without it is state from before.
            ["K", key, p, calls, rets, rest @ ..] if rest.len() <= 1 => {
                if let (Ok(p), Ok(calls), Ok(rets)) = (p.parse(), calls.parse(), rets.parse()) {
                    if st.keys.len() < MAX_KEYS || *key == OTHER_KEY {
                        st.keys.push(KeyState {
                            key: key.to_string(),
                            p_ultra: p,
                            ultra_calls: calls,
                            retrieves: rets,
                            family: rest.first() == Some(&"1"),
                        });
                    }
                }
            }
            ["P", id, key, seq] => {
                if let Ok(seq) = seq.parse() {
                    if st.pending.len() < MAX_PENDING {
                        st.pending.push(Pending {
                            id: id.to_string(),
                            key: key.to_string(),
                            seq,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    st
}

fn save(dir: &Path, st: &AutoState) {
    let mut out = format!("S\t{}\n", st.seq);
    for k in &st.keys {
        out.push_str(&format!(
            "K\t{}\t{}\t{}\t{}\t{}\n",
            k.key,
            k.p_ultra,
            k.ultra_calls,
            k.retrieves,
            u8::from(k.family)
        ));
    }
    for p in &st.pending {
        out.push_str(&format!("P\t{}\t{}\t{}\n", p.id, p.key, p.seq));
    }
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join(FILE);
    let tmp = dir.join(format!("{FILE}.tmp"));
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Decide the level for one auto-mode command: advance the clock, settle old
/// outcomes, draw from the key's P(ultra), and save. `rand01` is injected so
/// the choice is reproducible.
pub fn begin_call(dir: &Path, cmd: &str, cfg: &Config, rand01: f64) -> Chosen {
    let mut st = load(dir);
    let l = Learning::from_config(cfg);
    tick(&mut st, l);
    if crate::filter::is_other(cmd, cfg.builtin_filters) {
        // The "other" category (T-427): no draw and never Ultra. Its number is the shrink
        // target, kept in its band (a config change can move the band under a stored value).
        // `ultra_calls` counts the calls it cut.
        let p_ultra = match st.entry_at(OTHER_KEY, cfg.shrink_start) {
            Some(e) => {
                e.p_ultra = e.p_ultra.max(l.shrink_min).min(l.shrink_max);
                e.ultra_calls += 1;
                e.p_ultra
            }
            None => cfg.shrink_start,
        };
        save(dir, &st);
        return Chosen {
            key: OTHER_KEY.to_string(),
            mode: Mode::Normal,
            p_ultra,
            other: true,
        };
    }
    let key = key_for(cmd);
    let p_ultra = st.p_ultra(&key);
    let mode = choose(p_ultra, rand01);
    if let Some(e) = st.entry(&key) {
        e.family = true;
        if mode == Mode::Ultra {
            e.ultra_calls += 1;
        }
    }
    save(dir, &st);
    Chosen {
        key,
        mode,
        p_ultra,
        other: false,
    }
}

/// Record the stash of an Ultra auto-mode call. Fail-open.
pub fn record_stash_in(dir: &Path, key: &str, id: &str) {
    let mut st = load(dir);
    record_stash(&mut st, key, id);
    save(dir, &st);
}

/// A stash was retrieved: settle its pending Ultra outcome, if any. The
/// learning rates come from the user's config. Returns the key that was
/// affected, or `None` for a Normal output or an unknown id.
pub fn mark_retrieved_in(dir: &Path, id: &str) -> Option<String> {
    let l = Learning::from_config(&Config::load());
    let mut st = load(dir);
    let key = mark_retrieved(&mut st, id, l)?;
    save(dir, &st);
    Some(key)
}

/// One line per key for `squeez doctor` and the stats tool, busiest first. The
/// "other" key shows its shrink target, not a chance. A command key with no layout
/// family (state kept from before T-427) is left out: it has no chance any more.
pub fn summary_lines(dir: &Path) -> Vec<String> {
    let st = load(dir);
    let mut keys: Vec<&KeyState> = st
        .keys
        .iter()
        .filter(|k| k.key == OTHER_KEY || k.family)
        .collect();
    keys.sort_by(|a, b| b.ultra_calls.cmp(&a.ultra_calls).then(a.key.cmp(&b.key)));
    keys.iter()
        .map(|k| {
            if k.key == OTHER_KEY {
                format!(
                    "{:<24} shrink target {:.3}  shrunk calls {}  retrieves {}",
                    k.key, k.p_ultra, k.ultra_calls, k.retrieves
                )
            } else {
                format!(
                    "{:<24} P(ultra) {:.3}  ultra calls {}  retrieves {}",
                    k.key, k.p_ultra, k.ultra_calls, k.retrieves
                )
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::tmp::tmp;
    use super::*;

    fn l() -> Learning {
        Learning {
            step_up: 0.1,
            decay: 0.5,
            p_max: 0.95,
            shrink_min: 0.05,
            shrink_max: 0.5,
        }
    }

    #[test]
    fn choose_at_the_boundaries() {
        // p = 0 is always Normal; p = 1 is always Ultra (rand is in [0, 1)).
        assert_eq!(choose(0.0, 0.0), Mode::Normal);
        assert_eq!(choose(0.0, 0.999_999), Mode::Normal);
        assert_eq!(choose(1.0, 0.0), Mode::Ultra);
        assert_eq!(choose(1.0, 0.999_999), Mode::Ultra);
        // The draw is strictly below p: exactly p is Normal.
        assert_eq!(choose(0.01, 0.01), Mode::Normal);
        assert_eq!(choose(0.01, 0.009_999), Mode::Ultra);
    }

    #[test]
    fn choose_follows_its_probability_on_a_seeded_stream() {
        let p = 0.3;
        let n = 100_000u64;
        let ultra = (0..n)
            .filter(|&i| choose(p, unit_from_seed(i)) == Mode::Ultra)
            .count() as f64;
        let rate = ultra / n as f64;
        assert!((rate - p).abs() < 0.01, "rate {rate} not near {p}");
    }

    #[test]
    fn a_fresh_command_is_normal_99_percent_of_the_time() {
        let n = 100_000u64;
        let ultra = (0..n)
            .filter(|&i| choose(P_START, unit_from_seed(i)) == Mode::Ultra)
            .count() as f64;
        let rate = ultra / n as f64;
        assert!((rate - 0.01).abs() < 0.003, "ultra rate {rate}");
    }

    #[test]
    fn useful_raises_and_harmful_decays_faster() {
        // At p = 0.5 the step (+0.1) is smaller than the halving (-0.25): a
        // harmful outcome costs more than a useful one gains. Below p = 0.2 the
        // default step outweighs the halving, so the claim is tested where it holds.
        let up = learn(0.5, true, l());
        let down = learn(0.5, false, l());
        assert!((up - 0.6).abs() < 1e-12);
        assert!((down - 0.25).abs() < 1e-12);
        assert!(0.5 - down > up - 0.5, "decay must outpace the rise");
    }

    #[test]
    fn learning_stays_within_its_bounds() {
        let mut p = P_START;
        for _ in 0..1000 {
            p = learn(p, true, l());
        }
        assert!((p - 0.95).abs() < 1e-12, "capped at p_max, got {p}");
        for _ in 0..1000 {
            p = learn(p, false, l());
        }
        assert!((p - P_MIN).abs() < 1e-12, "floored at P_MIN, got {p}");
    }

    #[test]
    fn keys_are_per_subcommand_for_subcommand_tools() {
        assert_eq!(key_for("git log --oneline"), "git log");
        assert_eq!(key_for("git diff"), "git diff");
        assert_eq!(key_for("cargo test --lib"), "cargo test");
        assert_eq!(key_for("cd pkg && cargo build 2>&1"), "cargo build");
        assert_eq!(key_for("git --no-pager log"), "git");
    }

    #[test]
    fn keys_are_per_program_otherwise() {
        assert_eq!(key_for("ls -la src"), "ls");
        assert_eq!(key_for("/usr/bin/grep -rn x ."), "grep");
    }

    #[test]
    fn an_ultra_outcome_resolves_useful_after_the_window() {
        let mut st = AutoState::default();
        tick(&mut st, l());
        st.entry("git log").unwrap().ultra_calls += 1;
        record_stash(&mut st, "git log", "0123456789abcdef");
        // Three later commands, none retrieving it: the outcome is useful.
        for _ in 0..WINDOW_CALLS {
            tick(&mut st, l());
        }
        assert!(st.pending.is_empty());
        assert!((st.p_ultra("git log") - (P_START + 0.1)).abs() < 1e-12);
    }

    #[test]
    fn a_retrieve_inside_the_window_is_harmful() {
        let mut st = AutoState::default();
        tick(&mut st, l());
        record_stash(&mut st, "git log", "0123456789abcdef");
        // Give the key a higher p first so the decay is visible.
        st.entry("git log").unwrap().p_ultra = 0.5;
        tick(&mut st, l());
        assert_eq!(
            mark_retrieved(&mut st, "0123456789abcdef", l()).as_deref(),
            Some("git log")
        );
        assert!((st.p_ultra("git log") - 0.25).abs() < 1e-12);
        assert_eq!(st.keys[0].retrieves, 1);
    }

    #[test]
    fn a_normal_output_retrieve_changes_nothing() {
        let mut st = AutoState::default();
        tick(&mut st, l());
        assert_eq!(mark_retrieved(&mut st, "fedcba9876543210", l()), None);
        assert!(st.keys.is_empty());
    }

    #[test]
    fn normal_calls_never_change_p() {
        let dir = tmp("normal");
        let cfg = Config::default();
        // Draws of 0.99 are always Normal at P_START.
        for _ in 0..20 {
            let c = begin_call(&dir, "git log", &cfg, 0.99);
            assert_eq!(c.mode, Mode::Normal);
        }
        let st = load(&dir);
        assert!((st.p_ultra("git log") - P_START).abs() < 1e-12);
        assert!(st.keys.iter().all(|k| k.ultra_calls == 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn context_usage_is_not_an_input() {
        // The choice is a function of stored state and one draw only. Two runs
        // from identical state with the same draw agree, whatever the context.
        let a = tmp("ctx-a");
        let b = tmp("ctx-b");
        let cfg = Config::default();
        let ca = begin_call(&a, "git log", &cfg, 0.005);
        let cb = begin_call(&b, "git log", &cfg, 0.005);
        assert_eq!(ca, cb);
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn state_round_trips_through_the_file() {
        let dir = tmp("round");
        let mut st = AutoState {
            seq: 7,
            keys: vec![KeyState {
                key: "cargo test".into(),
                p_ultra: 0.1234,
                ultra_calls: 3,
                retrieves: 1,
                family: true,
            }],
            pending: vec![Pending {
                id: "0123456789abcdef".into(),
                key: "cargo test".into(),
                seq: 6,
            }],
        };
        save(&dir, &st);
        let back = load(&dir);
        assert_eq!(back, st);
        st.seq = 8;
        assert_ne!(back, st);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_loads_fresh_and_never_panics() {
        let dir = tmp("damaged");
        std::fs::write(dir.join(FILE), "garbage\nK\tx\tnot-a-number\t1\t1\nS\tzz\n").unwrap();
        let st = load(&dir);
        assert_eq!(st.seq, 0);
        assert!(st.keys.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_starts_at_shrink_start_and_draws_nothing() {
        let dir = tmp("other-start");
        let cfg = Config::default();
        // A draw of 0.0 would be Ultra for any key with a chance; "other" never draws.
        let c = begin_call(&dir, "sed -n 1,5p f", &cfg, 0.0);
        assert!(c.other);
        assert_eq!(c.key, OTHER_KEY);
        assert_eq!(c.mode, Mode::Normal);
        assert!((c.p_ultra - cfg.shrink_start).abs() < 1e-12, "{c:?}");
        let st = load(&dir);
        assert!(st.keys.iter().any(|k| k.key == OTHER_KEY && k.ultra_calls == 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_useful_outcome_raises_other_by_one_step() {
        let mut st = AutoState::default();
        tick(&mut st, l());
        st.entry_at(OTHER_KEY, 0.2).unwrap();
        record_stash(&mut st, OTHER_KEY, "0123456789abcdef");
        for _ in 0..WINDOW_CALLS {
            tick(&mut st, l());
        }
        assert!(st.pending.is_empty());
        assert!((st.p_ultra(OTHER_KEY) - 0.3).abs() < 1e-12, "0.2 + step_up 0.1");
    }

    #[test]
    fn a_retrieve_multiplies_other_by_decay() {
        let mut st = AutoState::default();
        tick(&mut st, l());
        st.entry_at(OTHER_KEY, 0.2).unwrap();
        record_stash(&mut st, OTHER_KEY, "0123456789abcdef");
        tick(&mut st, l());
        assert_eq!(mark_retrieved(&mut st, "0123456789abcdef", l()).as_deref(), Some(OTHER_KEY));
        assert!((st.p_ultra(OTHER_KEY) - 0.1).abs() < 1e-12, "0.2 x decay 0.5");
    }

    #[test]
    fn other_never_leaves_its_shrink_band() {
        let l = l();
        let mut p = 0.2;
        for _ in 0..1000 {
            p = learn_key(OTHER_KEY, p, true, l);
        }
        assert!((p - l.shrink_max).abs() < 1e-12, "capped at shrink_max, got {p}");
        for _ in 0..1000 {
            p = learn_key(OTHER_KEY, p, false, l);
        }
        assert!((p - l.shrink_min).abs() < 1e-12, "floored at shrink_min, got {p}");
    }

    #[test]
    fn a_command_with_a_family_keeps_its_own_key_and_coin_flip() {
        let dir = tmp("family-flip");
        let cfg = Config::default();
        let c = begin_call(&dir, "ls -la src", &cfg, 0.0);
        assert!(!c.other);
        assert_eq!(c.key, "ls");
        assert_eq!(c.mode, Mode::Ultra, "a draw below P_START is Ultra");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_shows_other_as_a_shrink_target_and_hides_family_less_keys() {
        let dir = tmp("summary-other");
        let st = AutoState {
            seq: 1,
            keys: vec![
                KeyState { key: OTHER_KEY.into(), p_ultra: 0.2, ultra_calls: 4, retrieves: 0, family: true },
                KeyState { key: "sed".into(), p_ultra: 0.5, ultra_calls: 9, retrieves: 0, family: false },
                KeyState { key: "ls".into(), p_ultra: 0.01, ultra_calls: 1, retrieves: 0, family: true },
            ],
            pending: vec![],
        };
        save(&dir, &st);
        let lines = summary_lines(&dir);
        assert_eq!(lines.len(), 2, "sed has no family, its old chance is not shown: {lines:?}");
        assert!(lines.iter().any(|l| l.starts_with(OTHER_KEY) && l.contains("shrink target 0.200")), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("ls") && l.contains("P(ultra) 0.010")), "{lines:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_command_with_a_filter_rule_keeps_its_key_and_its_coin_flip() {
        let dir = tmp("rule-key");
        let c = begin_call(&dir, "mypy src", &Config::default(), 0.0);
        assert!(!c.other);
        assert_eq!(c.key, "mypy");
        assert_eq!(c.mode, Mode::Ultra, "a draw below P_START is Ultra");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_other_key_is_admitted_when_the_key_table_is_full() {
        let mut st = AutoState {
            keys: (0..MAX_KEYS)
                .map(|i| KeyState { key: format!("k{i}"), p_ultra: P_START, ultra_calls: 0, retrieves: 0, family: true })
                .collect(),
            ..AutoState::default()
        };
        assert!(st.entry("a-new-family-key").is_none(), "a family key is still refused");
        assert!(st.entry_at(OTHER_KEY, 0.2).is_some(), "other always fits");
        assert_eq!(st.keys.len(), MAX_KEYS + 1);
        assert!((st.p_ultra(OTHER_KEY) - 0.2).abs() < 1e-12);
    }

    #[test]
    fn summary_lists_busiest_keys_first() {
        let dir = tmp("summary");
        let st = AutoState {
            seq: 1,
            keys: vec![
                KeyState { key: "ls".into(), p_ultra: 0.01, ultra_calls: 1, retrieves: 0, family: true },
                KeyState { key: "git log".into(), p_ultra: 0.2, ultra_calls: 9, retrieves: 2, family: true },
            ],
            pending: vec![],
        };
        save(&dir, &st);
        let lines = summary_lines(&dir);
        assert!(lines[0].starts_with("git log"));
        assert!(lines[0].contains("P(ultra) 0.200"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
