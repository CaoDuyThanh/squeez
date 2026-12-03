#!/bin/bash
# Real `df -h` on this machine with LC_NUMERIC=C (dot decimals). Environment cleared so the tool shell's LC_ALL=C does not matter.
set -euo pipefail
OUT="${1:-$(dirname "$0")/df_dot_decimals.original}"
env -i PATH=/usr/bin:/bin LC_NUMERIC=C df -h > "$OUT"
