#!/bin/bash
# grep_count: grep -c over src: counts of 2, 0 and 1 -> real grep output
set -euo pipefail
ROW=grep_count
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src"
cd "$FX"
printf '%s\n' 'fn a() {}' 'fn a2() {}' 'let x = 1;' > src/a.rs
printf '%s\n' 'let y = 2;' > src/b.rs
printf '%s\n' 'fn c() {}' > src/c.rs
grep -rc fn src > "$SCR/$ROW.original"
