#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# REAL output of `docker image ls` on this machine (docker 28-era CLI; CREATED/STATUS are relative times).
docker image ls > "$D/dockertab_image_ls.original"
