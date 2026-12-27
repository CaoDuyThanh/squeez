# Changelog

All notable changes to this project will be documented in this file.

- **Added** - for new features.
- **Changed** - for changes in existing functionality.
- **Fixed** - for bug fixes.

This project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [2.1.0]

### Added
- Auto mode "other" category: commands with no layout family share one key and are never Ultra
- "Other" calls run Normal, then are cut to a learned share of the raw bytes
- The share learns like Ultra: kept stash raises it, a retrieve decays it
- Config keys `shrink_start`, `shrink_min`, `shrink_max` (0.20 / 0.05 / 0.50)
- `generic::shrink_to_target`: drops lowest-relevance lines, keeps edges and failures, `... +N lines` markers
- `filter::has_family` and `filter::is_other`; a command with a filter-DSL rule is not "other"
- `squeez doctor` and the stats tool show the "other" shrink target
- Shared test helpers `tests/common/{tmp,spawn}.rs`

### Changed
- A cut "other" call is stashed, so `squeez_retrieve` returns the original
- `auto_mode.tsv` gains a family column; old files load, old family-less keys are hidden
- Integration tests merged into `tests/it/` and `tests/env/`
- Dev builds use `debug = "line-tables-only"`
- CI runs `cargo test --test it test_wrap_process::`
- CI and PR template no longer run `bench/run_context.sh`
- CLAUDE.md, CONTRIBUTING.md and rewrite.md describe the new test layout

### Fixed
- A shrunk code output counted as more tokens than its input; both now use the input's content class
- Dead `summarize_triggers` counter removed from session state, stats and MCP tool text
- Stray `tests/golden/rewrite/cargo_test/{fail,ok,…}` directory removed

## [2.0.0]

Rewritten around two explicit modes, **Normal** (lossless) and **Ultra** (lossy). Older release notes were dropped; the base features below are what 1.x built.

### Base features (from 1.x)
- Bash-output compressor for 7 hosts: Claude Code, Copilot CLI, OpenCode, Gemini CLI, Codex CLI, Pi, Hermes
- Hooks: PreToolUse wrap, SessionStart init, PostToolUse rewrite, SubagentStop
- Command handlers: git, docker, npm/pnpm/yarn/cargo, build tools, cloud CLIs, curl, runtimes, fs, grep, jq/terraform/helm
- Generic pipeline: ANSI/spinner strip, dedup, log templates, relevance truncation
- Stash and `squeez_retrieve`: recover any compressed original
- MCP server with read-only tools
- Session context: per-session state, factsheets, transcript-based token usage
- Filter DSL, installable filter packs, `discover --suggest`
- Net-win gate: never emit a compression that is larger than the raw output
- Token accounting, `receipt`, `export`, `gateway-sim`, `doctor`, `benchmark`
- Budget advisor, agent-spawn ceiling, burst/quota/sensitive-path warnings
- Prompt and markdown compression (`compress-md`, en and pt_br), persona and focus modes
- Image downscaling for MCP results
- Zero runtime dependencies, one static binary; `setup` never shells out

### Added
- Mode `normal` (default), `ultra`, `auto` in config; set only by config, never by context usage
- Normal: lossless; no truncation, summary or grouping; repeats become `line  [×N]`
- Auto mode: learns per command from retrieve history how often Ultra is safe
- Rewrite engine `src/rewrite/`: per-family parser plus Normal and Ultra renderers
- ~60 families: git, cargo, pytest, jest, vitest, go, eslint, tsc, docker, kubectl, terraform, npm, pip, ps, ls, grep and more
- Shared helpers: columns, git_common, generic fallback, eslint lint rendering
- Generic fallback renderer: first 10 lines, failures with context, last 10
- Chained `echo '== x'; cmd` commands render each section on its own
- Single-file Ultra view for `cat`/`head`/`tail`/`bat`: head, outline, tail
- `squeez status`: advisories for the person to read
- `squeez retrieve` and `squeez stash-search`: Bash fallback for the MCP tools
- Advisories go to `sessions/advisories.jsonl` and never into model context
- Table-driven cases in `tests/testcase.csv`, golden fixtures, `bench/sweep.sh`
- `docs/command-formats.md` spec for every layout

### Changed
- `wrap` split into `commands/wrap/{mod,spawn,shell,extract}.rs`
- Old `lite`/`full` mode values now read as `normal`
- Intensity scaling no longer picks the mode
- Statusline is built into the binary, not `scripts/statusline.sh`
- TOON encoder reworked
- Normal keeps timestamps and hints that `smart_filter` used to strip

### Removed
- Cross-call redundancy dedup, read-diff, summarize (>300 lines)
- Success collapse (`ok <cmd>` lines)
- PreCompact and PostCompact hooks; squeez is stateless across `/compact`
- Old `reporters/`, `test_runner`, `typescript` and `generic` handlers, replaced by rewriters
- Config keys for redundancy, summarize, read-diff, amplification, success collapse, `show_header`

[Unreleased]: https://github.com/claudioemmanuel/squeez/compare/v1.50.0...HEAD
