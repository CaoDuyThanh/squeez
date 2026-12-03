#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker ps --filter name=nonexistent-zzz` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker ps --filter name=nonexistent-zzz > "$D/dockertab_ps_header_only.original"
