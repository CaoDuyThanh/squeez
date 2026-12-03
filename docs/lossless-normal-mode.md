# Lossless "normal" mode: design (T-243)

Status: design only. No source changes. Implementation is T-244.

Measurements: `bench/normal_proxy.py`, tokens = cl100k_base (tiktoken), over `bench/fixtures/`. "current" = `squeez filter <hint>` with the default config, which applies no intensity scaling and includes the one-line `# squeez` header. Full scales limits by ×0.6, so today's Full compresses more than the "current" column shows.

## 1. Modes (decided)

| mode | contract |
|---|---|
| `normal` | Lossless. Drops no fact. Only the shortest representation of what is there. Never truncates, summarises, groups or collapses non-consecutive lines. Never emits `[collapsed]`, `[grouped]`, `kept N of M by relevance` or `[... N lines truncated]`. Huge outputs go in full. |
| `ultra` | May lose information. Today's behaviour, at every current intensity. |
| `auto` | Learned per-command probability from retrieve history (T-245). |

Context-window usage never selects or forces a mode. Today `context/intensity.rs` scales limits by pressure (Full ×0.6, Ultra ×0.3, `scale()` at lines 239-267). T-244 removes that from the mode decision.

## 2. What is lossy today, at every intensity

These are defects in the current Ultra path, found while auditing. Several are bugs even for Ultra; they should be fixed regardless of the mode work.

| id | where | loss |
|---|---|---|
| F1 | `git.rs:18-20` + `strategies/grouping.rs` | Long-form `git status` (the default) is grouped by directory. Observed: `./  4 modified`. File names are gone. |
| F2 | `git.rs:18-20` | `git show` and `git branch` take the same grouping branch as status. Show output is a diff, so it is cut and grouped. |
| F3 | `filter.rs:80-86` → `package_mgr.rs:8-12` | `cargo build` (non-test) routes to the package-manager handler: `dedup(2)`, then keep the last 50 lines. Early errors are lost. |
| F4 | `build.rs:13-59, 73-83` | xcodebuild success output drops `Compile*`, `Ld`, `CodeSign`… These lines say what was compiled. Fixture: 2146 → 18 tokens (−99%). |
| F5 | `strategies/smart_filter.rs:3-17, 79-89` | Runs for every handler. Strips `[timestamp]` prefixes and `hint:`, `npm notice`, vite and `node_modules` lines. Timestamps and hints are facts. |
| F6 | `network.rs:35-38` | Drops every `< ` header line of `curl -v` except status lines. |
| F7 | `runtime.rs:10-17` | Drops `at internal/` frames and keeps head 50. Tracebacks end at the bottom, so they are cut. |
| F8 | `assets/filters_builtin.ini` | DSL rules strip lines by content and cap with `max_lines`. `systemctl status`: 1362 → 48 tokens. |
| F9 | `strategies/dedup.rs:3-21` | Collapses non-consecutive duplicates into the first occurrence. Positions are lost. |
| F10 | `commands/text_proc.rs:23-43` | Groups a file with ≥5 grep matches into `file: N matches`. The matches are lost. |
| F11 | `wrap.rs` (pre-handler), `context/summarize.rs:116-130` | Output over 300 lines is replaced by a ≤40-line summary. Ultra uses the structured form. |
| F12 | `fs.rs` `NOISY_ENV_PREFIXES` | `env` drops `PATH=`, `LS_COLORS=`… `PATH` is a fact. |
| F13 | `strategies/success_collapse.rs` | A successful run becomes one `ok …` line. The output is dropped. The original is stashed and keyed (T-242), so it is recoverable, but the model still loses the inline detail. |
| F14 | `reporters/git_status.rs` (`MAX_PATHS`) | Porcelain status lists paths up to a cap, then a count. The overflow paths are lost. |

## 3. Repeat collapsing (acceptance item 4)

| mechanism | normal | ultra | why |
|---|---|---|---|
| consecutive identical run → `line  [×N]` (N ≥ 3, tag cheaper than the run) | **allowed** (new) | allowed | Position and value kept. The run is the same line N times. |
| `dedup::apply` (non-consecutive → first occurrence) | **not allowed** | allowed | Positions and interleaving are lost (F9). |
| `log_template` (variable tokens → `{}`) | **not allowed** | allowed | The varying values are lost. |
| `grouping::group_files_by_dir`, `text_proc` `N matches` | **not allowed** | allowed | Names are lost (F1, F10). |
| `success_collapse` | **not allowed** | allowed | The output is dropped (F13). |
| `summarize` (>300 lines) | **not allowed** | allowed | Replaces the output (F11). |
| `truncation` head/tail/relevance | **not allowed** | allowed | Cuts lines. |
| `smart_filter`: ANSI, CR, spinner frames | **allowed** | allowed | Content-free rendering. |
| `smart_filter`: progress bars, timestamps, npm/vite/hint/node_modules noise | **not allowed** | allowed | Timestamps and hints are facts. Progress bars are transient, but kept out of normal to be conservative (open question Q2). |
| cross-call `identical to call N` | open (Q1) | allowed | Pointer to an earlier output in the same session. |

Normal must never emit `[collapsed]`, `[grouped]`, `kept N of M by relevance` or `[... N lines truncated]`. Those tags exist only where information was lost.

## 4. One row per command family

Families are the dispatch arms in `filter.rs:66-135`, the reporters (`reporters/mod.rs:17-25`), and the DSL pack. "Example" uses the fixture numbers from §5; "no fixture" means not measured.

| # | family (commands) | today: code and what is lost | normal (lossless) transform | ultra adds | example (tokens) | normal saving / risk |
|---|---|---|---|---|---|---|
| 1 | git log | `git.rs:12-14`: head `git_log_max_commits` (20) | raw, ANSI/CR stripped. No lossless shorter form without rewriting the command. | head 20 commits | 2886 → 867 today (70%); normal 2886 (0%) | ≈ raw. Honest: log is already dense. |
| 2 | git diff (and `show` with a diff) | `git.rs:15-17`: head `git_diff_max_lines` (150) | raw. Patch headers (`index a..b`, `@@`) are needed to apply. | head 150 | 551 → 333 (40%); normal 545 (2%); +spaces 526 (5%) | ≈ raw. Hunks must stay whole. |
| 3 | git status, long form (default) | `git.rs:19-20`: grouping → `./ 4 modified` (F1) | keep every path; drop the boilerplate hint lines ("use git restore…"); no cap | grouping by dir | 55 → 17 (70%, names lost); normal 55 (0%) | small. Risk: each dropped boilerplate line must be verified as a non-fact. |
| 4 | git status, porcelain | `reporters/git_status.rs`: paths up to `MAX_PATHS`, then a count (F14) | same reporter, no cap | cap | no fixture | overflow paths kept. |
| 5 | git branch, git show (non-diff) | `git.rs:18-20`: grouping + head 60 (F2) | raw, ANSI stripped | grouping | no fixture | Fixing the grouping is a bug fix, not a saving. |
| 6 | npm / pnpm / yarn (install) | `package_mgr.rs:8-12`: `dedup(2)`, tail 50 | consecutive-run collapse; keep all lines | tail 50 | 636 → 256 (60%); normal 299 (53%) | 53% from one repeated deprecation line ×15. Risk: none. |
| 7 | cargo build; make / gradle / mvn | cargo → `package_mgr` (F3). `build.rs:7,73-85`: gradle task lines dropped, blank lines dropped, tail 100 | consecutive-run collapse; keep all lines (gradle `> Task :` lines are facts about which tasks ran) | tail 100, progress prefixes dropped | cargo_build 1211 → 647 (47%); normal 1211 (0%); +spaces 1111 (9%) | Small saving. Risk: low. |
| 8 | cargo test; nextest | `test_runner.rs:15-26`: drop passing lines, dedup, tail 100; `reporters/cargo_test.rs`: failures only | raw, ANSI stripped; passing test names kept | failures only | no fixture | Large test runs are sent in full. |
| 9 | jest / vitest / pytest | `test_runner.rs` + `reporters/jest_json.rs`, `reporters/pytest.rs`: failures only | raw; a reporter may re-encode a JSON report losslessly (flat rows) but not drop passing entries | failures only | no fixture | As 8. |
| 10 | go test | `reporters/go_test_ndjson.rs`: condensed events | raw, or each NDJSON event flattened to one row (lossless) | condensed | no fixture | Needs a flatten step. |
| 11 | tsc | `typescript.rs:9-25`: keeps only lines that look like diagnostics (`error TS`, `file(l,c):`), head 100 | raw, ANSI stripped | diagnostic filter, head 100 | 622 → 229 (64%); normal 622 (0%); +spaces 615 (2%) | Risk: the shape heuristic drops diagnostics it does not match. |
| 12 | eslint, biome (JSON), ruff (JSON) | `reporters/eslint_json.rs`, `ruff_json.rs`: condensed to counts and messages | flatten each message to a row `file,line,col,sev,rule,msg` (lossless), then TOON. Proposal, not in TOON today (nested `messages`). | condensed | no fixture | Needs a flatten step. |
| 13 | next build, vite, turbo | `next_build.rs:8-48`: drops branding, telemetry, `(12/240)` progress, head 140 | ANSI/CR stripped; keep all else ("Compiled successfully" is a fact) | branding/telemetry drop, head 140 | no fixture | Risk: route table cut by head 140. |
| 14 | playwright | `playwright.rs:8-43`: drops passing ✓ lines, dots, attachment paths, tail 120 | raw. Attachment paths are facts (artifact locations). | drops passing, tail 120 | no fixture | As 8. |
| 15 | wrangler | `wrangler.rs:8-51`: drops banner, upload lines, spinner, tail 80 | raw minus ANSI and spinner frames (content-free) | drops banner and upload, tail 80 | no fixture | Small. |
| 16 | docker ps / logs / compose | `docker.rs:8-17`: smart filter (timestamp strip, F5), `dedup`, `log_template`, tail 100 | consecutive-run collapse; timestamps kept | log_template, tail 100 | docker_logs 1049 → 200 (81%); normal 1049 (0%) | Logs are timestamped, so Normal ≈ raw. `docker ps` table: see row 20. |
| 17 | kubectl, gh, aws, gcloud, az | `cloud.rs:9-40`: JSON → TOON (lossless) when flagged or sniffed; az work items keep `System.*` only (F-loss); head 100 | JSON → TOON when uniform flat; text tables → whitespace-run compaction (+spaces). Nested JSON → flatten to dotted keys, then TOON (proposal). | az extraction, keys sketch | kubectl_pods text 1703 → 1703 (0%) today; normal +spaces 1398 (18%) | Risk: TOON needs uniform keys. |
| 18 | curl, wget, http | `network.rs:8-41`: GraphQL error extraction, JSON > 24 KB → keys sketch, HTML → text head 30, drops `< ` headers (F6), head 60 | raw, headers kept; uniform JSON → TOON; other JSON minified (whitespace only) | all of the above | no fixture | Fixing F6 is a bug fix. |
| 19 | node, python, ruby | `runtime.rs:8-18`: drops `at internal/` frames (F7), head 50 | raw, ANSI stripped | drops internal frames, head 50 | no fixture | Tracebacks kept whole in normal. |
| 20 | cat, head, tail, less, bat (code and md) | `fs.rs:302-322`: sig-mode above `sig_mode_threshold_lines` (400); `wrap.rs`: summarize >300 lines | raw; no sig-mode, no summarize | sig-mode, summarize | cat_claude_md 14445 → 1845 (88%); normal 14445 (0%) | Large files sent in full. Markdown is not special (T-246). |
| 21 | ls, find, du | `fs.rs:342-347`: head or tail `find_max_results` (50) | raw; whitespace-run compaction | head or tail 50 | ls_la 3217 → 1561 (52%); normal 3217 (0%); +spaces 2913 (10%). find_deep 537 → 352 (35%); normal 537 (0%) | Small. Risk: empty columns (ls) need a delimiter kept. |
| 22 | ps | same path as 21 | raw; whitespace-run compaction | head 50 | ps_aux 58611 → 3372 (95%); normal 58611 (0%); +spaces 52708 (11%) | Process lists are big; normal sends all. |
| 23 | env, printenv | `fs.rs:327-333`: drops `PATH=` and `LS_COLORS=` (F12), head 80 | raw, all lines | head 80 | env_dump 586 → 425 (28%); normal 586 (0%) | ≈ raw. `PATH` is a fact. |
| 24 | terraform, tofu, helm, pulumi, jq, yq | `data_tool.rs`: terraform strips unchanged resources; jq/yq key sketch + truncation | raw minus ANSI and progress noise (`Refreshing state…`, `Reading…`); uniform JSON → TOON | strip unchanged, truncation | no fixture | Refresh lines are noise, not state. |
| 25 | grep, rg, awk, sed | `text_proc.rs:11-18`: `N matches` for files with ≥5 hits (F10), dedup (F9), head max(max_lines, 20) | raw; consecutive-run collapse | `N matches`, dedup, head | no fixture | High frequency. Measure first (Q6). |
| 26 | psql, mysql, prisma | `database.rs:8-23`: drops `+` lines (table borders), head `find_max_results`+2; prisma generate: keeps result lines only | drop `+---` border lines only (`|` column separators keep the data); prisma raw | head, prisma result lines | no fixture | Border drop is lossless only while every column keeps a `|` separator. |
| 27 | make, cmake, gradle, mvn, xcodebuild | `build.rs` (F4): noise prefixes dropped, tail 100 | raw minus ANSI; consecutive-run collapse | noise prefixes, tail 100 | xcodebuild 2146 → 18 (100%); normal 2146 (0%); +spaces 2126 (1%) | ≈ raw. The 100% is loss, not compression. |
| 28 | generic fallback | `generic.rs:14-25`: smart filter (timestamp strip, F5), dedup, log_template, `apply_relevant` top `max_lines` (120) | smart filter with ANSI/CR/spinner only; consecutive-run collapse | everything else | verbose_log 7453 → 3649 (52%); normal 7453 (0%). repetitive 8853 → 186 (98%); normal 186 (98%) | `repetitive` saves 98% only because its duplicates are consecutive. |
| 29 | built-in DSL rules (41 packs: pip, uv, mypy, prettier, shellcheck, systemctl, rsync, tree, …) | `assets/filters_builtin.ini`: `strip_lines_containing`, `keep_lines_containing`, `max_lines`, `on_empty` (F8) | `strip_ansi` only. No strip, keep or cap. `on_empty` is a tag, so not in normal. | strips, keeps, caps | systemctl 1362 → 48 (97%); normal 1362 (0%). rsync 1128 → 43 (97%); normal 1128 (0%). pip 538 → 90 (84%); normal 538 (0%) | ≈ raw. Packs stay ultra-only. |

Wrap-level stages (apply to every family): reporters run first (`wrap.rs`, before the handler); `summarize` at >300 lines (F11); `success_collapse` (F13); cross-call redundancy (§3). In normal, only the reporters' lossless re-encodings may run; summarize, success_collapse and redundancy are ultra-only except the open question Q1.

## 5. Savings estimate (acceptance item 5)

Output of `bench/normal_proxy.py`. Columns: raw; today's default output (current); the lossless proxy (normal); the proxy plus whitespace-run compaction (+spaces). Percentages are savings against raw.

| fixture | raw | current | normal | +spaces |
|---|---:|---:|---:|---:|
| bundle_install | 196 | 29 (86%) | 196 (0%) | 196 (0%) |
| cargo_build | 1211 | 647 (47%) | 1211 (0%) | 1111 (9%) |
| cat_claude_md | 14445 | 1845 (88%) | 14445 (0%) | 14445 (0%) |
| docker_logs | 1049 | 200 (81%) | 1049 (0%) | 1049 (0%) |
| env_dump | 586 | 425 (28%) | 586 (0%) | 586 (0%) |
| find_deep | 537 | 352 (35%) | 537 (0%) | 537 (0%) |
| git_copilot_session | 614 | 425 (31%) | 614 (0%) | 570 (8%) |
| git_diff | 551 | 333 (40%) | 545 (2%) | 526 (5%) |
| git_log_200 | 2886 | 867 (70%) | 2886 (0%) | 2886 (0%) |
| git_status | 55 | 17 (70%) | 55 (0%) | 54 (2%) |
| intensity_budget80 | 6024 | 1249 (80%) | 6024 (0%) | 5694 (6%) |
| kubectl_pods | 1703 | 1703 (0%) | 1703 (0%) | 1398 (18%) |
| ls_la | 3217 | 1561 (52%) | 3217 (0%) | 2913 (10%) |
| mypy_errors | 759 | 387 (50%) | 759 (0%) | 747 (2%) |
| npm_install | 636 | 256 (60%) | 299 (53%) | 297 (54%) |
| pip_install | 538 | 90 (84%) | 538 (0%) | 533 (1%) |
| ps_aux | 58611 | 3372 (95%) | 58611 (0%) | 52708 (11%) |
| repetitive | 8853 | 186 (98%) | 186 (98%) | 185 (98%) |
| rsync_transfer | 1128 | 43 (97%) | 1128 (0%) | 1125 (1%) |
| shellcheck_findings | 376 | 192 (49%) | 376 (0%) | 368 (3%) |
| summarize_huge | 124038 | 2846 (98%) | 124038 (0%) | 124038 (0%) |
| systemctl_status | 1362 | 48 (97%) | 1362 (0%) | 1348 (2%) |
| tsc_errors | 622 | 229 (64%) | 622 (0%) | 615 (2%) |
| verbose_log | 7453 | 3649 (52%) | 7453 (0%) | 7453 (0%) |
| xcodebuild_build | 2146 | 18 (100%) | 2146 (0%) | 2126 (1%) |

Reading the table honestly:

- Normal is about raw size for most families. The lossless savings are real only for consecutive repetition (`npm_install` 53%, `repetitive` 98%) and for column-aligned tables (`kubectl` 18%, `ps` 11%, `ls` 10%, `cargo_build` 9%).
- Normal is raw size on `summarize_huge` (124k tokens) and `ps_aux` (59k tokens). That is the accepted cost of lossless (architect's decision). Today's "current" saves 98% and 95% there by losing content.
- "current" includes the one-line `# squeez` header, roughly 10-20 tokens, which matters on the small fixtures (`git_status`, `env_dump`).
- Full (×0.6 limits) is more aggressive than "current". The Full column is not measured here; re-run with the intensity forced if the architect needs it.

## 6. Implementation plan (T-244)

Cheap wins (low risk, small code):

1. Consecutive-run collapse as the normal repetition rule (rows 6, 16, 28). Replaces `dedup` in normal.
2. Normal smart filter: ANSI, CR and spinner frames only. Timestamps and hints go to ultra (F5).
3. Route uniform JSON to TOON in normal for curl, jq, yq, gh, kubectl (rows 17, 18, 24). TOON is already lossless-or-reject (`strategies/toon.rs:15-22`).
4. Whitespace-run compaction for column tables (rows 17, 21, 22), only where no column is empty.
5. psql and mysql: drop `+---` border lines (row 26), with a test that every `|` row keeps its columns.
6. Fix F3 (cargo build routed to `package_mgr`), F2 (git show/branch not grouped) and F6 (curl headers). These are defects in ultra too.

Medium (needs parsing or new tests):

7. Git status long form in normal: keep every path, drop only verified boilerplate, no `MAX_PATHS` cap (rows 3, 4). Needs the boilerplate list and a test per line.
8. Test reporters in normal: raw after ANSI, passing names kept (rows 8-10). Failures-only stays ultra.
9. Flatten-to-rows for eslint, ruff, go NDJSON and nested JSON, then TOON (rows 10, 12, 17).
10. DSL packs in normal: `strip_ansi` only (row 29). The pack tests stay in ultra.

Risky or open (decide before building):

11. The size policy in normal: no truncation even at 124k tokens (`summarize_huge`). Confirm that no hard cap applies (Q5).
12. Redundancy pointers in normal (Q1).
13. The `auto` mode (T-245) needs retrieve history per command. Normal-mode savings are small for most families, so `auto` is worth little on them.

## 7. Open questions for the architect

- **Q1.** Cross-call `identical to call N` pointers: normal or ultra? They replace the output with a pointer to content the model already saw in this session.
- **Q2.** Progress bars and timestamps: conservative (ultra only), as written, or normal-safe?
- **Q3.** `git status` long form in normal: drop boilerplate lines (this design), or rewrite the command to `--porcelain` (a change the user did not ask for)?
- **Q4.** Nested JSON (`kubectl -o json`, `eslint` messages): flatten to rows, as proposed, or leave it raw in normal?
- **Q5.** Confirm: normal never caps size. The `summarize_huge` fixture is 124k tokens sent in full.
- **Q6.** grep, rg, awk and sed (row 25) are common and have no fixture. Add one before T-244 so the normal row has a measured number.
- **Q7.** The 14397-line git diff from the person's example has no fixture here. Add one, or accept the estimate (normal ≈ raw, about 2% saving).
- **Q8.** Are the ultra-side defects F1-F7 in scope for T-244, or separate tasks?
- **Q9.** Full is not measured (§5). Measure it with `squeez benchmark` before T-244 so the "vs Full" column is real.

## Appendix: reproduce

```
cargo build                                 # target/debug/squeez
python3 -m venv /tmp/tok && /tmp/tok/bin/pip install tiktoken
/tmp/tok/bin/python bench/normal_proxy.py
```

## 8. Architect decisions (binding for T-244 and T-245)

**Definition of lossless.** Information = every line's text and order, numbers, paths, identifiers, error and warning text, and blank lines that delimit blocks (test, build, log and diff output). Noise = ANSI escapes, `\r`-overwritten progress frames (keep the last `\r`-separated segment per line), trailing whitespace, genuine spinner-glyph frames. Rule: if in doubt, keep the line.

**smart_filter in Normal.** Only ANSI strip, CR handling, trailing-whitespace trim and true spinner frames run. The progress-bar heuristic does NOT run in Normal: it drops any line containing a block glyph, any line containing all of `[ ] = >` (for example `if a[i] >= x`), and any line ending in `%` with a digit (for example `Coverage: 85%`). Timestamp-prefix stripping and hint/npm/vite/node_modules removal are Ultra-only (F5).

**Answers to section 7.**
- Q1: cross-call `identical to call N` / `~P% similar` pointers are Ultra-only (Normal never replaces output).
- Q2: as written. Progress bars and timestamps stay out of Normal; only CR-overwritten frames and spinner glyph frames are noise.
- Q3: keep the long form; drop only verified boilerplate lines (the `(use "git add ..." ...)` hints), one test per dropped line; every path and every status label stays; the conflicted section keeps the two-letter code (UU/AA/DU/UD/AU/UA/DD). Do NOT rewrite the command to `--porcelain`.
- Q4: nested JSON stays raw in Normal. Flatten-to-rows only if provably invertible; not in T-244's first cut. Uniform flat JSON may go to TOON with no row count.
- Q5: confirmed. Normal never caps size, at any size.
- Q6, Q7: yes, add a grep/rg fixture and a ~14k-line git diff fixture in T-244 so the Normal rows have measured numbers. Also fix `bench/run.sh` hints so `git_log_*` runs as `git log --oneline` and `git_diff` as `git diff` (today both run as `git` status path, which makes the bench git numbers meaningless).
- Q8: F2 (git show/branch grouping), F3 (cargo build routed to package_mgr), F6 (curl headers) and F1 (status grouping) are fixed in T-244 for Normal (Normal must keep all lines for these). F4, F5 (Ultra side), F7, F8, F12 are Ultra-side behaviour: separate follow-up tasks only if the person asks.
- Q9: obsolete. Full and Lite are removed; T-244 reports Normal vs today and Ultra vs today from `squeez benchmark`.

**Ultra form of `cat`/`head`/`less` of a single file.** First ~30 lines verbatim, a heading/definition outline, and the last 10 lines, instead of the generic `files/vocab/ids` envelope (which produced nonsense `top_files` for a 33k-line CHANGELOG.md: 1,061,008 tokens to 933 and nothing usable).

**Retrieve.** Stays ON for Ultra (every Ultra output is stashed and keyed, T-242). Normal never stashes.

### Known limit of column collapse (architect, after T-259 round 2)
Column collapse copies the last cell of a line verbatim and rewrites a line only when its tail starts at the same byte column as the modal rows' tails. This is a guard, not a proof: if most rows carry a double-spaced free-text tail whose own spaces are counted among the separators and the tails still line up, the leading part of that tail could be re-spaced. The shapes tested (ls name, ps COMMAND, kubectl MESSAGE, env) are safe. A real column-position check against the header offsets is the way to remove the limit; until then the step stays limited to ls, ps, docker ps and kubectl/gh/aws/gcloud/az text tables.
