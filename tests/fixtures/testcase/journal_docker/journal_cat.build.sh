#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -o cat -n 2` on this machine.
# Live capture: journalctl output depends on the journal at run time (header end time, -n window). Not byte-reproducible.
journalctl -o cat -n 2 > "$D/journal_cat.original"
