#!/bin/bash
# Real capture: no process 999999 on this machine, so `ps u -p 999999` prints only the
# header and exits 1. NOTE: `ps aux -p 999999` does NOT give this (procps ignores -p
# after aux and prints all processes), so the recorded command is `ps u -p 999999`.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib_ps.sh"
[ ! -e /proc/999999 ] || { echo "pid 999999 exists; pick another" >&2; exit 1; }
CMD="ps u -p 999999"
printf '%s\n' "$CMD" > "$HERE/ps_header_only.command"
set +e
$CMD > "$HERE/ps_header_only.original"
echo "rc=$?" >&2
