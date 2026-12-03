# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
