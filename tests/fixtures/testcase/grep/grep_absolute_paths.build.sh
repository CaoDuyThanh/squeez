#!/bin/bash
# grep_absolute_paths: grep given an absolute path under /tmp/fixture-A -> real grep output
set -euo pipefail
ROW=grep_absolute_paths
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands"
printf '%s\n' 'fn a() {}' > "$FX/src/a.rs"
printf '%s\n' 'pub fn b() {}' > "$FX/src/commands/b.rs"
printf '%s\n' 'fn c() {}' 'fn c2() {}' > "$FX/src/commands/c.rs"
cd /
grep -rn fn /tmp/fixture-A/grep_absolute_paths/src > "$SCR/$ROW.original"
