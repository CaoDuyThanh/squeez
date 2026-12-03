#!/bin/bash
# Runs squeez filter in normal and ultra mode on each captured original (binary is not rebuilt).
set -euo pipefail
S=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t299/A
NC=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t290/ncfg
UC=/tmp/claude-1000/-media-thanh-data-Projects-squeez/509355ec-7237-451b-9105-d66fd5974fcf/scratchpad/t275/ultra_cfg
SQ=/media/thanh/data/Projects/squeez/target/release/squeez
cd "$S"
run() {
  local r="$1"; shift
  local c="$1"
  SQUEEZ_DIR=$NC "$SQ" filter "$c" < "$r.original" > "$r.normal"
  SQUEEZ_DIR=$UC "$SQ" filter "$c" < "$r.original" > "$r.ultra"
  echo "$r orig=$(wc -c < "$r.original") normal=$(wc -c < "$r.normal") ultra=$(wc -c < "$r.ultra")"
}
run grep_no_common_dir 'grep -rn fn .'
run grep_single_file_several_matches 'grep -rn fn src'
run grep_absolute_paths 'grep -rn fn /tmp/fixture-A/grep_absolute_paths/src'
run grep_deep_common_prefix 'grep -rn fn packages'
run grep_partial_dir_name 'grep -rn fn src src_old'
run grep_context_lines 'grep -rn -A1 fn src'
run grep_count 'grep -rc fn src'
run grep_files_only 'grep -rl fn src'
run grep_binary_file 'grep -rn fn src'
run grep_match_text_leading_space 'grep -rn fn src'
run grep_match_line_starts_with_in 'grep -rn in src'
run grep_in_prefixed_dir 'grep -rn fn in'
run grep_shared_src_factored 'grep -rn fn src'
