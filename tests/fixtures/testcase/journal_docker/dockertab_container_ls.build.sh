#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker container ls` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker container ls > "$D/dockertab_container_ls.original"
