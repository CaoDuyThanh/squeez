#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker ps`. Needs container t299-unicode (local image debian:bookworm-slim, no network) whose COMMAND has unicode before the 20-char truncation point.
if ! docker inspect t299-unicode >/dev/null 2>&1; then
  docker run -d --name t299-unicode --network none debian:bookworm-slim sh -c 'echo "ünïcödé 日本語 🙂"; sleep infinity' >/dev/null
fi
docker ps > "$D/dockertab_ellipsis_unicode.original"
