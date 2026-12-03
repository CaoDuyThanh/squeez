#!/bin/bash
# Real output of `env` under a clean environment (env -i). No PATH entry or value repeats.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_no_repeats.original}"
env -i HOME=/home/x PATH=/usr/local/bin:/usr/bin:/bin SHELL=/bin/bash env > "$OUT"
