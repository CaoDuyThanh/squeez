#!/bin/bash
# Real output of `env` under env -i. Colons in URL and MODE values; none of these is a path list.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_colon_not_a_list.original}"
env -i TERM_PROGRAM=vscode URL=https://example.com:8080/api MODE=a:b:a HOME=/home/x env > "$OUT"
