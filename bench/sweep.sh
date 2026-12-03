#!/usr/bin/env bash
# Live sweep (T-272): runs each local command, pipes its real output through
# `squeez filter` in Normal and in Ultra, and flags the defects the property
# test guards: EMPTY (a blank rendering for non-blank output), SAME-AS-RAW
# (Ultra equal to the raw output), ULTRA>NORMAL (Ultra larger than Normal).
# Commands whose tool is not installed are skipped.
#
# Usage: bash bench/sweep.sh            (run from the directory the commands should see)
# Binary: $SQUEEZ_BIN, else ./target/release/squeez, else ~/.claude/squeez/bin/squeez.
set -u

SQUEEZ="${SQUEEZ_BIN:-}"
if [ -z "$SQUEEZ" ]; then
  if [ -x ./target/release/squeez ]; then
    SQUEEZ=./target/release/squeez
  else
    SQUEEZ="$HOME/.claude/squeez/bin/squeez"
  fi
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for m in normal ultra; do
  mkdir -p "$tmp/$m/sessions" "$tmp/$m/memory"
  printf 'mode = %s\nnet_win_min_tokens = 0\n' "$m" > "$tmp/$m/config.ini"
done
printf '[{"id":1,"name":"a"},{"id":2,"name":"b"},{"id":3,"name":"c"}]\n' > "$tmp/data.json"

CMDS=(
  "git status" "git log --oneline -20" "git diff" "git show --stat HEAD"
  "ls -la" "find . -maxdepth 2 -name '*.rs'" "grep -rn fn src" "cat README.md"
  "ps aux" "df -h" "env" "du -sh ." "tree -L 2 src"
  "docker ps" "docker images"
  "cargo build" "cargo clippy" "cargo test" "pytest" "gcc --version" "make --version"
  "npm --version" "terraform version" "terraform fmt -check" "helm version"
  "curl -s https://example.com" "wget --version" "ping -c 1 127.0.0.1"
  "jq . $tmp/data.json" "systemctl status cron"
)

printf '%-40s %8s %8s %8s  %s\n' "command" "raw" "normal" "ultra" "flags"
flagged=0
for cmd in "${CMDS[@]}"; do
  tool=${cmd%% *}
  if ! command -v "$tool" >/dev/null 2>&1; then
    printf '%-40s %s\n' "$cmd" "skipped (not installed)"
    continue
  fi
  raw="$tmp/raw"
  bash -c "$cmd" > "$raw" 2>&1
  SQUEEZ_DIR="$tmp/normal" "$SQUEEZ" filter "$cmd" < "$raw" > "$tmp/out.normal"
  SQUEEZ_DIR="$tmp/ultra" "$SQUEEZ" filter "$cmd" < "$raw" > "$tmp/out.ultra"
  r=$(wc -c < "$raw"); n=$(wc -c < "$tmp/out.normal"); u=$(wc -c < "$tmp/out.ultra")
  flags=""
  if grep -q '[^[:space:]]' "$raw"; then
    grep -q '[^[:space:]]' "$tmp/out.normal" || flags="$flags NORMAL-EMPTY"
    grep -q '[^[:space:]]' "$tmp/out.ultra" || flags="$flags EMPTY"
  fi
  cmp -s "$raw" "$tmp/out.ultra" && [ "$r" -gt 0 ] && flags="$flags SAME-AS-RAW"
  [ "$u" -gt "$n" ] && flags="$flags ULTRA>NORMAL"
  [ -n "$flags" ] && flagged=$((flagged + 1))
  printf '%-40s %8s %8s %8s %s\n' "$cmd" "$r" "$n" "$u" "${flags:-ok}"
done
echo "flagged: $flagged"
