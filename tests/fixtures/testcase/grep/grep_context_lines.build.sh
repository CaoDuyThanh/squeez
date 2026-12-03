#!/bin/bash
# grep_context_lines: -A1 yields context lines and a "--" group separator -> real grep output
set -euo pipefail
ROW=grep_context_lines
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src"
cd "$FX"
printf '%s\n' 'fn a() {' '    1' '}' '' 'fn a2() {' '    2' '}' > src/a.rs
printf '%s\n' 'pub fn b() {' '    3' '}' > src/b.rs
grep -rn -A1 fn src > "$SCR/$ROW.original"
