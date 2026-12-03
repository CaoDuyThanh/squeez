#!/bin/bash
# Real `df -h` run inside an unprivileged user+mount namespace (unshare -rm, no root) in which a 1 MiB tmpfs is mounted on
# "/tmp/fixture-B/mnt/My Drive  2024" (two spaces). The inner script is /tmp/fixture-B/df_mount_spaces.inner.sh.
# The rest of the table is this machine's mount table, as seen inside the namespace.
set -euo pipefail
OUT="${1:-$(dirname "$0")/df_mount_spaces.original}"
unshare -rm /tmp/fixture-B/df_mount_spaces.inner.sh > "$OUT"
