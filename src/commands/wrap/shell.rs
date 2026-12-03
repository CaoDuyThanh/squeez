//! Shell selection and script staging for `wrap` (T-252: moved from wrap.rs).

use std::path::Path;
use std::process::Command;

/// The shell `wrap` re-executes a captured command under: program plus its
/// "run this string" flag.
///
/// Pure over `on_path` so the Windows branch stays testable from any host.
///
/// Windows used to hardcode `cmd /C`, but every agent host squeez supports
/// hands its terminal commands to git-bash there — so a command the agent
/// wrote for bash got re-executed by cmd.exe and quietly came out wrong:
/// `python -c 'print(1)'` produced empty output, `$(…)` and backticks were not
/// expanded, `$HOME` stayed literal, and `;` was passed to the first program as
/// an argument instead of separating statements (issue #208). Wrong-but-
/// plausible output is worse than a loud failure, because the agent then
/// reasons on top of it. So: prefer bash when it is there, keep `cmd` as the
/// fallback, and let `SQUEEZ_SHELL` override both.
///
/// Unix works the same way with `sh` as the fallback. The agent writes bash, and
/// `sh` (dash on Debian and Ubuntu) rejects bash-only syntax such as `{1..3}`,
/// `&>`, `[[ ]]`, arrays and `<(…)`: those came out as errors, or as silently
/// different output, before this rule (T-318).
pub(crate) fn shell_choice(
    shell_override: Option<String>,
    windows: bool,
    resolve: impl Fn(&str) -> Option<String>,
) -> (String, &'static str) {
    if let Some(shell) = shell_override.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        let flag = if is_cmd_shell(&shell) { "/C" } else { "-c" };
        return (shell, flag);
    }
    if !windows {
        return (resolve("bash").unwrap_or_else(|| "sh".to_string()), "-c");
    }
    for candidate in ["bash", "sh"] {
        if let Some(program) = resolve(candidate) {
            return (program, "-c");
        }
    }
    ("cmd".to_string(), "/C")
}

/// `%SystemRoot%\System32\bash.exe` is the WSL launcher, not a POSIX shell for
/// this filesystem: it runs the command inside a Linux distro where the host's
/// drive paths and toolchain do not exist, and it errors outright when WSL is
/// enabled with no distro installed. It also normally precedes git-bash on
/// PATH, so picking the first `bash.exe` found would reintroduce exactly the
/// silent-wrong-output class this change exists to remove.
///
/// `%LOCALAPPDATA%\Microsoft\WindowsApps\bash.exe` is the same failure mode
/// under a different name: an App Execution Alias stub the WSL Windows
/// feature installs, which also forwards to the default WSL distro's
/// `/bin/bash`. It commonly precedes git-bash on PATH too (issue #214).
pub(crate) fn is_wsl_launcher(path: &str) -> bool {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    p.ends_with("/system32/bash.exe")
        || p.ends_with("/sysnative/bash.exe")
        || p.ends_with("/microsoft/windowsapps/bash.exe")
}

/// First directory in `dirs` holding an executable `program`, as an absolute
/// path. Kept pure so the Windows rules are testable from any host.
///
/// Two rules earn their place. Relative entries are skipped: `split_paths`
/// yields an empty `PathBuf` for the empty segment a trailing `;` leaves
/// behind, and joining onto it produces a RELATIVE path — which would test the
/// agent's current repo for a file named `bash.exe`. And the resolved absolute
/// path is returned rather than a bool, so the shell that gets spawned is the
/// same file the probe approved.
/// True if `dir` is anchored rather than relative to the process's current
/// directory: POSIX-rooted, UNC/`\`-rooted, or drive-qualified.
///
/// `Path::is_absolute` cannot be used here — it answers for the HOST platform,
/// so `C:/Windows` is "relative" when the check runs on Unix, which makes the
/// Windows rules impossible to test from CI.
pub(crate) fn is_rooted(dir: &str) -> bool {
    let mut chars = dir.chars();
    match (chars.next(), chars.next()) {
        (Some('/'), _) | (Some('\\'), _) => true,
        (Some(c), Some(':')) => c.is_ascii_alphabetic(),
        _ => false,
    }
}

pub(crate) fn pick_program(
    dirs: impl Iterator<Item = std::path::PathBuf>,
    program: &str,
    is_file: impl Fn(&Path) -> bool,
) -> Option<String> {
    dirs.filter(|d| is_rooted(&d.display().to_string()))
        .map(|d| d.join(program))
        .map(|p| p.display().to_string())
        .filter(|p| !is_wsl_launcher(p))
        .find(|p| is_file(Path::new(p)))
}

/// `cmd.exe` is the only shell squeez drives with `/C`; everything else
/// (bash, sh, zsh, dash, busybox) takes `-c`.
pub(crate) fn is_cmd_shell(shell: &str) -> bool {
    let base = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    base == "cmd" || base == "cmd.exe"
}

/// Resolve a shell to an absolute path, once per process — see [`resolved_shell`].
///
/// `CLAUDE_CODE_GIT_BASH_PATH` is honoured first on Windows: when the host has
/// already been told where git-bash lives, that is a better answer than any PATH
/// scan.
#[cfg(windows)]
pub(crate) fn resolve_shell_program(program: &str) -> Option<String> {
    if program == "bash" {
        if let Some(hinted) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH") {
            let p = std::path::PathBuf::from(hinted);
            if p.is_file() {
                return Some(p.display().to_string());
            }
        }
    }
    let paths = std::env::var_os("PATH")?;
    // Only `.exe` — `Command::new` appends `.exe` to an extensionless program
    // name on Windows, so an extensionless match would pass the probe and then
    // fail to spawn.
    let exe = format!("{program}.exe");
    pick_program(std::env::split_paths(&paths), &exe, |p| p.is_file())
}

/// A file on PATH that can be executed. The first match wins, as `which` does.
#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(windows))]
pub(crate) fn resolve_shell_program(program: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    pick_program(std::env::split_paths(&paths), program, is_executable)
}

/// `wrap` runs on every Bash tool call, so the PATH scan is done once.
pub(crate) fn resolved_shell() -> &'static (String, &'static str) {
    static SHELL: std::sync::OnceLock<(String, &'static str)> = std::sync::OnceLock::new();
    SHELL.get_or_init(|| {
        shell_choice(
            std::env::var("SQUEEZ_SHELL").ok(),
            cfg!(windows),
            resolve_shell_program,
        )
    })
}

/// The shells `wrap` will try, in order.
///
/// Unix: `bash -c <cmd>` when bash is on PATH (the shell the agent writes for),
/// otherwise `sh -c <cmd>`. Windows: `bash -c <cmd>` when a non-WSL bash resolves
/// (the de-facto agent shell there), then `sh`, otherwise `cmd /C <cmd>`.
/// `SQUEEZ_SHELL` overrides the choice on every platform.
///
/// The second entry exists only on Windows, and only when the first choice is
/// not already `cmd`. Before this change Windows always used `cmd`, which is
/// effectively guaranteed to be present; now that a POSIX shell is preferred,
/// a shell that resolves but cannot be spawned would turn every wrapped tool
/// call into an empty exit-1. Falling back keeps the call working — a spawn
/// failure means nothing ran, so retrying cannot execute anything twice.
pub(crate) fn shell_candidates() -> Vec<(String, &'static str)> {
    let (program, flag) = resolved_shell();
    let mut out = vec![(program.clone(), *flag)];
    if cfg!(windows) && !is_cmd_shell(program) {
        out.push(("cmd".to_string(), "/C"));
    }
    out
}

/// Longest command handed to a POSIX shell as a `-c` argument on Windows.
/// MSYS bash started by a native parent silently cuts the argument at 8186
/// chars (issue #262); the margin keeps clear of it.
pub(crate) const MSYS_ARG_SAFE_LEN: usize = 8000;

/// `bash`/`sh`, with or without `.exe` — the shells that can run a script file
/// in place of a `-c` string. `SQUEEZ_SHELL` may name anything else.
pub(crate) fn is_posix_shell(shell: &str) -> bool {
    let base = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    matches!(base.trim_end_matches(".exe"), "bash" | "sh")
}

/// Whether `cmd` has to reach the shell as a script file instead of a `-c`
/// argument. Pure over `windows` so the rule is testable from any host.
///
/// The native→MSYS argv hop is lossy in two ways, both silent (issue #262):
/// the argument is truncated past 8186 chars, and each `\\` pair comes out as
/// a single `\`. A script file never crosses argv, so neither applies. Every
/// other command keeps `-c`, whose semantics (`$0`, how far a syntax error
/// reaches) a script file does not reproduce exactly.
pub(crate) fn needs_script_file(cmd: &str, windows: bool, program: &str) -> bool {
    windows && is_posix_shell(program) && (cmd.len() > MSYS_ARG_SAFE_LEN || cmd.contains('\\'))
}

/// A staged command script, removed when the call is over.
pub(crate) struct ScriptFile(pub(crate) std::path::PathBuf);

impl ScriptFile {
    pub(crate) fn stage(cmd: &str) -> std::io::Result<ScriptFile> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "squeez-wrap-{}-{}.sh",
            std::process::id(),
            nanos
        ));
        std::fs::write(&path, cmd)?;
        Ok(ScriptFile(path))
    }
}

impl Drop for ScriptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The `Command` that runs `cmd` under `program`, plus the script file it
/// reads from when one was needed — keep it alive until the shell has exited.
pub(crate) fn shell_command(program: &str, flag: &str, cmd: &str) -> (Command, Option<ScriptFile>) {
    let mut command = Command::new(program);
    if needs_script_file(cmd, cfg!(windows), program) {
        match ScriptFile::stage(cmd) {
            Ok(script) => {
                // Forward slashes: the path crosses the same argv hop.
                command.arg(script.0.display().to_string().replace('\\', "/"));
                return (command, Some(script));
            }
            Err(e) => eprintln!(
                "squeez: could not stage the command in a temp file ({e}); passing it as an \
                 argument, which MSYS truncates past 8186 chars and where each `\\\\` becomes `\\`"
            ),
        }
    }
    command.args([flag, cmd]);
    (command, None)
}
