#!/bin/bash
# SYNTHETIC. SELinux is not active on this machine (no /sys/fs/selinux, `ls -Zd /`
# shows "?" context), so a real `ls -la` never prints the "." mark after the mode.
# Method: real `ls -la` of fixture /tmp/fixture-C/ls-selinux/ (a.txt, b.txt), then a
# sed adds "." after each file's mode string, as ls prints with SELinux labels.
set -eu
export LC_ALL=C.UTF-8 TZ=UTC
HERE=$(cd "$(dirname "$0")" && pwd)
PARENT=/tmp/fixture-C/ls-selinux-parent
P=$PARENT/ls-selinux
rm -rf "$PARENT"; mkdir -p "$P"; umask 022
printf 'alpha-text\n' > "$P/a.txt"
printf 'bravo-text-twenty\n' > "$P/b.txt"
chmod 644 "$P/a.txt"; chmod 664 "$P/b.txt"; chmod 775 "$P"
touch -d '2026-12-01 10:00:00' "$P/a.txt" "$P/b.txt" "$P"
touch -d '2026-12-01 10:00:00' "$P"
touch -d '2026-12-01 10:00:00' "$PARENT"
cd "$P"
ls -la | sed -E 's/^(-[rwxsStT-]{9}) /\1. /; s/^(d[rwxsStT-]{9}) /\1. /' > "$HERE/ls_selinux_dot_mark_synthetic.original"
