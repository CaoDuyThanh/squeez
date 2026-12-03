#!/bin/bash
# Real output of `env` under env -i. Two PATH-like lists (PATH, MANPATH), both with repeats.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_two_path_variables.original}"
env -i PATH=/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin \
  MANPATH=/usr/share/man:/usr/local/share/man:/usr/share/man:/usr/local/share/man HOME=/home/x env > "$OUT"
