#!/bin/bash
# grep_shared_src_factored: several files under src/ with matches -> real grep output
set -euo pipefail
ROW=grep_shared_src_factored
SCR=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
FX=/tmp/fixture-A/$ROW
rm -rf "$FX"
mkdir -p "$FX/src/commands"
cd "$FX"
printf '%s\n' 'fn helper_0(x: u64) -> u64 { x }' 'fn helper_1(x: u64) -> u64 { x + 1 }' > src/commands/wrap.rs
printf '%s\n' 'pub mod commands;' 'pub fn run() {}' > src/lib.rs
printf '%s\n' 'fn main() {}' > src/main.rs
grep -rn fn src > "$SCR/$ROW.original"
