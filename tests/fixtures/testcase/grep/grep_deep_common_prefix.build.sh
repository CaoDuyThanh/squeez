#!/bin/bash
# grep_deep_common_prefix: all matches share packages/api/src/ -> real grep output
set -euo pipefail
ROW=grep_deep_common_prefix
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/packages/api/src/nested"
cd "$FX"
printf '%s\n' 'fn a() {}' > packages/api/src/a.rs
printf '%s\n' 'fn b() {}' 'fn b2() {}' > packages/api/src/b.rs
printf '%s\n' 'fn c() {}' > packages/api/src/nested/c.rs
printf '%s\n' '# api' 'no code here' > packages/api/README.md
grep -rn fn packages > "$SCR/$ROW.original"
