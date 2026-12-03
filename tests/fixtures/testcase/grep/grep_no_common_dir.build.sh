#!/bin/bash
# grep_no_common_dir: fixed fixture (top-level files only) -> real grep output
set -euo pipefail
ROW=grep_no_common_dir
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX"
cd "$FX"
printf '%s\n' 'fn a() {' '    1' '}' '' 'fn a_two() {' '    2' '}' > a.rs
printf '%s\n' 'pub const N: u32 = 3;' 'fn b() {}' > b.rs
grep -rn fn . > "$SCR/$ROW.original"
