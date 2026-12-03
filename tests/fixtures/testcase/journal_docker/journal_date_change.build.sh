#!/bin/bash
# REAL output of `journalctl -n 200 --no-pager --since "2026-12-01 23:55" --until "2026-12-02 00:05"` on this machine.
# The window is in the past (fixed), so the output is stable; the day changes at the 00:00:00 entry (line 191).
# Row command changed: the bare `journalctl -n 200 --no-pager` cannot span midnight on this machine (its last 200 entries are from the last few minutes).
set -eu
D=$(cd "$(dirname "$0")" && pwd)
journalctl -n 200 --no-pager --since "2026-12-01 23:55" --until "2026-12-02 00:05" > "$D/journal_date_change.original"
