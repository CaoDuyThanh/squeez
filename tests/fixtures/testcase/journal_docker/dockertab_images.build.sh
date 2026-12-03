#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker images` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker images > "$D/dockertab_images.original"
