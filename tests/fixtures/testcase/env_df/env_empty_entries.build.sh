#!/bin/bash
# Real output of env under env -i. PATH has empty entries: leading ":", "::" twice, trailing ":". /usr/bin/env is called by absolute path because PATH has no /usr/bin.
set -euo pipefail
OUT="${1:-$(dirname "$0")/env_empty_entries.original}"
env -i HOME=/home/x \
  PATH=:/home/dev/tools/long/directory/bin::/usr/share/some/long/share/bin:/home/dev/tools/long/directory/bin::/usr/share/some/long/share/bin: \
  SHELL=/bin/bash /usr/bin/env > "$OUT"
