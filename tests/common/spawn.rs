//! Spawning in tests, in one place (T-428). Two things fail now and then in a parallel run:
//!
//! - ETXTBSY ("Text file busy", OS error 26): a script that a test has just written and runs. Another
//!   thread's child can hold a copy of the file's descriptor between its fork and its exec, and the
//!   exec of the script fails while it is open. A retry a few ms later succeeds.
//! - EPIPE ("Broken pipe"): a payload written to a child's stdin after the child has exited. The test
//!   checks the child's output and status, so the write itself is not a failure.
//!
//! Every test that writes a script and runs it, or writes to a child's stdin, uses these helpers.

use std::io::{self, Write};
use std::path::Path;
use std::process::Output;
use std::time::Duration;

/// `ETXTBSY` on Linux and macOS.
const ETXTBSY: i32 = 26;
/// The pause between two tries of a busy exec, and how many tries there are: about 2 s in all.
const BUSY_STEP: Duration = Duration::from_millis(5);
const BUSY_TRIES: u32 = 400;

/// Writes `contents` to `path` and makes it executable, closing the file before it returns.
pub fn write_executable(path: &Path, contents: &str) -> io::Result<()> {
    std::fs::write(path, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Whether an I/O error is the busy exec of a file that is still open for writing (ETXTBSY).
pub fn is_busy(e: &io::Error) -> bool {
    e.raw_os_error() == Some(ETXTBSY)
}

/// Whether a finished child's stderr says its exec was busy: the error is printed by a shell or by
/// the product code the test runs, not by the child itself.
pub fn output_busy(out: &Output) -> bool {
    String::from_utf8_lossy(&out.stderr).contains("Text file busy")
}

/// `attempt`, again while its error is busy (`busy`), up to the limit (about 2 s in all). Any other
/// error is returned at once; so is the last busy one, when the limit is reached.
pub fn retry_while_busy<T, E>(attempt: impl FnMut() -> Result<T, E>, busy: impl Fn(&E) -> bool) -> Result<T, E> {
    retry_with(BUSY_STEP, BUSY_TRIES, attempt, busy)
}

/// The retry loop behind `retry_while_busy`, with its step and its number of attempts.
pub fn retry_with<T, E>(
    step: Duration,
    attempts: u32,
    mut attempt: impl FnMut() -> Result<T, E>,
    busy: impl Fn(&E) -> bool,
) -> Result<T, E> {
    let mut n = 1;
    loop {
        match attempt() {
            Err(e) if n < attempts && busy(&e) => {
                std::thread::sleep(step);
                n += 1;
            }
            result => return result,
        }
    }
}

/// `run()` spawns a child and waits for its output, again while the exec was busy: the spawn fails
/// with ETXTBSY, or the child's stderr says "Text file busy" (a shell, or the product code, ran the
/// script). Any other outcome is returned as it is, and so is the busy one at the limit.
pub fn output_retrying_busy(mut run: impl FnMut() -> io::Result<Output>) -> io::Result<Output> {
    let mut n = 1;
    loop {
        match run() {
            Ok(out) if output_busy(&out) && n < BUSY_TRIES => {}
            Err(e) if is_busy(&e) && n < BUSY_TRIES => {}
            result => return result,
        }
        std::thread::sleep(BUSY_STEP);
        n += 1;
    }
}

/// Writes `payload` to a child's stdin. EPIPE is not an error here: the child exited before it read
/// all of its input, and the test checks what the child printed and how it ended.
pub fn write_stdin(stdin: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    match stdin.write_all(payload) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}
