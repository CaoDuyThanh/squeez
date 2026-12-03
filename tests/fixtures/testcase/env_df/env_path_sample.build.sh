#!/bin/bash
# Real output of `env` under a clean environment (env -i). Fixed values, no host state.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_path_sample.original}"
env -i HOME=/home/dev SHELL=/bin/bash LANG=C.UTF-8 TERM=xterm-256color \
  PATH=/home/dev/.local/bin:/home/dev/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin \
  env > "$OUT"
