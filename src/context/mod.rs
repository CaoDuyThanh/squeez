pub mod cache;
pub mod factsheet;
pub mod hash;
pub mod intensity;
pub mod retrieve;
pub mod sensitive;
pub mod single_file;
pub mod stash_index;
pub mod transcript;

pub use cache::SessionContext;
pub use intensity::Intensity;

use crate::config::Config;
use std::path::Path;

/// Pre-pass: load context, derive intensity from current usage, return a
/// scaled clone of the user's config to use for this single call.
pub fn pre_pass(
    cfg: &Config,
    sessions_dir: &Path,
    _used_tokens: u64,
) -> (SessionContext, Intensity, Config) {
    let mut ctx = SessionContext::load(sessions_dir);
    // Phase 5: apply configurable tunables so all methods use user's values.
    ctx.init_tunables_from_config(cfg);
    // The compression level comes from `cfg.mode` and nothing else. Context
    // usage (`used_tokens`, the transcript's real context, the window size)
    // never selects or forces a level: the same command gets the same level at
    // 10% and at 95% of the window. Those inputs still feed the window warnings.
    let level = intensity::for_mode(cfg);
    let scaled = intensity::scale(cfg, level);
    (ctx, level, scaled)
}
