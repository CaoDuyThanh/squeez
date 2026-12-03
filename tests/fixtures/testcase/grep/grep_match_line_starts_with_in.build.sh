#!/bin/bash
# grep_match_line_starts_with_in: a matching line whose text starts with "in" -> real grep output
set -euo pipefail
ROW=grep_match_line_starts_with_in
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands"
cd "$FX"
printf '%s\n' 'fn a() {}' 'let x = 1;' '' 'in the beginning' > src/commands/a.rs
printf '%s\n' 'pub fn run() { let inner = 2; }' > src/lib.rs
grep -rn in src > "$SCR/$ROW.original"
