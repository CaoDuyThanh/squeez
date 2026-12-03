#!/bin/bash
# grep_match_text_leading_space: a matching line whose text starts with four spaces -> real grep output
set -euo pipefail
ROW=grep_match_text_leading_space
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands"
cd "$FX"
printf '%s\n' 'pub struct Wrap;' '' 'impl Wrap {' '    fn helper(x: u64) -> u64 {' '        x + 1' '    }' '}' > src/commands/wrap.rs
printf '%s\n' 'pub fn run() {}' > src/lib.rs
grep -rn fn src > "$SCR/$ROW.original"
