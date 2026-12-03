#!/bin/bash
# Builds fixture /tmp/fixture-C/ls-la-entry2/work/ from scratch and captures the
# COMPLETE output of `ls -la` (no path argument) into ls_la_entry2_sample.original.
set -eu
export LC_ALL=C.UTF-8 TZ=UTC
HERE=$(cd "$(dirname "$0")" && pwd)
PARENT=/tmp/fixture-C/ls-la-entry2
W=$PARENT/work
rm -rf "$PARENT"; mkdir -p "$W/commands" "$W/context" "$W/economy"
umask 022
python3 -I - "$W" <<'PY'
import sys, os
w = sys.argv[1]
def wr(name, n, ch):
    with open(os.path.join(w, name), "wb") as f:
        f.write((ch * (n - 1) + "\n").encode())
wr("config.rs", 3601, "c")
wr("filter.rs", 1631, "f")
wr("filter_dsl.rs", 2189, "d")
wr(".squeez-note", 42, "n")
wr("commands/cmd_a.rs", 301, "a")
wr("commands/cmd_b.rs", 402, "b")
PY
ln -s config.rs "$W/link-to-config.rs"
chmod 664 "$W"/config.rs "$W"/filter.rs "$W"/filter_dsl.rs "$W"/.squeez-note "$W"/commands/*.rs
chmod 775 "$W" "$W/commands" "$W/context" "$W/economy"
# fixed mtimes (UTC): files first, then directories (dir mtime changes when entries are added)
touch -h -d '2026-12-01 10:09:00' "$W/commands/cmd_a.rs"
touch -h -d '2026-12-01 10:09:30' "$W/commands/cmd_b.rs"
touch -d '2026-12-01 10:15:00' "$W/filter_dsl.rs"
touch -d '2026-12-01 14:01:00' "$W/filter.rs"
touch -d '2026-12-01 13:05:00' "$W/config.rs"
touch -d '2026-11-27 12:53:00' "$W/.squeez-note"
touch -h -d '2026-12-01 13:05:00' "$W/link-to-config.rs"
touch -d '2026-12-01 10:09:30' "$W/commands"
touch -d '2026-12-01 10:06:00' "$W/context"
touch -d '2026-11-27 12:53:00' "$W/economy"
touch -d '2026-12-01 10:05:00' "$W"
touch -d '2026-12-01 14:17:00' "$PARENT"
cd "$W"
ls -la > "$HERE/ls_la_entry2_sample.original"
