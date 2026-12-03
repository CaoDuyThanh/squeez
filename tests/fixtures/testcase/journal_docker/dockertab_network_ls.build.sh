#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker network ls` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker network ls > "$D/dockertab_network_ls.original"
