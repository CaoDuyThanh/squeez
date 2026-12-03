#!/bin/bash
# Real output of `env` under env -i. PATH has exactly one repeated entry (/usr/bin, twice); no other repeats.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_one_repeat_not_worth_note.original}"
env -i HOME=/home/x PATH=/usr/bin:/bin:/usr/bin LANG=C env > "$OUT"
