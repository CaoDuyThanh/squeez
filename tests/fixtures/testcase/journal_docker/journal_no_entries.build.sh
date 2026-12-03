#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -n 200 --no-pager -t t299-nonexistent-zzz` (row command changed: tag with no entries).
journalctl -n 200 --no-pager -t t299-nonexistent-zzz > "$D/journal_no_entries.original"
