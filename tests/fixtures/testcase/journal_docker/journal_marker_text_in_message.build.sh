#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -n 6 --no-pager -t t299-marker` (tag added to the row command so the output is stable). Entries written by logger.
# Header line carries the journal end time, so reruns differ only there.
if [ -z "$(journalctl -q --no-pager -n 1 -t t299-marker 2>/dev/null)" ]; then
  logger -t t299-marker -- '-- Boot 0 --'
  logger -t t299-marker -- '-- Logs begin at Tue 2026-10-06 16:45:19 +07, end at Tue 2026-12-01 15:07:47 +07. --'
  logger -t t299-marker -- '-- Reboot --'
  logger -t t299-marker -- '-- No entries --'
  logger -t t299-marker -- 'normal line after marker-like text'
  logger -t t299-marker -- '-- Boot 1 --'
fi
journalctl -n 6 --no-pager -t t299-marker > "$D/journal_marker_text_in_message.original"
