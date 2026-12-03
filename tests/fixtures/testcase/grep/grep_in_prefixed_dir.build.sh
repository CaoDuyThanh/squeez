#!/bin/bash
# grep_in_prefixed_dir: a directory literally named "in" is the search root -> real grep output
set -euo pipefail
ROW=grep_in_prefixed_dir
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/in/notes"
cd "$FX"
printf '%s\n' 'fn a()' > in/notes/a.txt
printf '%s\n' 'fn b()' > in/b.txt
grep -rn fn in > "$SCR/$ROW.original"
