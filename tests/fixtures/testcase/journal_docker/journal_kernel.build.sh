#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -k -n 200 --no-pager` on this machine.
# Live capture: journalctl output depends on the journal at run time (header end time, -n window). Not byte-reproducible.
journalctl -k -n 200 --no-pager > "$D/journal_kernel.original"
