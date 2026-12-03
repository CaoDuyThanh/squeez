#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: systemd 245 short format zero-pads the day in the prefix ("Dec 01", "Oct 06" seen on this machine); a space-padded prefix ("Dec  1") is never printed. Padded days appear only inside message text (e.g. Xorg "Time: Tue Oct  6").
# Content carried over from the previous row text; the builder only writes the file.
cat > "$D/journal_english_padded_day_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
Dec  1 15:07:21 thanh a[1]: item 0
Dec  1 15:07:22 thanh a[1]: item 1
Dec  1 15:07:23 thanh a[1]: item 2
Dec  1 15:07:24 thanh a[1]: item 3
Dec  1 15:07:25 thanh a[1]: item 4
Dec  1 15:07:26 thanh a[1]: item 5
SQUEEZ_SYNTH_EOF
