#!/bin/bash
# Real capture: sh -c with a command line longer than 40 characters.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
ps_start sh -c "sleep 1201  ;  true # long comment to exceed forty characters"; A=$PS_LAST_PID
CMD="ps u -p $A"
printf '%s\n' "$CMD" > "$HERE/ps_long_command.command"
$CMD > "$HERE/ps_long_command.original"
