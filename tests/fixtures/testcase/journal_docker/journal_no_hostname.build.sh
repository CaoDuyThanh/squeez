#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl --no-hostname -n 6` on this machine.
# Live capture: journalctl output depends on the journal at run time (header end time, -n window). Not byte-reproducible.
journalctl --no-hostname -n 6 > "$D/journal_no_hostname.original"
