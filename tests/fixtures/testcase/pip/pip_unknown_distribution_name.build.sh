#!/bin/sh
# Rebuilds pip_unknown_distribution_name: a fixture site with two valid dist-info packages and one
# broken dist-info directory (no METADATA), listed by the real `pip list --path warn_site`.
set -e
printf "Metadata-Version: 2.1\\n" > /dev/null
F=/tmp/fixture-pip
rm -rf "$F/warn_site"; mkdir -p "$F/warn_site/ed-1.0.dist-info" "$F/warn_site/plain-1.0.dist-info" "$F/warn_site/-ip-1.0.dist-info"
printf 'Metadata-Version: 2.1\nName: ed\nVersion: 1.0\n' > "$F/warn_site/ed-1.0.dist-info/METADATA"
printf 'pip\n' > "$F/warn_site/ed-1.0.dist-info/INSTALLER"
printf 'Metadata-Version: 2.1\nName: plain\nVersion: 1.0\n' > "$F/warn_site/plain-1.0.dist-info/METADATA"
printf 'pip\n' > "$F/warn_site/plain-1.0.dist-info/INSTALLER"
printf "Metadata-Version: 2.1\nName: -ip\nVersion: 1.0\n" > "$F/warn_site/-ip-1.0.dist-info/METADATA"
cd "$F" && env -i PATH=/usr/bin:/bin LANG=C.UTF-8 pip list --path warn_site 2>&1
