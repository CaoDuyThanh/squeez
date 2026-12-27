# CLAUDE.md

Guidance for Claude Code working in this repo.

## Commands

```bash
cargo test                        # all unit tests; `cargo test <name>` for one
cargo build --release
bash build.sh                     # build + install to ~/.claude/squeez/bin/ + register hooks
                                  # SQUEEZ_HOSTS=claude-code limits which host adapters register
bash bench/run.sh                 # filter-mode benchmarks
python3 bench/verify_tokens.py    # real-tokenizer check (tiktoken cl100k_base) vs chars/4
bash bench/sweep.sh               # live sweep: real local commands through `squeez filter` in both modes; flags EMPTY / SAME-AS-RAW / ULTRA>NORMAL
./target/release/squeez benchmark [--json|--baseline|--efficiency-proof]
```

No Makefile — tooling is Cargo-native.

## Hard constraints

- **Zero runtime dependencies.** `Cargo.toml` lists only `libc` (Unix signal forwarding). Binary size and CI reproducibility depend on stdlib-only builds.
- **`squeez setup` must never shell out to an interpreter.** It used `python3 -c` until that broke setup on machines without `python3` on PATH, notably Windows (#190). Use `src/hosts/settings_json.rs` (pure Rust on `json_util`).
- **Every commit needs DCO sign-off** — CI enforces via `check-signoff`: `git commit -s -m "feat(scope): description"`.
- **No duplicated code.** Before writing a helper, search for an existing one (drspec `search`, else grep) and reuse it: table cells and column collapse live in `src/rewrite/columns.rs`, git header/hash/date helpers in `src/rewrite/git_common.rs`, the generic fallback in `src/rewrite/generic.rs`, shared lint rendering in `src/rewrite/eslint.rs`. A second copy of a helper (space collapse, cell split, short hash, weekday, path shortening, count formatting) is a review rejection: move the shared part to the shared module, keep family code to what is specific to the command. A new family adds a parser and two renderers, nothing else.

## Architecture

Hook-based bash-output compressor for seven CLI agent hosts (Claude Code, Copilot CLI, OpenCode, Gemini CLI, Codex CLI, Pi, Hermes). Intercepts tool invocations and compresses output before the model sees it.

Claude Code hooks: PreToolUse → wrap / budget / prompt-compress / **agent-spawn ceiling**; SessionStart → init; PostToolUse → track-result + `updatedToolOutput` rewrite; SubagentStop → feed sub-agent output into SessionContext + release a spawn slot. No compaction hooks: squeez is stateless with respect to `/compact`.

**Pipeline** (per invocation, `src/filter.rs::compress`): a rewriter for the command's family renders first, in both modes (`src/rewrite/`, `render_command`; falls back to the generic renderer when its parse fails). A command with no family: Normal → `strategies::normal::apply` (ANSI, last CR segment, trailing whitespace, spinner-only drop, repeats → `line  [×N]`); Ultra → filter-DSL rule, then the remaining handler, then `rewrite::generic::render` (first 10 lines, failure lines with `L<n>:` context up to 40, last 10). Spec: `docs/command-formats.md`. `strategies/{dedup,truncation,log_template,grouping,smart_filter}` now serve only the remaining handlers. **`mode = auto` "other" calls** (T-427): a command with no family and no filter-DSL rule (`filter::is_other`: a chain, a loop, `sed -n 1,5p f`, an unknown program) draws no level. It runs the Normal pass (`filter::compress`, chain sections included), and `generic::shrink_lines` cuts that to the learned share of the raw bytes (key `other`; `shrink_start` 0.20, learned within `shrink_min`–`shrink_max` 0.05–0.50) when it is above the share. A cut that drops lines is stashed under that key like an Ultra stash. A command with a filter-DSL rule keeps its own key and coin flip.

**Rewriter dispatch:** `src/rewrite/mod.rs::for_command` picks a family from the `FAMILIES` registry; `extract_name()` strips wrappers (npx, bunx, pnpm exec, yarn exec) first. To add a family: implement `Rewriter` in `src/rewrite/`, register it in `FAMILIES`, document it in `docs/command-formats.md`. **Handler dispatch (Ultra only, commands with no family):** `src/filter.rs` `detect` picks one of the remaining handlers in `src/commands/` (git, docker, package_mgr, build, fs, text_proc, data_tool, cloud, network, playwright, wrangler, database, runtime, next_build). To add one: implement in `src/commands/`, register in `src/commands/mod.rs`, add a dispatch arm in `src/filter.rs`.

**Legacy handlers still in use** (Ultra only, and only when no rewriter matches; `src/filter.rs::detect`; Normal never runs a handler): `GitHandler` (git); `DockerHandler` (docker, docker-compose, podman); `PackageMgrHandler` (npm, pnpm, yarn, bun, cargo); `BuildHandler` (make, cmake, gradle, mvn, xcodebuild); `NextBuildHandler` (next, vite, turbo, in some forms); `PlaywrightHandler`; `WranglerHandler`; `CloudHandler` (kubectl, gh, aws, gcloud, az); `DatabaseHandler` (psql, prisma, mysql, drizzle-kit); `NetworkHandler` (curl, wget, http); `RuntimeHandler` (node, python, python3, ruby); `FsHandler` (find, ls, du, ps, env, lsof, netstat, cat, head, tail, less, more, bat, bfs); `TextProcHandler` (ugrep, grep, rg, awk, sed); `DataToolHandler` (jq, yq, terraform, tofu, helm, pulumi). `go` and `monitor` fall to the generic renderer.

**Host adapters** (`src/hosts/`): one per CLI implementing `HostAdapter`. `squeez setup` iterates `all_hosts()` + `is_installed()`. `HostCaps` bitflags declare native support; Claude/Copilot/OpenCode get `BUDGET_HARD`, Gemini/Codex `BUDGET_SOFT`.

**Context engine** (`src/context/`) — cross-call awareness over 16 recent invocations:

| Module | Role |
|---|---|
| `cache.rs` | seen outputs/paths/errors; session-long skill + file-read dedup; `dedup_floor_call` fences sources from an earlier session. State is per host session (`sessions/ctx/<id>.json`, id from Claude hook payloads / `init` / `wrap --session` / `SQUEEZ_SESSION`), else the global `context.json`; read-modify-write goes through `SessionContext::update` (advisory lock, fail-open). Also holds `last_model`. |
| `factsheet.rs` | exact-identifier extraction; 16 facts / 256 chars budget |
| `intensity.rs` | Full (×0.6) < `ultra_trigger_pct` of budget, else Ultra (×0.3). Budget honors `context_window_tokens` when pinned — **a pin above the real window makes Ultra unreachable** |
| `transcript.rs` | tail-reads host transcript for real `usage` → `real_ctx_tokens` |
| `retrieve.rs` | content-addressed stash; `origins.tsv` maps blob → handler so a first `squeez_retrieve` credits that handler (`HandlerStats.retrieves` → one intensity level lighter) |
| `hash.rs` | FNV-1a-64, streamed bottom-k `shingle_minhash()` (keep bit-identical: persisted), `jaccard()` |

Guards: identical image payloads dedup session-long; oversized MCP images are downscaled by `commands/image_diet.rs` via `sips`/ImageMagick (fail-open); MCP text results are dedup-only; fuzzy dedup suppressed on first re-read after a Write (needs compress-output before track-result in `posttooluse.sh`); repeated quota errors and oversized sub-agent returns queue `[squeez: …]` warnings.

**Hot path is linear**: score/hash each line once, never in a sort comparator. Context Vecs are capped ≤256, so linear scans are fine. Prove perf with `squeez benchmark --json` base vs branch, several runs.

### Key files

| File | Role |
|---|---|
| `src/commands/wrap/mod.rs` | orchestrator: spawn, capture, compress, inject header |
| `src/commands/hook/` | every host hook's logic (`squeez hook <event>`): Claude pre/post in `mod.rs`, Copilot/Codex/Gemini in `shell.rs`, SubagentStop + settings check in `lifecycle.rs`, `statusline.rs`. `hooks/*.sh` only resolve the binary — **no hook may call an interpreter** (`no_hook_script_runs_python`) |
| `src/commands/compress_md/` | markdown compressor; `locale.rs` + `locales/{en,pt_br}.rs`; select via `lang=` / `--lang` |
| `src/commands/init.rs` | session start; delegates memory injection to `HostAdapter.inject_memory()` |
| `src/hosts/settings_json.rs` | shared JSON settings patcher: safe load, atomic write with `.bak`, idempotent hook add/strip |
| `src/commands/benchmark.rs` | 46-scenario suite; `--efficiency-proof` reports cache-aware effective costs |
| `src/config.rs` | config + `~/.claude/squeez/config.ini` parser; all fields defaulted |
| `src/tokens.rs` | zero-dep estimates: `estimate`, `estimate_scaled`, `classify` + `estimate_classed` |
| `src/session.rs` | token accounting; JSONL event log in `~/.claude/squeez/sessions/` |
| `src/commands/mcp_server.rs` | JSON-RPC 2.0 MCP server over stdio; 18 read-only tools |
| `src/commands/protocol.rs` | auto-teach payload; `full_payload()` returns ~2.4 KB |
| `src/commands/hook/canary.rs` | host-contract canary: payload missing expected fields → `[squeez: host payload changed]` + `host_mismatch.log` (read by `doctor`) |
| `src/commands/{receipt,export,gateway_sim}.rs` | `squeez receipt` (savings in USD/windows), `squeez export` (content-free JSON/OTLP), `squeez gateway-sim` (read-only transcript replay) |
| `src/commands/{discover_suggest,filter_packs}.rs` | `discover --suggest` rule induction; `squeez filters add/list/remove` packs in `filters.d/` (test-gated) |
| `src/economy/budget_advisor.rs` | PreToolUse advisory before an expensive program in a nearly full window; recorded to `sessions/advisories.jsonl`, never injected into context |
| `src/rewrite/columns.rs` | shared table helpers for rewrite families: `split_fields`, `header_columns`, `cell_at`, `display_width`, `tab_layout`, `column_collapse`, the count and marker helpers `counted`, `more_counted`, `more_marker`, the checks `is_seconds`, `is_clock`, `is_iso_date`, `is_digits` |
| `src/rewrite/git_common.rs` | git helpers shared by the git families: subcommand detection, `short` hash, hex ids, patch-log detection |
| `src/rewrite/generic.rs` | generic fallback renderer: first and last lines, failure context, the `... +N lines` marker; the failure cut sizes `ULTRA_MESSAGE_LINES` and `ULTRA_TAIL_LINES` that the build and test families share |
| `src/rewrite/eslint.rs` | shared lint rendering for the eslint-style families |
| `src/rewrite/paths.rs` | command-word program names (`base_name`, `is_program`, used by every family's `matches`) and the directory a file list shares (`common_dir`, eslint and grep) |
| `src/rewrite/testutil.rs` | `#[cfg(test)]` helpers for rewrite unit tests (`v`, `text_lines`) |
| `src/strategies/normal.rs` | Normal mode lossless pass; `clean_lines` for the parsers and `bytes`, the size every never-larger guard measures |
| `tests/common/mod.rs` | `text_lines`: the lines of a captured text, for the integration tests |
| `tests/common/rewrite.rs` | shared golden and oracle helpers for the rewrite integration tests (`raw_case`, `assert_golden`, `assert_never_larger`, …) |

### Tests

Integration tests are built as a few programs, not one per file (each program links its own copy of squeez and its debug info):

- `tests/it/` — the default. One module per strategy, handler, family and host adapter, run in parallel threads of one process. A test here must not change the process environment or working directory; set variables on a child process instead (`Command::env`).
- `tests/env/` — tests that do change them (e.g. `test_mcp_server.rs`, `test_hosts_{registry,opencode,gemini,codex}.rs`). Every test there starts with `let _env = common::env_lock();`, which serializes them and restores the variables and directory afterwards.
- `tests/test_session_key_wrap.rs` — alone, because the session key is a process-wide value that can be set only once.

**A new file does not run until it is declared**: add `mod test_x;` to that directory's `main.rs`. Run one file with `cargo test --test it test_x::` (or `--test env`). `tests/common/` is declared in each `main.rs` only; modules reach it with `use crate::common;`. Benchmark fixtures in `bench/fixtures/` (capture: `bash bench/capture.sh`).

A test that writes a script and runs it, or writes to a child's stdin, uses `tests/common/spawn.rs` (`write_executable`, `output_retrying_busy`, `write_stdin`): a busy exec (ETXTBSY) is retried there and a broken pipe (EPIPE) is not an error, so no test carries its own copy.

**Table-driven cases: `tests/testcase.csv`.** One case per row, checked by `tests/it/test_testcase_csv.rs`: each row runs as `squeez filter "<command>" < original` in Normal and in Ultra, and both outputs must equal the cells byte for byte. Header `name,command,flag,original,normal,ultra` (six columns, nothing more):
- `name`: unique case id, used in failure messages (required)
- `command`: the command line, as passed to `squeez filter` (selects the family) (required)
- `flag`: optional config overrides for both modes, `key=value;key=value`, same keys as config.ini, applied over the defaults. Empty means defaults. The mode comes from the column, not from `flag`.
- `original`: the raw command output, byte for byte (required)
- `normal` / `ultra`: the exact expected output of each mode (required)

RFC 4180 CSV: quote fields holding `,`, `"` or a newline; `"` is written `""`; line ends are LF (a CR outside quotes is an error). Expected cells are edited by hand; there is no auto-update. Run one subset with `SQUEEZ_CASE_FILTER=<substring>` (rows whose command contains it; matching nothing is an error).

Workflow for a Normal/Ultra layout: confirm its entry in `rewrite.md` (repo root), implement the family, then move the case into `tests/testcase.csv` and remove the entry from `rewrite.md`.

### Release

curl (local build), npm (pre-built download), cargo install. Release workflow builds universal macOS (lipo), Linux x86_64/aarch64 musl, Windows MSVC on tag push.
