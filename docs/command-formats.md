# Per-command output formats (binding spec)

Status: architect decision (2026-11-27), replaces the generic Normal pass and the old Ultra paths.
Inputs: real outputs in `bench/fixtures/`, a real failing and passing `cargo test` run, the rtk source (`rtk-ai/rtk`, read from a local clone: its rules are "failures only", "grouped by file", one-line summaries; rtk cuts information, squeez Normal must not).

## 1. Contract

Every command family has ONE parser and TWO renderers:

```
raw output --parse--> Model --normal()--> lossless, restructured
                         \--ultra()---> necessary information only
```

| | Normal | Ultra |
|---|---|---|
| Goal | the same facts in a shorter, restructured layout | only what the model needs to act |
| Loses information? | never. Boilerplate that is implied is dropped; zero-valued counters are dropped (absence means zero); everything else is kept, regrouped or relabelled | yes, by design |
| Success | compact facts (counts, names grouped, timings) | ONE line |
| Failure | the same compact facts plus every failure block verbatim | one summary line + for each failure: id, `file:line`, message, the minimum context to fix it |
| Order | kept where order is meaningful (`git log`, diff hunks, build diagnostics); free where it is only completion order (test names: grouped by module, sorted) | whatever is shortest |
| Stash/key | none | always (header carries `squeez_retrieve key`) |

Rules for both:
1. Parse failure or unknown shape: do NOT guess. Fall back to the generic renderer (section 4). A renderer may only rewrite what its parser fully understood.
2. Exit code, stderr/stdout merging and the one-line header (`# squeez [tool] IN→OUT tok (N lines) | key`) are unchanged.
3. Never larger than the raw output: if the rewrite is not shorter, ship the raw text.
4. Determinism: same raw output and mode give the same rewritten output (no state, no clock, no randomness).
5. Normal tests: every family ships a `decode()` oracle in its tests that rebuilds the set of facts from the Normal output and compares it with the facts parsed from the raw output (facts = names, counts, paths, line numbers, messages, timings, versions; not whitespace or layout). Ultra tests: every failure in the fixture still appears with id + location + message; success fixtures give exactly one line.
6. Counters shown: `ok` and `fail` are always printed in test summaries (so "no failures" is explicit); every other counter (`ignored`, `skipped`, `filtered`, `warnings`, ...) only when non-zero.

Summary-line format (Ultra, and the first line of Normal's summary block): `key: value | key: value | 0.00s`, for example `ok: 3 | fail: 0 | 0.00s`, `ok: 3 | fail: 1 | ignored: 1 | 0.00s`.

## 2. Families and formats

### 2.1 Test runners

**cargo test** (also `cargo nextest` text). Real fixture: 6 tests, 2 failed, 1 ignored.

Normal:
```
build: ct v0.1.0 | test [unoptimized + debuginfo] | 0.14s
suite: unittests src/lib.rs (target/debug/deps/ct-2c7fb5b913fd71cd)
ok: 3
tests::math
  adds
  adds_negative
tests::text
  trims
failed: 2
tests::math
  adds_wrong
tests::text
  boom
ignored: 1
tests::text
  slow
---- tests::math::adds_wrong ----
thread 'tests::math::adds_wrong' (1010309) panicked at src/lib.rs:9:35:
assertion `left == right` failed: two plus two
  left: 4
 right: 5
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
---- tests::text::boom ----
thread 'tests::text::boom' (1010310) panicked at src/lib.rs:14:64:
index out of bounds: the len is 0 but the index is 3
finished 0.00s
```
Several suites (lib, bins, integration, doc-tests): one `suite:` block each, then one totals line `total: ok 120 | fail: 0 | 3.2s` (this exact form; Ultra summaries use `ok: N`). Module paths are factored out as shown (common prefix as a heading, leaf names indented). Compile errors before the tests: render as cargo build (2.2).

Lines a test printed (a child process writes straight to stdout, which libtest does not capture, so they sit between the `test … ok` lines) are the test's output, not a refusal (T-304). Normal keeps them in an `output:` block under its suite (after the `ignored:` group, before the failure blocks): the heading alone, then each line indented by two spaces, in their order, verbatim. The indentation ends the block when read back (the next line is never indented). The position of a line among the test lines is the one loss (Normal groups the test names), the test name after it stays in the list; the blank lines around the suite are cargo's and are dropped. Ultra keeps a line only when it sits next to a failed test (right after it or right before it), as `  output: <line>` under that test's FAIL line. When a child's line lands inside a status line (`test a ... probe: 42`, the status `ok` on the next line), the line is output and the status is read from the next line (T-304). A compiler or cargo diagnostic inside a suite (`error`, `warning`, `note:`) still makes the run unparsable, so the generic path renders it. `test x ... ignored, <reason>` (from `#[ignore = "<reason>"]`) is parsed (T-309). Normal lists the test in the `ignored:` group with its reason after two spaces, `# `: `  name  # <reason>` (`fetches_remote_data  # needs network` for a top-level name). Ultra keeps only the count (`ignored: N`). The undo puts `test name ... ignored, <reason>` back byte for byte; the reason never contains the separator `  # ` before the name, since test names have no spaces. The time may be a minute or more: `Finished … in 1m 05s` (cargo's minutes form, seconds padded to two digits) and pytest's `61.08s (0:01:01)` are read by the shared check `columns::is_elapsed`, and summed by `columns::elapsed_seconds` (the same helper for cargo build, cargo test and nextest; nextest's bracket times use it too, hand-built case only). An hours form is not accepted (not captured here).

Ultra (success): `ok: 26 | fail: 0 | 0.00s` (add `| ignored: N` if non-zero; never `filtered`/`measured`).
Ultra (failure):
```
ok: 3 | fail: 2 | ignored: 1 | 0.00s
FAIL tests::math::adds_wrong  src/lib.rs:9:35
  assertion `left == right` failed: two plus two
  left: 4 | right: 5
FAIL tests::text::boom  src/lib.rs:14:64
  index out of bounds: the len is 0 but the index is 3
```
Drop: `thread ...` wrapper, thread id, RUST_BACKTRACE note, passing and ignored names. Keep up to 12 message lines per failure, then `+N lines`.

**pytest**. Normal: `ok: N | fail: M | skipped: S | 1.23s` block, then passed test ids grouped by file (`tests/test_a.py` heading, test names indented, parametrize ids kept), then failed/error ids, then each failure section verbatim (`___ test_x ___` through the assertion/`E` lines and captured output), then the warnings summary verbatim, with the separator, banner and summary rules of the default form below (T-310). Ultra: summary line, then per failure `FAIL tests/test_a.py::test_x  tests/test_a.py:42`, the `E` lines (max 8), nothing else. A failure block names its test as pytest does: a class method is `Class.test_x`, matched to its node `tests/test_a.py::Class::test_x` in the verbose and the default forms (T-317).
**pytest default and `-q`** (T-306). Read when the run prints progress lines (`tests/test_a.py ..F.  [ 66%]`; `-q` prints `..F.  [100%]`, with no file names; `-x` prints none), or when `-q` ends with a final line that has no `====` (a collection error, no tests). Normal (T-310, rewrite.md entry 29): the original with each progress line's padding collapsed to one space and the percentage without its inner padding (`tests/test_a.py ..F. [66%]`), and: the `test session starts` banner is dropped; `=== X ===` becomes `== X`, `____ X ____` becomes `__ X`, and the final line loses its `====` padding (a separator is shortened only when pytest's 80-column line comes back from the short form, so a run at another width keeps its line); a blank line before a `__ X` header is dropped; a `FAILED`/`ERROR` short summary line is dropped only when a failure block above has its test name, a `file:line:` of the same file and an `E` line with the same message (a message cut short with `...`, a collection or setup error with no block, `--tb=no`, and the `-rxs` `SKIPPED`/`XFAIL` lines stay, and the section title stays while any line does); the `warnings.warn(...)` echo and the blank before it are dropped after a `file:line: XWarning:` block; `_ _ _ _` separators inside a traceback stay. The undo (`undo_normal`) gives back every separator; the banner, the echo with its blank, the blank before a block header and the dropped summary lines are not given back. Ultra: the final line as printed (`3 failed, 7 passed, 2 skipped in 0.05s`), then per failure `FAIL <node id>  line N` (N in the test's own file) and its assertion: the `E` text without pytest's `+  where` explanations, at most 8 lines; warnings are dropped. A run with `====` padding and no progress line (`-v`, a collection error, no tests) keeps the layout above.

**python -m unittest** (`python3 -m unittest`, `discover`, with or without `-v`; T-307, family `unittest`). Normal: the output as printed with the two separator kinds (70 `=`, 70 `-`) dropped, nothing else; the undo puts each back from its position (`=` before every `FAIL:`/`ERROR:` header, `-` after it, `-` before `Ran`). Ultra: `Ran N tests in T | OK|FAILED (...)`, then per failure or error `FAIL <name> (<class>)  <file>:<line>` (the last frame of the test's own module file, relative to the `discover -s` directory) and the exception line of its traceback. Output the tests printed, the dots and the `-v` lines are dropped in Ultra. A layout the parser does not know (a separator where the shape allows none, counts that disagree with the blocks) is not parsed and the generic path renders it.

**jest / vitest** (text and `--json`). Same shape as pytest: Normal groups passing test titles by file and `describe` path, keeps every failure block verbatim; Ultra: `ok: N | fail: M | 1.2s` plus per failure `FAIL path › describe › title`, the expect/received lines and the first stack frame in project code.

**npm test / npm run test / npm t / yarn test / pnpm test / bun run test** (T-308). The package manager's preamble names the script it ran; the output after it goes to that runner's family (jest, vitest, `node --test`) and nothing else changes. Normal: the preamble lines verbatim (`> demo@1.0.0 test`, `> jest`; yarn's `yarn run v1.x` and `$ jest`), then the runner's Normal; npm's own `npm error` lines at the end are kept. Ultra: `> demo@1.0.0 test | jest` (the script, with its environment assignment, `NODE_ENV=test jest`), then the runner's Ultra, then the first `npm error` line. A script whose runner has no family (`echo ok`, `mocha`, a spec reporter) is not this layout: its command keeps its old path.

**node --test** (TAP, the reporter node prints when its stdout is not a terminal; T-308). Normal: one line per test `ok N - name  DURms` (a suite's `type: 'suite'` folded after it), the `---`/`...` YAML frame dropped, the failure fields verbatim, a `# Subtest:` line dropped when the next line repeats its name, the footer verbatim. Ultra: `N tests | P pass | F fail | S skipped | T ms`, then per failing test `FAIL name  location` and its error text on one line. The footer must agree with the test lines or the run is not read. Locations are printed as node gives them (absolute paths).

**go test** (text and `-json`). Normal: `ok: N packages | fail: M`, per package `ok <pkg> 0.12s` grouped, failing tests with their full output verbatim. Ultra: summary + per failing test `FAIL pkg.TestName file.go:LINE` and the message lines (max 8).

**playwright / mocha / rspec / phpunit (later)**: same pattern; add when a fixture exists.

### 2.2 Build, typecheck, lint

**cargo build / check / clippy**. Normal: `build: crate vX | profile | 4.2s` then diagnostics grouped by file in compiler order, each diagnostic block verbatim (code frame, help text), `errors: N | warnings: M` footer. Dropped: `Compiling x`/`Downloaded x` lines are folded into `deps: 213 compiled` only when they carry no warning. Ultra success: `ok: built | warnings: 0 | 4.2s`; failure: `error: 2 | warn: 5` then one line per error `E0308 src/a.rs:12:5 mismatched types: expected u32, found &str`; warnings grouped by lint name with count and first location: `warn unused_variables x3 (src/a.rs:3)`. The time of the `Finished` line may be the minutes form `1m 05s` (T-304, `columns::is_elapsed`).

**tsc**. Normal: errors grouped by file, each `file(line,col): error TSxxxx: message` kept with continuation lines (indented explanations) verbatim; header `errors: N in M files`. Ultra: `error: N in M files` then per error `file:line TSxxxx message` (first line of the message only), capped at 30 with `+N more codes: TS2322 x5, ...`.

**eslint / biome / ruff / mypy / golangci-lint / rubocop**. Normal: grouped by file, every violation kept as `line:col rule message`; footer with counts. Ultra: `error: N | warn: M in K files` then violations grouped by rule: `no-unused-vars x7  src/a.ts:3, src/b.ts:9, ...` (first 5 locations), errors before warnings; auto-fixable hint kept as `fixable: N`.

**make / gcc / clang / gradle / mvn / xcodebuild**. Normal: drop pure progress lines only when they carry no file name; compiler diagnostics verbatim; footer `errors: N | warnings: M`. Ultra: success `ok: built | 12s`; failure: per error `file:line message` (compiler errors, `FAILED` task names, `BUILD FAILURE` reason), plus the last 10 lines.

**npm / pnpm / yarn / bun install, pip / uv / bundle install, docker build**. Normal: one summary line `installed: 142 packages | 3 added, 1 removed, 12 updated | 6s`, deprecation and vulnerability notices kept as `warn: ...` lines, the package list grouped `added: a@1.2, b@3.0`; errors verbatim. Ultra: `ok: install | +3 -1 ~12 | 6s`; failure: error lines with the failing package/step and the last 15 lines; `audit: 2 high` kept.

### 2.3 git

| command | Normal (lossless) | Ultra |
|---|---|---|
| `git status` | `branch: main (ahead 2, behind 1 of origin/main)` then sections `staged:`, `unstaged:`, `untracked:`, `conflicted:` each as `M path` lines (two-letter code kept, conflicted keeps UU/AA/DU...); the hint lines vanish | `main ↑2 ↓1 \| staged 3 \| unstaged 5 \| untracked 2` and the paths only for conflicted files; clean tree: `main clean` |
| `git log` | lossless (rewrite.md entries 8 and 13). One author and zone: `author <name> <email> \| tz <tz>` once on the first line, then per commit the full `<sha> [(decoration)] <date> <time>`, `Merge:`/`gpg:` lines verbatim, the message at two spaces (blank lines empty), and the `--stat` block verbatim after one blank line; the weekday is dropped (it follows from the date). More than one author and zone: an id table first (`a<n> <name> <email> \| tz <tz>`, numbered by first appearance), then each commit's hash line ends with its id (`... a<n>`), with no per-commit author line; the same layout otherwise. Order kept | `N commits <oldest>..<newest> \| <name> <count>, ...`, then one row per commit: short sha, ` M` for a merge, ` (decoration)`, subject. The newest 20 commits (`ULTRA_COMMITS`, T-302), then `+N older commit` (`+N older commits` from two; the header counts every commit, not only the 20 shown). Bodies, `--stat` blocks (`--stat` gives the same rows and cap) and `gpg:` lines are dropped; `-p` is not this family (`git_diff`, T-300); `Merge:` parent lines are dropped (only ` M` is kept). Never larger than Normal |
| `git diff` / `show` | `file  +12 -3` header per file, hunks verbatim (all context kept), binary notices kept; `git show`: the commit part in the `git log` layout (full hash, date, time, author and timezone, message at two spaces, blank lines kept; rewrite.md entry 14), then one blank line, then the file blocks; a tag's lines verbatim; a merge's `diff --cc` and two commits with patches stay on the generic pass | plain diff: per-file stat lines `src/a.rs +12 -3`; hunks only for files with at most 40 changed lines, in-order, 3 lines of context; `+N more files`. `git show`: `hash subject` per commit, then `src/a.rs +12 -3` per file with `(new file)`, `(deleted)` or `(renamed from X)`; no hunks; `+N more files`. A mode change as `mode.txt mode 100644->100755` (with `+N -N` after it when the content changed too). `git log -p` (any patch log) is read as `git show` for its Ultra; its Normal stays the generic lossless pass | Several commits (`git log -p -n 2`, `git show a b`): Ultra gives every commit its rows and file lines; Normal stays the generic pass (T-301 #8).
| `git branch` | `* main` (and `+ name` for a branch checked out in another worktree, read like the others), other names one per line, tracking info kept; `-v` / `-vv`: marker, name, one space, then the commit id and the rest of the line verbatim (the padding after the name is removed) | current branch + count + names (max 20) |
| `git stash list`, `git tag` | one line per entry, verbatim text | count + first 10 |
| `git blame` (rewrite.md entry 19) | a header `<hash> <author> <date> <time> <tz>` whenever the commit, author, date or zone changes, then `  N) code` per line (author padding removed, code verbatim, `^` kept); `-f`, `-e`, `-s`, `--porcelain`, `-t`, `--date` keep today's layout | `N lines \| by author: name count (first..last); ...` (line count, per-author counts and day range; hashes and code cut) |
| `git push/pull/fetch/commit/add/merge/rebase` | success: one line `pushed main -> origin/main abc1234..def5678` (ref, hashes, counts kept); conflicts and errors verbatim | `ok: pushed abc1234..def5678`; failure: the error lines only |

### 2.4 Listings and tables

| command | Normal | Ultra |
|---|---|---|
| `ls -l` / `ls -la` | `total 48K` kept; columns re-spaced to one space, the name column (last cell) copied byte-for-byte; `d`/`l` entries unchanged | dirs first, then files: `src/ (12)  Cargo.toml 1.2K  README.md 8K` (entries two spaces apart; ` \| ` when a name holds two spaces, one entry per line when a name holds both); a symlink as `name -> target` with no size (the link's own size is not the target's); `ls -R`: one line per directory as `dir: entries`; hidden files counted, max 40 entries then `+N` | A line the parser cannot read is kept verbatim in Ultra (T-301 #2).
| `find` | paths grouped by directory: `src/commands/` heading then leaf names | count + first 30 paths + the directories with most hits |
| `tree` | verbatim (already compact) | depth 2 + counts: `name/ (N)` (a name that already ends in `/`, as with `-F`, gets no second one); each entry indented by its depth, so it stays under its root; when the counts make it longer than the Normal, the Normal |
| `lsmod` (rewrite.md entry 31, T-315; the table is `Module Size Used by`, one module per line) | one space between the cells (the padding is the only loss); the used-by list is the last cell, byte for byte; a listing that does not split as the table (a row without its used-by cell, a header that is not `Module Size Used by`, no module row) keeps its old path | `N modules, T KiB` (the sizes summed, whole KiB); with 20 modules or fewer `all: name size, ...`; with more, `largest: name size, ...` (the ten largest, largest first) and `smallest: name size, ...` (the ten smallest; equal sizes keep the listing order) |
| `ps` (`aux`, `-ef`, `-f`, `-fp`, `-eLf`, `-o`, `-eo`; not the plain `PID TTY TIME CMD`) | runs of spaces collapsed on every row and the header, the command (COMMAND or CMD) byte for byte; a row with fewer cells than the header: the listing verbatim | `N processes \| kernel threads K (not listed) \| users`, the four largest users by process count; then the user processes: `aux` the top 10 by CPU as `pid user cpu mem command(40 chars)`, other forms the top 8 by %CPU or TIME as `pid user time command(60 chars)` (`-o pid,comm`: the first 8 rows); a kernel thread is a command starting with `[`, a zombie `[x] <defunct>` is a process | The command is cut to 60 characters, marked `…` (T-301 #3).
| `top -b` (rewrite.md entry 17; one frame; `-n2` and `-H` are refused, interactive `top` is not this layout) | the five summary lines and the blank line byte for byte (trailing spaces included); the header and each row: the 11 cells before COMMAND joined by one space, COMMAND byte for byte | one line `time up uptime \| load a b c \| N tasks[, R running][, S sleeping][, T stopped][, Z zombie] \| cpu P% idle \| mem U/T MiB \| swap U/T MiB` (zero task counts left out, decimal commas kept), then the processes above 0.1% CPU as `pid user %cpu %mem command` (the first 8 in top's order), or `no process above 0.1% cpu` |
| `mount` (rewrite.md entry 20; the listing only: every line `dev on dir type fs (opts)`, otherwise unchanged) | the header `# device dir fs options`, then each line as `dev dir fs opts` (the options between the parentheses byte for byte); exact undo: no padding is lost | `N mounts \| fs count, ...` (most first, ties in first-appearance order), then each block-device mount (`/dev/` but not `/dev/loop`) as `dev dir fs first-option`; pseudo filesystems counted, not listed; `\| no block devices` on the header when there is none |
| `docker inspect` / `docker container|network|volume|image inspect` (rewrite.md entry 32, T-313) | one space per indentation level (docker indents 4 per level); every other byte unchanged; a line whose indentation is not a multiple of four, output that is not one JSON document (a `-f` template, an error, a `[]` followed by an error), and podman (not routed) keep their old path | the JSON family's Ultra for `jq` on the same text (`array: 1 item` then the compact JSON) |
| `docker ps` / `images` / `volume ls` / `network ls` / `compose ps` (and `container ls`, `image ls`) | one TAB between the cells, cut at the header's positions; the table must rebuild exactly (a column is at least 10 wide, its widest cell + 3), else as it is | `docker ps`: `N running, M exited` (the others by the first word of their status, `Up` and compose's `running(N)` are running), then `name image status ports` per container, max 20; cut by display width (a CJK character takes two columns, as docker aligns); `images`: `N images`, then `repo:tag size`; `volume ls`: `N volumes`, each named volume as `driver name`, the 64-hex anonymous volumes counted as `+N anonymous volumes`; `network ls`: `N networks`, then `name driver scope` | Columns are measured in display width (a CJK character takes two); a table the layout cannot rebuild is kept as it is in Ultra too (T-301 #5, #10).
| `docker logs`, `kubectl logs`, `journalctl` (other formats than the default short one) | lines verbatim, ANSI/timestamps NOT touched, consecutive duplicates `line [xN]` | last 30 lines + every line matching error/warn/fatal/panic with its line number `L812:` |
| `journalctl` (default short format) | when every row shares its date and host: `# date <d> \| host <h>` once before the first row, then each row as `HH:MM:SS unit[pid]: message` (message byte for byte); otherwise as the row above; `-- ` separators pass through; `-o` other than `short` and `--no-hostname` are not this layout | the same Ultra as the row above |
| `kubectl get` (any padded table with a `NAME` header: pods, nodes, services, deployments, config maps, ingresses; events by their columns) | one TAB between the cells (a column is its widest cell + 3); a table that does not rebuild exactly is kept as it is | `N items`, the items not ready first (`READY` `x/y` short of total; a node, which has no READY, is ready when its STATUS is `Ready`), each as `[namespace/]name status restarts age` |
| `gh pr list` / other tables | column collapse, last cell verbatim | `N items`; name + status + restarts/age only; non-ready first |
| `env` | verbatim `KEY=value` lines (values may contain spaces) | count + keys only, secrets masked |
| `hostnamectl` / `lscpu` / `timedatectl` (no option) | `Key: value` lines: the indent and the padding after the colon go, one space follows the colon, the value byte for byte; a line without a colon: the listing as printed | `hostnamectl`: `host \| OS \| kernel \| arch`; `lscpu`: the eight keys (Architecture, CPU(s), Model name, Thread(s) per core, Core(s) per socket, Socket(s), CPU max MHz, L3 cache) as `Key: value`; `timedatectl`: `Time zone: <zone> \| System clock synchronized: <yes/no> \| NTP service: <state>` |
| `du` / `df` | `du`: verbatim, one space separator. `df` (`-h`, `-i`, `-T`, `-P`, `--output`): header and every row with runs of spaces collapsed to one, the last cell (`Mounted on`, may hold spaces) verbatim; a line with fewer cells than the header: the listing verbatim (generic) | `du`: largest 15 entries. `df` where the header has a size column (`Size`, `1K-blocks`, `1024-blocks`, `Inodes`) and a percent column (`Use%`, `IUse%`, `Capacity`) and every row has those cells (a `-` percent is accepted): `N filesystems`, then the 15 largest by size as `label size [used] percent` (label `Mounted on`, or `Filesystem` for `--output`; `df -i`, `-T`, `-P`, `--output` alike); other `df` tables: generic |
| `lsblk` (default, `-o`, `-l`; `-f` only when no row has an empty cell) | the NAME cell kept (tree prefix and tree characters), the other cells one space apart, the last cell (`MOUNTPOINT`) verbatim; a row with a blank middle cell (`lsblk -f` without a file system) or with too few cells: the listing as printed | header without `MAJ:MIN`, `RM`, `RO` (and `UUID`, `FSAVAIL`, `FSUSE%` in the `-f` table); the loop devices with their children as one line `N loop devices (snap images)`; the tree, sizes and mount points kept |
| `pip list` / `pip3 list` / `python -m pip list` / `uv pip list` (columns format) | cells joined by one space, last cell verbatim, the dashes line dropped only when the rows imply it exactly; a table that does not rebuild byte for byte is verbatim; `freeze` and `--format=json` not this layout | the Normal lines' head and tail (generic) |
| `dpkg -l` / `dpkg-query -l` (rewrite.md entry 24; `dpkg -s`, `-L`, ... are other outputs) | the legend and the dashed line dropped, the header as `# status name version architecture description`, one space between the cells, the description byte for byte; only when every row has its code and four more cells and rebuilds exactly from them (else as printed) | `N packages \| ii 5, un 4` (every state's count), then `name version` of the first 40 `ii` packages, then `+N more installed packages` when there are more; a package in another state than `ii`, `un`, `rc` is listed as `name version (state)` and never capped; `un` and `rc` are only counted |
| `apt list` (`--installed`, `--upgradable`, or a pattern; rewrite.md entry 30) | the template dropped: the WARNING line with the blank line before and after it, and `Listing...` (any other blank line stays); a header `/suites arch [state]` each time the suites, arch or state change, then `name version` per package in apt's order (an upgrade's `[upgradable from: x]` stays on its line); a line that is not a package line stays and ends the group; a listing whose package lines would not read back (a short line after a package, a line starting with `/`) is verbatim (generic) | `N packages \| automatic A, manual M, upgradable U` (the states that occur), then `name version` of the packages that are not automatic, the first 40 (an upgrade keeps `[upgradable from: x]`), then `+N more manual packages` (or `+N more packages` when some are not manual); other non-blank lines kept |

### 2.5 Search, files, network, data

| command | Normal | Ultra |
|---|---|---|
| `grep` / `rg` | grouped by file: `path` heading, then `line: text` lines; all matches kept | `N matches in M files` then per file `path: line, line, line` (first 5 lines numbers) and the first matching text for the top 10 files |
| `cat` / `head` / `tail` / `less` one file | verbatim file text | first 30 lines, line-numbered outline (headings/signatures), last 10 lines (as T-260) |
| `curl` / `wget` / `http` | status line + body verbatim; headers kept as `h: v` lines when `-i`/`-v` | status + content-type + size; JSON body: shape (keys, array length) and the first 3 items; HTML: title + text length |
| `lsof -i` (rewrite.md entry 16; `lsof` without `-i` is not this layout) | header and every row with runs of spaces collapsed to one, the eight leading cells as they are and NAME (`(ESTABLISHED)` and all) byte for byte; a row whose TYPE is not IPv4/IPv6, whose NODE is not TCP/UDP, or whose PID is not digits (an empty SIZE/OFF or NODE cell shifts the cells): the whole listing as it is, and Ultra then the generic renderer | `N sockets \| ESTABLISHED a, LISTEN b, UDP c` (most first; a UDP row counts as `UDP`), then with listeners: `by process: cmd n, ...` (the five busiest), `listening:`, then `pid command address` per LISTEN socket, capped at 10; with no listener: one line `N sockets \| state counts \| cmd n, ... \| no listeners`; no row: `0 sockets \| no listeners` |
| `jq` / JSON arrays | uniform arrays as TOON table (lossless); other JSON verbatim | shape: top-level keys with types and counts, first 3 items |
| `terraform` `version`, `init`, `validate`, `fmt -check`, `plan`, `apply`, `destroy`, `output`, `state list`, `show` (rewrite.md entry 22; `version -json`, `workspace`, `providers`, `graph`, `console` and `plan -json` are not this layout) | one line per resource `create addr: k=value ...` / `update addr: k: old -> new, ...` / `replace addr (forces replacement: k \| as requested): ...` / `destroy addr: ...` (a `(because ...)` reason kept); `Plan:` footer, `Changes to Outputs:`, `Outputs:`, the apply steps `created addr [id=...] Ns (still creating xN)`, `Apply complete!`; `version` on one line with the newer release and the URL; `init` keeps the provider lines and the status line, drops the hint paragraphs; `fmt` keeps the diff; `show` one line per resource; errors whole without blank lines | `Plan: ... \| create a, b \| update c \| outputs: name` (addresses per action, capped at 10 with `(+N more)`); `Apply complete: ... \| outputs: name = value`; `Destroy complete: N destroyed`; `N resources: a, b` for state list and show; `init ok \| providers: ...`; `fmt: N files need formatting: f (+a -d)`; a failure is one line `error file:line: title: message` (the code excerpt cut); `no changes`; `valid`; `output` unchanged |
| `gh` / `aws` / `gcloud` / `az` JSON | TOON for uniform arrays, otherwise verbatim | same shape rule as JSON above |
| `helm`, `systemctl status`, `ping`, `rsync`, others in the built-in DSL pack | StripAnsi only | the DSL pack rules (they are Ultra-only filters) |

### 2.6 Chained commands with echo markers (T-316, rewrite.md entry 33)

A chain that prints a marker before each command (`echo '== status'; git status; echo '== log'; git log -n 5`) is split at its markers (`src/chain.rs`). Rules:

1. The chain is joined by `;`, `&&` or newlines. Each real command is preceded by an `echo` or `printf` of a literal text: quotes allowed (a `;`, `&&`, `|`, `#` or a quote inside the quotes is text); an unquoted `echo` word joins its words with one space; a `printf` format ends in `\n` and has no `%` or other escape. Not a marker: `-e`/`-n` or any option, a variable, a glob, a brace, a tilde, a redirect, a pipe, a command substitution. A state statement (`cd`, `export`, `NAME=value`, the same rule as `filter::is_state_statement`) may sit anywhere and prints nothing. A real command before the first marker, a marker with no command after it, and two markers in a row are not handled.
2. Not handled at all: `||`, a background `&`, a comment `#`, a heredoc, a subshell `(`/`)`, a compound (`for`, `while`, `if`, `case`, `{`), an unbalanced quote, a chain without any marker.
3. Each marker must be a whole output line, printed in command order, exactly once. A marker repeated (also by the command's own output), out of order or missing gives the output as it was, except that a chain joined only by `&&` may stop early (a failed command): the sections found are rendered and the last of them runs to the end of the output. Lines before the first marker stay. CRLF output does not match a marker (the `\r` is part of the line), and a section that does not end in a newline puts its marker on the line before (not a marker line): not split. In a stopped-early `&&` chain, a marker still to come that is glued to the end of a line (the line before had no final newline, so the marker did print) also gives the output as it was: the split is not trusted.
4. Each section is `filter::compress` for its own command, in the mode of the run: exactly what `squeez filter` gives for that command alone (a section with no family, a pipe or a redirect gets what a command without a family gets). The marker lines are printed as they were.
5. The sections are used only when the whole result is no larger than the output rendered as one command in the same mode (`filter::compress_whole_command`, today's rendering): a per-section Ultra cut can be larger than one cut of the whole. On the local transcripts (T-316, S6) the sections are used for every split Normal rendering and for 114 of the 241 Ultra ones; in Normal they are 0.3% smaller, in Ultra 1.4% smaller than today.
6. The command is never changed. Auto mode, the header and the accounting key use `filter::dispatch_name(cmd)`, as for every command (section 2.7): the program of the one output-producing statement of the chain, or `generic` when two or more statements print (T-336; before, the first statement's `echo`).

### 2.7 Compound commands and pipelines (T-336)

The output of a command is named for one of its statements (`filter::target`, `src/filter.rs`). The splitting is `crate::chain::dispatch_statements`, the same scanner as section 2.6 (the chain parser itself still rejects `||` and comments): quoted text is one word, `;`, a newline and `&&` end a statement, `|` ends a pipeline stage, and `$(…)` and backticks are one word, so a separator inside them splits nothing.

1. A state statement (`cd`, `export`, `set`, `NAME=value`) prints nothing. A literal `echo` or `printf` prints text the command wrote, not what a program produced. `true`, `:` and `exit` print nothing. None of them decides the program of the output.
2. One output-producing statement: it is named by its last pipeline stage when that stage is in `PIPELINE_FINAL_SAFE` (`cd pkg && cargo build 2>&1 | grep error` is a `grep`), else by the statement itself (`cargo test; echo done` is `cargo`). A `|` in quotes or in `$(…)` is text: `demo show 'a | head -2'` is `demo`.
3. Two or more output-producing statements (`ls; demo wait`, `x | head -2; y`, `x | tail -1 && y`, a newline between commands): a compound. It gets no family and no handler from any of them. Normal is the lossless pass. Ultra is the generic renderer (first and last lines, failure lines with context, the `... +N lines` marker), so the last line of the output stays. A filter-DSL rule for the exact command still applies. Its `dispatch_name` is `generic`.
4. `||` joins its statements: `cargo test || echo failed` has one producer and keeps `cargo`; `cargo test || cargo build` has two and is a compound. A comment runs from a `#` that starts a word to the end of its line (`git status  # tree` is a `git`); `a#b` and quoted `#` are text.
5. A construct the splitter does not handle (a background `&`, a subshell or process substitution `(`, a heredoc, an unbalanced quote) is a compound: no statement's program names the output. A command with a subshell therefore loses its family (`(cd pkg && cargo test)` is rendered by the generic renderer in Ultra, and losslessly in Normal) rather than a line-dropping handler being picked from part of the command. Loops and `if` are compounds by their statements (`for`, `do`, `done` each count as a producer).


## 3. Failure information (what "necessary" means in Ultra)

For every failing unit (test, compile error, lint error, failed task) Ultra keeps, in this order: id (test path / error code / rule), location `file:line(:col)`, the message (first line plus up to 7 more lines of the assertion/expected-actual/diagnostic text), and for stack traces only the first frame inside the project. Everything else (passing items, banners, progress, backtrace noise, timings of passing items) is dropped. When a failure has more than 12 lines of output, Ultra keeps the first 12 and the retrieve key gives the rest.

## 4. Generic fallback (unknown command or unparsable output)

- Normal: the existing lossless pass (ANSI strip, last-CR segment, trailing whitespace, spinner-only lines, consecutive identical lines `[xN]`). Nothing else.
- Ultra: `N lines` header (already in the one-line header) + the first 10 lines + every line matching `error|fail|fatal|panic|exception|traceback|warning` (case-insensitive) with 1 line of context, prefixed `L<n>:`, max 40 + the last 10 lines. Every gap between kept lines is printed as `... +N lines` (the number of lines skipped; one place, `src/rewrite/generic.rs`). Replaces the old JSON summary envelope, head/tail caps, grouping and relevance top-N for unknown commands.

## 5. Removal list (after the families land)

Delete from Ultra and Normal paths: `strategies/{truncation,grouping,dedup,log_template,success_collapse}` for command output, `context/summarize.rs` JSON envelope, lossy reporters (`reporters/*` caps), handler modules whose behaviour is replaced (`git.rs`, `package_mgr.rs`, `test_runner.rs`, `typescript.rs`, `build.rs`, `docker.rs`, `fs.rs` listing branches, `text_proc.rs`, `runtime.rs`, `network.rs`, `cloud.rs`, `data_tool.rs`, ...), unused config keys (`max_lines`, `git_*_max_*`, `find_max_results`, `summarize_threshold_lines`, `dedup_min`, ...). Keep: stash/retrieve, single-file view, TOON, image_diet, flag forcing, the header, advisories.

## 6. Decisions (architect, no open questions)

- Zero counters are dropped (except `ok`/`fail`).
- Every count in an Ultra is written by `columns::counted` (`1 line`, `3 lines`), and every cut of a text is marked `…` by `columns::elide` (T-301 #3, #11).
- Test names are regrouped by module and sorted; `git log`, diffs and build diagnostics keep their order.
- Ultra success is ONE line; Ultra failure shows only what is needed to fix.
- Failure text in Normal is verbatim and complete; in Ultra it is capped at 12 lines per failure and retrievable by key.
- Order of work: framework first, then the families in parallel, then the removal.
