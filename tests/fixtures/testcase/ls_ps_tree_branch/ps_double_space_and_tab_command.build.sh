#!/bin/bash
# Real capture: sh -c whose command string has double spaces and a literal TAB.
# procps shows the TAB as "?" in the locale this capture ran in (the row's original has "?").
# Command recorded in ps_double_space_and_tab_command.command.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
ps_start sh -c "$(printf 'sleep  1103\t;  true')"; A=$PS_LAST_PID
CMD="ps u -p $A"
printf '%s\n' "$CMD" > "$HERE/ps_double_space_and_tab_command.command"
$CMD > "$HERE/ps_double_space_and_tab_command.original"
