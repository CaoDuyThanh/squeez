#!/bin/bash
# Real capture: two fixture sleeps started in their own session; `ps u -p <pids>`
# (the BSD `u` format prints the same USER..COMMAND columns as `ps aux`; `ps aux -p`
# does NOT filter on procps 3.3.16 and prints the whole system). Command recorded in
# ps_aux_sample.command. Volatile columns (PID, START, TIME, VSZ, RSS) change per run.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
ps_start sleep 1101; A=$PS_LAST_PID
ps_start sleep 1102; B=$PS_LAST_PID
CMD="ps u -p $A,$B"
printf '%s\n' "$CMD" > "$HERE/ps_aux_sample.command"
$CMD > "$HERE/ps_aux_sample.original"
