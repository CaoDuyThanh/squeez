#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: the journal of this machine has one host (thanh); a host change needs entries from a second host merged in, which this command does not show here.
# Content carried over from the previous row text; the builder only writes the file.
cat > "$D/journal_host_change_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
Dec 01 15:07:21 thanh a[1]: item 0
Dec 01 15:07:22 thanh a[1]: item 1
Dec 01 15:07:23 thanh a[1]: item 2
Dec 01 15:07:24 thanh a[1]: item 3
Dec 01 15:07:25 thanh a[1]: item 4
Dec 01 15:07:26 thanh a[1]: item 5
Dec 01 15:07:27 other a[1]: item 0
Dec 01 15:07:28 other a[1]: item 1
Dec 01 15:07:29 other a[1]: item 2
SQUEEZ_SYNTH_EOF
