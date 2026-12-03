#!/bin/bash
# Real output of `printenv PATH` under env -i (same PATH value as env_first_occurrence_is_position_one-style list).
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_printenv_path.original}"
env -i PATH=/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin:/sbin printenv PATH > "$OUT"
