#!/bin/bash
# Real output of `env` under env -i. MSG value contains a newline; env prints it on two lines.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_multiline_value.original}"
env -i PATH=/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin \
  MSG=$'first line\nsecond line of the message' HOME=/home/x env > "$OUT"
