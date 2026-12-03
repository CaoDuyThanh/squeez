#!/bin/sh
# Rebuilds the pip_verbose original: a fixture site with two dist-info packages,
# one installed editable, listed by the real `pip list -v --path mixed_site`.
set -e
F=/tmp/fixture-pip
rm -rf "$F"; mkdir -p "$F/alpha pkg" "$F/mixed_site/ed-1.0.dist-info" "$F/mixed_site/plain-1.0.dist-info"
printf 'Metadata-Version: 2.1\nName: ed\nVersion: 1.0\n' > "$F/mixed_site/ed-1.0.dist-info/METADATA"
printf 'pip\n' > "$F/mixed_site/ed-1.0.dist-info/INSTALLER"
printf '{"url": "file:///tmp/fixture-pip/alpha%%20pkg", "dir_info": {"editable": true}}\n' > "$F/mixed_site/ed-1.0.dist-info/direct_url.json"
printf 'Metadata-Version: 2.1\nName: plain\nVersion: 1.0\n' > "$F/mixed_site/plain-1.0.dist-info/METADATA"
printf 'pip\n' > "$F/mixed_site/plain-1.0.dist-info/INSTALLER"
cd "$F" && env -i PATH=/usr/bin:/bin LANG=C.UTF-8 pip list -v --path mixed_site
