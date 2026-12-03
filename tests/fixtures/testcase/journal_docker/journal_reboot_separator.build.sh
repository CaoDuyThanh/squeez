#!/bin/bash
# REAL output of `journalctl -n 200 --no-pager --since "2026-11-27 18:15:00" --until "2026-11-27 18:19:00"` on this machine.
# The window is in the past (fixed) and spans boot -2 (ended 18:15:08) and boot -1 (started 18:18:04); systemd prints "-- Reboot --" at the boundary.
# Row command changed: the bare `journalctl -n 200 --no-pager` covers only boot 0, so it never prints a reboot marker here.
# Depends on the Nov 27 boot journals still being retained (journal vacuum can remove them).
set -eu
D=$(cd "$(dirname "$0")" && pwd)
journalctl -n 200 --no-pager --since "2026-11-27 18:15:00" --until "2026-11-27 18:19:00" > "$D/journal_reboot_separator.original"
