//! `squeez status`: what squeez has noted this session, for the person to read.
//! Advisories live in `sessions/advisories.jsonl` and never reach the model;
//! this command, the statusline and `squeez doctor` are their surfaces.

use crate::config::Config;
use crate::context::cache::SessionContext;
use crate::economy::{advisories, burn_rate};
use crate::session::{self, CurrentSession};

/// Newest advisories shown. The statusline counts all of them.
const SHOW: usize = 20;

pub fn run() -> i32 {
    let sessions = session::sessions_dir();
    let cfg = Config::load();
    let start = CurrentSession::load(&sessions).map(|c| c.start_ts).unwrap_or(0);
    let all = advisories::read_all(&sessions);
    let mine = advisories::this_session(&all, start);
    if let Some(left) = burn_rate::calls_remaining(&SessionContext::load(&sessions), &cfg) {
        println!("calls left: ~{left}");
    }
    print!("{}", advisories::status_report(&mine, session::unix_now(), SHOW));
    0
}
