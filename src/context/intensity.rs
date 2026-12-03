use crate::config::{Config, Mode};

/// The compression level a call runs at.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Intensity {
    /// Lossless. Output is never truncated, summarized, grouped or ranked.
    Normal,
    /// Lossy: caps scaled to ×0.3, summaries, cuts. Always stashed (T-242).
    Ultra,
}

impl Intensity {
    pub fn as_str(self) -> &'static str {
        match self {
            Intensity::Normal => "Normal",
            Intensity::Ultra => "Ultra",
        }
    }
}

/// The level for `cfg.mode`. Nothing else chooses it: context usage, call
/// counts and retrieve history never do. Per-command learned choice is T-245.
pub fn for_mode(cfg: &Config) -> Intensity {
    match cfg.mode {
        Mode::Normal => Intensity::Normal,
        Mode::Ultra => Intensity::Ultra,
        // Auto is resolved per command by `wrap` (economy::auto_mode). Anything
        // that reads the level without that step gets the safe level.
        Mode::Auto => Intensity::Normal,
    }
}

/// Token budget for the context-window warnings.
///
/// When `context_window_tokens` is configured (> 0), the budget IS the real
/// host window. Otherwise falls back to the legacy
/// `compact_threshold_tokens * 5 / 4` formula. The budget no longer selects the
/// compression level; it only feeds the window warnings.
pub fn budget(cfg: &Config) -> u64 {
    budget_for(cfg, 0)
}

/// Budget keyed to the real host window. Precedence: explicit
/// `context_window_tokens` config > `real_ctx_window` detected from the
/// transcript model id > legacy `compact_threshold_tokens * 5/4`. This is what
/// stops squeez warning against the wrong window (e.g. treating 17%-of-1M as
/// "critical" because it assumed the 112.5K legacy budget).
pub fn budget_for(cfg: &Config, real_ctx_window: u64) -> u64 {
    if cfg.context_window_tokens > 0 {
        return cfg.context_window_tokens;
    }
    if real_ctx_window > 0 {
        return real_ctx_window;
    }
    // `compact_threshold_tokens == 0` is the explicit "misconfigured budget"
    // sentinel.
    if cfg.compact_threshold_tokens == 0 {
        return 0;
    }
    // Nothing pinned and nothing observed yet: floor the window at the modern
    // Claude minimum (200K) instead of the legacy compact-threshold formula,
    // which yielded ~112K for the default 90K threshold and made squeez warn
    // "critical context" on 200K/1M-window models before any transcript signal
    // arrived. The real window still wins the moment it's detected; an explicit
    // context_window_tokens still overrides everything.
    cfg.compact_threshold_tokens
        .saturating_mul(5)
        .saturating_div(4)
        .max(crate::context::transcript::STANDARD_WINDOW)
}

/// Whether the window feeding budget/pressure math is a fallback guess rather
/// than an established fact.
///
/// A pinned `context_window_tokens` is authoritative, and a window above the
/// 200K standard can only have come from an explicit `[1m]` model id or from
/// context that already exceeded 200K — both are proof. A bare 200K is neither:
/// the host never reports the real window, and below 200K of context a 1M
/// session is indistinguishable from a 200K one (#199), so squeez is guessing.
pub fn window_is_assumed(cfg: &Config, real_ctx_window: u64) -> bool {
    cfg.context_window_tokens == 0 && real_ctx_window <= crate::context::transcript::STANDARD_WINDOW
}

/// Appended to the critical-pressure warning when [`window_is_assumed`] holds.
/// Without it squeez tells the user to `/clear` at "95%" on a 1M session that is
/// really 19% full — the exact false alarm reported in #199. Naming the
/// assumption and the escape hatch costs four lines and prevents the user from
/// throwing away a session with 800K of headroom.
pub const ASSUMED_WINDOW_NOTE: &str = "\n\n\
     ⚠️  This percentage assumes a 200K window. The host does not report the real\n\
     one, and below 200K of context a 1M session looks identical to a 200K one.\n\
     If this session is 1M, the real figure is ~5x lower — pin it and re-check:\n\
     `context_window_tokens = 1000000` in ~/.claude/squeez/config.ini";

/// Return a clone of `cfg` with its caps scaled for `level`.
///
/// Normal is the identity: lossless output has no caps to scale. Ultra scales
/// the line caps and the summarize threshold to ×0.3, as the Ultra level always
/// has (so the summarize trigger is 90 lines, 180 for benign output). Floors
/// keep every cap above zero.
pub fn scale(cfg: &Config, level: Intensity) -> Config {
    let mut c = cfg.clone();
    if level == Intensity::Normal {
        return c;
    }
    let (num, den) = (3u64, 10u64);
    c.max_lines = scale_usize(c.max_lines, num, den, 20);
    c.git_log_max_commits = scale_usize(c.git_log_max_commits, num, den, 5);
    c.git_diff_max_lines = scale_usize(c.git_diff_max_lines, num, den, 20);
    c.docker_logs_max_lines = scale_usize(c.docker_logs_max_lines, num, den, 20);
    c.find_max_results = scale_usize(c.find_max_results, num, den, 10);
    // dedup_min: ×0.5 rounded up, floor 2.
    c.dedup_min = scale_usize(c.dedup_min, 50, 100, 2);
    c
}

fn scale_usize(v: usize, num: u64, den: u64, floor: usize) -> usize {
    let scaled = (v as u64).saturating_mul(num) / den.max(1);
    (scaled as usize).max(floor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
    }

    #[test]
    fn default_mode_is_normal() {
        assert_eq!(for_mode(&cfg()), Intensity::Normal);
    }

    #[test]
    fn ultra_mode_selects_ultra() {
        let mut c = cfg();
        c.mode = Mode::Ultra;
        assert_eq!(for_mode(&c), Intensity::Ultra);
    }

    #[test]
    fn scale_normal_is_identity() {
        let c = cfg();
        let s = scale(&c, Intensity::Normal);
        assert_eq!(s.max_lines, c.max_lines);
        assert_eq!(s.git_diff_max_lines, c.git_diff_max_lines);
        assert_eq!(s.dedup_min, c.dedup_min);
    }

    #[test]
    fn scale_ultra_shrinks_caps_to_thirty_percent() {
        let c = cfg();
        let s = scale(&c, Intensity::Ultra);
        assert_eq!(s.max_lines, 36); // 120 × 0.3
        assert_eq!(s.git_diff_max_lines, 45); // 150 × 0.3
    }

    #[test]
    fn floors_enforced() {
        let mut c = cfg();
        c.max_lines = 10;
        c.git_diff_max_lines = 5;
        c.dedup_min = 1;
        let s = scale(&c, Intensity::Ultra);
        assert!(s.max_lines >= 20, "max_lines floor: got {}", s.max_lines);
        assert!(s.git_diff_max_lines >= 20);
        assert!(s.dedup_min >= 2);
    }

    #[test]
    fn pinned_window_is_never_assumed() {
        let mut c = cfg();
        c.context_window_tokens = 200_000;
        assert!(!window_is_assumed(&c, 0));
        assert!(!window_is_assumed(&c, 200_000));
    }

    #[test]
    fn observed_long_window_is_proven_not_assumed() {
        // 1M can only come from an explicit `[1m]` id or from context that has
        // already exceeded 200K — either way it is a fact, not a guess.
        assert!(!window_is_assumed(&cfg(), 1_000_000));
    }

    #[test]
    fn default_200k_window_is_assumed() {
        // #199: the transcript never carries a 1M marker, so a bare 200K is the
        // fallback guess, not a measurement.
        let c = cfg();
        assert!(window_is_assumed(&c, 200_000));
        assert!(window_is_assumed(&c, 0), "nothing detected yet is also a guess");
    }

    #[test]
    fn default_budget_floors_at_modern_window() {
        let mut c = cfg();
        c.context_window_tokens = 0;
        c.compact_threshold_tokens = 90_000;
        assert_eq!(budget(&c), crate::context::transcript::STANDARD_WINDOW);
    }

    #[test]
    fn window_override_replaces_budget_formula() {
        let mut c = cfg();
        c.context_window_tokens = 1_000_000;
        assert_eq!(budget(&c), 1_000_000);
    }
}
