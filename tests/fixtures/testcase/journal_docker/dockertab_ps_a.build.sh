#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker ps -a` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker ps -a > "$D/dockertab_ps_a.original"
