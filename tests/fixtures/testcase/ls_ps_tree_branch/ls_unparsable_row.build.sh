#!/bin/bash
# Fixture: /tmp/fixture-C/ls-odd/ls_odd/ holds "fine.txt" and a file whose name
# contains a real LF ("odd" LF "name.txt"). GNU ls prints the name raw when stdout
# is not a terminal, so the second half lands on its own physical line: that
# line is the unparsable row. Command recorded: `ls -la ls_odd`.
set -eu
export LC_ALL=C.UTF-8 TZ=UTC
HERE=$(cd "$(dirname "$0")" && pwd)
P=/tmp/fixture-C/ls-odd
rm -rf "$P"; mkdir -p "$P/ls_odd"; umask 022
printf 'fine fine\n' > "$P/ls_odd/fine.txt"
printf 'odd name!\n' > "$P/ls_odd/$(printf 'odd\nname.txt')"
chmod 664 "$P/ls_odd/fine.txt" "$P/ls_odd/$(printf 'odd\nname.txt')"
chmod 775 "$P/ls_odd"
touch -d '2026-12-01 10:00:00' "$P/ls_odd/fine.txt" "$P/ls_odd/$(printf 'odd\nname.txt')"
touch -d '2026-12-01 10:00:00' "$P/ls_odd"
touch -d '2026-12-01 10:00:00' "$P"
cd "$P"
ls -la ls_odd > "$HERE/ls_unparsable_row.original"
