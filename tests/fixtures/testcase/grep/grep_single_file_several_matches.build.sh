#!/bin/bash
# grep_single_file_several_matches: src holds one file with three matches -> real grep output
set -euo pipefail
ROW=grep_single_file_several_matches
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src"
cd "$FX"
printf '%s\n' 'fn one() -> u32 {' '    1' '}' 'fn two() -> u32 {' '    2' '}' 'fn three() -> u32 {' '    3' '}' > src/lib.rs
grep -rn fn src > "$SCR/$ROW.original"
