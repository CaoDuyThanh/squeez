//! Spawning, capturing and killing the wrapped command (T-252: moved from wrap.rs).

use std::io::Read;
use std::process::Stdio;
#[cfg(unix)]
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use super::shell::*;

#[cfg(unix)]
pub(crate) static CHILD_PID: AtomicI32 = AtomicI32::new(-1);

/// Captures a pipe on a background thread. The bytes land in a shared buffer
/// as they arrive, so whatever was read is still available when the pipe
/// never reaches EOF; the receiver disconnects when the thread is done.
pub(crate) fn spawn_reader<R: Read + Send + 'static>(pipe: R) -> (Arc<Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
    // Cap capture at 10 MB per stream to prevent OOM on runaway output.
    const MAX_CAPTURE: u64 = 10 * 1024 * 1024;
    let captured = Arc::new(Mutex::new(Vec::new()));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let sink = Arc::clone(&captured);
    thread::spawn(move || {
        let _done = done_tx;
        let mut pipe = pipe.take(MAX_CAPTURE);
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink.lock().unwrap().extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    (captured, done_rx)
}

/// Waits for every reader to hit EOF. False if `deadline` came first.
pub(crate) fn readers_finished(readers: &[&mpsc::Receiver<()>], deadline: Instant) -> bool {
    readers.iter().all(|done| {
        let left = deadline.saturating_duration_since(Instant::now());
        matches!(
            done.recv_timeout(left),
            Err(mpsc::RecvTimeoutError::Disconnected)
        )
    })
}

/// stderr then stdout, as captured so far.
pub(crate) fn merge_captured(stderr: &Mutex<Vec<u8>>, stdout: &Mutex<Vec<u8>>) -> String {
    let mut combined = String::new();
    combined.push_str(&String::from_utf8_lossy(&stderr.lock().unwrap()));
    combined.push_str(&String::from_utf8_lossy(&stdout.lock().unwrap()));
    combined
}

/// Result of spawning and fully draining one command. `Fatal` carries the
/// process exit code `run()` should return immediately (spawn or
/// pipe error) — distinct from `Ok`'s `exit_code`, which is the CHILD's own
/// exit status (124 when it was stopped at the timeout) and gets fed into the
/// normal compression pipeline.
pub(crate) enum SpawnOutcome {
    Ok { exit_code: i32, combined: String },
    Fatal(i32),
}

/// Stop a timed-out command together with whatever it started.
///
/// Killing only the direct child is not enough: it is the shell, and the
/// program it launched lives on holding the output pipes.
///
/// Unix: the child leads its own process group, so the group is signalled —
/// SIGTERM first so well-behaved tools clean up, then SIGKILL for anything
/// that ignored it. Windows has no process groups to signal: the caller
/// terminates the command's job object first, and `taskkill /T` then walks the
/// tree for anything that started before the job was attached. Both stop at
/// the Windows side of a `wsl.exe` hop: processes inside the distro are not
/// descendants and are left running.
pub(crate) fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        let pgid = -(child.id() as i32);
        libc::kill(pgid, libc::SIGTERM);
        std::thread::sleep(Duration::from_millis(200));
        libc::kill(pgid, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let taskkill = std::env::var_os("SystemRoot")
            .map(|root| Path::new(&root).join("System32").join("taskkill.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| "taskkill".into());
        let _ = Command::new(taskkill)
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Ceiling of the exit-poll backoff in `spawn_and_capture`.
pub(crate) const MAX_EXIT_POLL: Duration = Duration::from_millis(10);
/// How long the readers get to collect output after a timeout kill.
pub(crate) const TIMEOUT_DRAIN_GRACE: Duration = Duration::from_millis(500);
/// Minimum time the readers get to reach EOF after the command exits.
pub(crate) const EXIT_DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Spawns `cmd_str` via the platform shell with `env_vars` applied
/// (`Command::env()` — never changes the command's own text/semantics),
/// drains stdout+stderr on background threads to avoid pipe-buffer
/// deadlock, and waits up to `timeout_secs`. A command stopped at the timeout
/// comes back as exit 124 with whatever it printed first.
pub(crate) fn spawn_and_capture(cmd_str: &str, env_vars: &[(&str, &str)], timeout_secs: u64) -> SpawnOutcome {
    let mut spawned = None;
    let mut spawn_err = None;
    for (program, flag) in shell_candidates() {
        let (mut cmd, script) = shell_command(&program, flag, cmd_str);
        for (k, v) in env_vars {
            cmd.env(k, v);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        match cmd.spawn() {
            Ok(c) => {
                spawned = Some((c, script));
                break;
            }
            Err(e) => spawn_err = Some(format!("{program}: {e}")),
        }
    }
    let Some((mut child, _script)) = spawned else {
        eprintln!(
            "squeez: {}",
            spawn_err.unwrap_or_else(|| "no usable shell".to_string())
        );
        return SpawnOutcome::Fatal(1);
    };

    // Store PID for signal forwarding (Unix only)
    #[cfg(unix)]
    CHILD_PID.store(child.id() as i32, Ordering::SeqCst);
    #[cfg(windows)]
    let job = super::wrap_win32::Job::attach(&child);

    // Drain stdout/stderr on background threads to prevent pipe-buffer deadlock.
    // This MUST happen before the try_wait loop — if we wait first, the child can
    // block writing to a full pipe and never exit, causing a deadlock.
    let stdout_pipe = match child.stdout.take() {
        Some(p) => p,
        None => {
            eprintln!("squeez: failed to capture stdout");
            return SpawnOutcome::Fatal(1);
        }
    };
    let stderr_pipe = match child.stderr.take() {
        Some(p) => p,
        None => {
            eprintln!("squeez: failed to capture stderr");
            return SpawnOutcome::Fatal(1);
        }
    };
    let (stdout_buf, stdout_done) = spawn_reader(stdout_pipe);
    let (stderr_buf, stderr_done) = spawn_reader(stderr_pipe);

    // Poll for exit with the configured timeout
    let call_start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);
    // Exponential backoff, 1ms → 10ms. A fixed 50ms poll made every command
    // cost up to 50ms (25ms on average) after it had already exited — most
    // agent Bash calls finish in a few ms. `try_wait` is one non-blocking
    // waitpid, so 100 wake-ups/s on a long command is negligible CPU.
    let mut poll = Duration::from_millis(1);
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(1),
            Ok(None) => {
                if call_start.elapsed() >= timeout {
                    #[cfg(windows)]
                    if let Some(job) = &job {
                        job.terminate();
                    }
                    kill_tree(&mut child);
                    eprintln!(
                        "squeez: command timed out after {}s — raise it with \
                         `wrap_timeout_secs` in ~/.claude/squeez/config.ini \
                         or SQUEEZ_WRAP_TIMEOUT_SECS",
                        timeout_secs
                    );
                    // The readers get a moment to pick up what the kill
                    // flushed, never an unbounded join. A descendant the kill
                    // could not reach (a process inside a WSL distro, a daemon
                    // that left the group) keeps the pipe open, so a join would
                    // block until it exits on its own — the agent then waits
                    // hours past the timeout it was promised (issue #239).
                    // What the command printed before hanging is usually the
                    // only clue to why it hung, so it is kept (issue #261).
                    readers_finished(
                        &[&stdout_done, &stderr_done],
                        Instant::now() + TIMEOUT_DRAIN_GRACE,
                    );
                    return SpawnOutcome::Ok {
                        exit_code: 124,
                        combined: merge_captured(&stderr_buf, &stdout_buf),
                    };
                }
                std::thread::sleep(poll);
                poll = (poll * 2).min(MAX_EXIT_POLL);
            }
            Err(e) => {
                eprintln!("squeez: wait error: {}", e);
                return SpawnOutcome::Fatal(1);
            }
        }
    };

    // The shell exiting does not close the pipes: a process it left running
    // in the background still holds them. Joining the readers unconditionally
    // meant the call returned when that process exited, with the timeout no
    // longer applying (issue #261). The drain is held to the same ceiling as
    // the command, with a floor so a command that finishes right at the limit
    // still gets its last bytes read.
    let drain_deadline = (call_start + timeout).max(Instant::now() + EXIT_DRAIN_GRACE);
    if !readers_finished(&[&stdout_done, &stderr_done], drain_deadline) {
        eprintln!(
            "squeez: the command exited but a process it started still holds its output \
             open — returning what was captured"
        );
    }

    SpawnOutcome::Ok {
        exit_code,
        combined: merge_captured(&stderr_buf, &stdout_buf),
    }
}
