#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: kubectl is not installed on this machine (`kubectl version --client` exits 127).
# Renamed from dockertab_kubectl_pods; the original text is kept as it was.
cat > "$D/dockertab_kubectl_pods_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
NAME                READY   STATUS             RESTARTS     AGE
api-server-0-0      1/1     Running            0            1d
grafana-68ac-f134   0/1     CrashLoopBackOff   4 (2m ago)   1d
worker-1a2b-3c4d    1/1     Running            1            1d
SQUEEZ_SYNTH_EOF
