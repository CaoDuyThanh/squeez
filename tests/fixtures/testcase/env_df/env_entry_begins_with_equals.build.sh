#!/bin/bash
# Real output of `env` under env -i. A PATH entry begins with "=" ("=1"); the line reads PATH=...:=1:...
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_entry_begins_with_equals.original}"
env -i PATH=/home/dev/tools/long/directory/bin:=1:/home/dev/tools/long/directory/bin:/usr/bin:/home/dev/tools/long/directory/bin HOME=/home/x env > "$OUT"
