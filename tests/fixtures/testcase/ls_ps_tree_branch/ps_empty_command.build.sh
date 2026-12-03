#!/bin/bash
# Real capture: a python3 process exec'd with argc=0 (argv = {NULL}); its
# /proc/PID/cmdline is a single NUL, so procps prints an EMPTY COMMAND cell.
# Plus one ordinary sleep so the listing has a normal row too.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
ps_start_argc0; A=$PS_LAST_PID
ps_start sleep 1301; B=$PS_LAST_PID
CMD="ps u -p $A,$B"
printf '%s\n' "$CMD" > "$HERE/ps_empty_command.command"
$CMD > "$HERE/ps_empty_command.original"
