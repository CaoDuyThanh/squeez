#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker ps --no-trunc` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker ps --no-trunc > "$D/dockertab_ps_no_trunc.original"
