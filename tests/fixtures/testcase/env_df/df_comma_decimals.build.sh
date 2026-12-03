#!/bin/bash
# Real `df -h` on this machine with LC_NUMERIC=vi_VN.utf8 (comma decimals). Environment cleared: the tool shell sets LC_ALL=C, which overrides LC_NUMERIC.
set -euo pipefail
OUT="${1:-$(dirname "$0")/df_comma_decimals.original}"
env -i PATH=/usr/bin:/bin LC_NUMERIC=vi_VN.utf8 df -h > "$OUT"
