#!/bin/bash
# grep_binary_file: src/blob.bin holds NUL bytes and the word fn -> real grep output
set -euo pipefail
ROW=grep_binary_file
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src"
cd "$FX"
printf '%s\n' 'fn a() {}' > src/a.rs
printf 'HDR\x00\x00\x01fn payload\x00\x7f\n' > src/blob.bin
grep -rn fn src > "$SCR/$ROW.original"
