#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker compose ps` run from the drtasks compose project directory (read-only; the cwd of this row is that project).
(cd /media/thanh/data/Projects/drtasks && docker compose ps) > "$D/dockertab_compose_ps.original"
