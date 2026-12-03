#!/usr/bin/env bash
set -euo pipefail
# Use local dev build if available, otherwise fall back to installed binary
if [ -x "$(dirname "$0")/../target/release/squeez" ]; then
    SQUEEZ="$(cd "$(dirname "$0")/.." && pwd)/target/release/squeez"
elif [ -x "$HOME/.claude/squeez/bin/squeez" ]; then
    SQUEEZ="$HOME/.claude/squeez/bin/squeez"
else
    echo "ERROR: squeez binary not found. Run 'cargo build --release' first." >&2
    exit 1
fi
FIXTURES="$(dirname "$0")/fixtures"
REPORT="$(dirname "$0")/report.md"
FAIL=0; TOTAL=0

# SQUEEZ_BENCH_MODE=ultra (default): the lossy reduction floors below.
# SQUEEZ_BENCH_MODE=normal: lossless. Normal may not grow the output, and it
# is held to the floor 0 instead of 30. Mode comes from a throwaway config,
# so the developer's own config.ini never changes the numbers.
MODE="${SQUEEZ_BENCH_MODE:-ultra}"
CFG_DIR="$(mktemp -d)"
trap 'rm -rf "$CFG_DIR"' EXIT
[ "$MODE" = ultra ] && printf 'mode = ultra\n' > "$CFG_DIR/config.ini"

printf "%-35s %8s %8s %10s %8s %6s\n" FIXTURE BEFORE AFTER REDUCTION LATENCY STATUS > "$REPORT"
printf '%.0s─' {1..78} >> "$REPORT"; echo >> "$REPORT"

for f in "$FIXTURES"/*.txt; do
    name=$(basename "$f")
    # Synthetic fixtures (cargo_build, tsc_errors, verbose_log, repetitive,
    # kubectl_pods) are exercised by `squeez benchmark`, not this script —
    # their expected reduction ratios and latency bounds differ.
    case "$name" in
        cargo_build.txt)     continue ;;
        tsc_errors.txt)      continue ;;
        verbose_log.txt)     continue ;;
        repetitive.txt)      continue ;;
        kubectl_pods.txt)    continue ;;
    esac
    input=$(cat "$f")
    before=$(( ${#input} / 4 ))
    [ "$before" -eq 0 ] && continue

    # Derive handler hint from fixture name: "git_log_200.txt" → hint="git".
    # That rule can't express a multi-word command, and the built-in
    # filter-DSL rules match on a command PREFIX ("pip install", "systemctl
    # status"), so those fixtures need the real command string or they fall
    # through to GenericHandler and under-report the rule's effect.
    hint="${name%%_*}"
    case "$name" in
        git_log_*.txt)           hint="git log --oneline" ;;
        git_diff*.txt)           hint="git diff" ;;
        grep_rg.txt)             hint="grep -rn TODO ." ;;
        pip_install.txt)         hint="pip install" ;;
        bundle_install.txt)      hint="bundle install" ;;
        systemctl_status.txt)    hint="systemctl status" ;;
        rsync_transfer.txt)      hint="rsync -av src/ dst/" ;;
        shellcheck_findings.txt) hint="shellcheck deploy.sh" ;;
        mypy_errors.txt)         hint="mypy src/" ;;
        cargo_test_*.txt)        hint="cargo test" ;;
    esac

    # mdcompress_* fixtures use the markdown compressor instead of filter.
    # Prose is locale-specific: a *ptbr* fixture must be compressed with the
    # pt-BR word list, else the EN compressor barely touches it.
    if [ "$hint" = "mdcompress" ]; then
        lang_flag=""
        case "$name" in *ptbr*|*pt_br*|*pt-br*) lang_flag="--lang pt-BR" ;; esac
        t0=$(date +%s%N)
        compressed=$("$SQUEEZ" compress-md --dry-run --ultra --quiet $lang_flag "$f" 2>/dev/null || cat "$f")
        t1=$(date +%s%N)
    else
        t0=$(date +%s%N)
        compressed=$(echo "$input" | SQUEEZ_DIR="$CFG_DIR" "$SQUEEZ" filter "$hint" 2>/dev/null || echo "$input")
        t1=$(date +%s%N)
    fi
    ms=$(( (t1 - t0) / 1000000 ))

    after=$(( ${#compressed} / 4 ))
    pct=$(( 100 - (after * 100 / before) ))
    # mdcompress fixtures: prose compression is naturally lighter (~10-30%).
    # Floor was 15 until E6 (bench/substitutions_snapshot.json): EN
    # letter/word substitutions (with->w/, function->fn, etc.) were pruned
    # from ultra_subs because they measured COSTS/NEUTRAL against real
    # tokenizers (o200k_base/cl100k_base) -- but they DID shrink raw char
    # count, which is all this script's chars/4 proxy sees. Removing them
    # correctly dropped mdcompress_en_prose.txt's proxy-measured ratio from
    # ~18% to 14% even though real token savings are unaffected or better.
    # 10 keeps a real floor (catches genuine no-ops) without re-penalizing
    # that honest, tokenizer-validated fix.
    threshold=30
    if [ "$hint" = "mdcompress" ]; then threshold=10; fi
    if [ "$MODE" = normal ]; then threshold=0; fi
    # git_diff.txt is 54 lines. Ultra caps a diff at 45 lines (150 × 0.3), and
    # the 9 lines it drops are short, so the saving is ~4% by characters. The
    # old 38% came from the status path (see the hint comment above). This
    # fixture only checks that Ultra does not grow it; git_diff_large.txt keeps
    # the usual floor.
    if [ "$name" = "git_diff.txt" ] && [ "$MODE" = ultra ]; then threshold=0; fi
    status="✅"; [ "$pct" -lt "$threshold" ] && { status="❌"; FAIL=$((FAIL+1)); }
    [ "$ms" -gt 100 ] && { status="❌ slow"; FAIL=$((FAIL+1)); }
    TOTAL=$((TOTAL+1))

    printf "%-35s %7stk %7stk %9s%% %7sms  %s\n" "$name" "$before" "$after" "$pct" "$ms" "$status" >> "$REPORT"
done

echo >> "$REPORT"
echo "PASS: $((TOTAL-FAIL))/$TOTAL  FAIL: $FAIL/$TOTAL" >> "$REPORT"
cat "$REPORT"
[ "$FAIL" -eq 0 ]
