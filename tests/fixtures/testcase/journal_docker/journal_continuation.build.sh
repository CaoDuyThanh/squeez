#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -n 200 --no-pager -t t299-continuation` (tag added to the row command). Entries written by logger.
# Header line carries the journal end time, so reruns differ only there.
if [ -z "$(journalctl -q --no-pager -n 1 -t t299-continuation 2>/dev/null)" ]; then
  logger -t t299-continuation -- "$(printf 'line one\nline two')"
  logger -t t299-continuation -- "$(printf 'first\n  indented second\nthird')"
fi
journalctl -n 200 --no-pager -t t299-continuation > "$D/journal_continuation.original"
