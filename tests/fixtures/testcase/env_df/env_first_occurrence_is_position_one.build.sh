#!/bin/bash
# Real output of `env` under env -i. PATH entry /home/dev/tools/long/directory/bin first occurs at position one.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_first_occurrence_is_position_one.original}"
env -i PATH=/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin:/sbin:/home/dev/tools/long/directory/bin HOME=/home/x env > "$OUT"
