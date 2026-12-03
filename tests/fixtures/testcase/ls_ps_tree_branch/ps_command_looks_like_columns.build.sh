#!/bin/bash
# Real capture: GNU sleep summed over its args (1104 + 0.0 + 0.0 + 1 + 2 + 3 seconds)
# so the process stays alive; its command line looks like numeric columns.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
ps_start sleep 1104 0.0 0.0 1 2 3; A=$PS_LAST_PID
CMD="ps u -p $A"
printf '%s\n' "$CMD" > "$HERE/ps_command_looks_like_columns.command"
$CMD > "$HERE/ps_command_looks_like_columns.original"
