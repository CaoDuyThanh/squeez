#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker volume ls` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker volume ls > "$D/dockertab_volume_ls.original"
