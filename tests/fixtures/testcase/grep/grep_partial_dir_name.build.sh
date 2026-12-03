#!/bin/bash
# grep_partial_dir_name: src and src_old (name prefix of another dir) both searched -> real grep output
# Command changed from "grep -rn fn src" to "grep -rn fn src src_old": with src alone, src_old can never appear.
set -euo pipefail
ROW=grep_partial_dir_name
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands" "$FX/src_old"
cd "$FX"
printf '%s\n' 'fn a() {}' > src/commands/a.rs
printf '%s\n' 'fn lib() {}' > src/lib.rs
printf '%s\n' 'fn old() {}' 'fn old2() {}' > src_old/old.rs
grep -rn fn src src_old > "$SCR/$ROW.original"
