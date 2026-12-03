#!/bin/bash
# grep_files_only: grep -l over src: two matching files, one non-matching -> real grep output
set -euo pipefail
ROW=grep_files_only
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands"
cd "$FX"
printf '%s\n' 'fn a() {}' > src/commands/a.rs
printf '%s\n' 'fn lib() {}' > src/lib.rs
printf '%s\n' 'nothing to see here' > src/notes.txt
grep -rl fn src > "$SCR/$ROW.original"
