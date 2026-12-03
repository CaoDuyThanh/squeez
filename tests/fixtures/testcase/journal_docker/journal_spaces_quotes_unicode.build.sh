#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `journalctl -n 200 --no-pager -t t299-spaces` (tag added to the row command). Entries written by logger.
# Header line carries the journal end time, so reruns differ only there.
if [ -z "$(journalctl -q --no-pager -n 1 -t t299-spaces 2>/dev/null)" ]; then
  logger -t t299-spaces -- 'runs:     five    spaces'
  logger -t t299-spaces -- 'quotes: "double" and '\''single'\'' and \back\slash'
  logger -t t299-spaces -- "$(printf 'tab:\there')"
  logger -t t299-spaces -- 'unicode: café naïve 日本語 emoji 🙂 ünïcödé'
  logger -t t299-spaces -- 'trailing spaces   '
  logger -t t299-spaces -- ' leading space'
fi
journalctl -n 200 --no-pager -t t299-spaces > "$D/journal_spaces_quotes_unicode.original"
