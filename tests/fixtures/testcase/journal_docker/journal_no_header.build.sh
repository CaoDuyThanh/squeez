#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl --no-pager -q -n 6` (row command changed: `-q` alone prints the whole journal, 642 MB).
# Live capture: journalctl output depends on the journal at run time (header end time, -n window). Not byte-reproducible.
journalctl --no-pager -q -n 6 > "$D/journal_no_header.original"
