#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: kubectl is not installed on this machine (`kubectl version --client` exits 127).
# Renamed from dockertab_kubectl_pods_wide; the original text is kept as it was.
cat > "$D/dockertab_kubectl_pods_wide_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
NAME                READY   STATUS             RESTARTS     AGE   IP           NODE     NOMINATED NODE   READINESS GATES
api-server-0-0      1/1     Running            0            1d    10.42.0.17   node-a   <none>           <none>
grafana-68ac-f134   0/1     CrashLoopBackOff   4 (2m ago)   1d    10.42.1.9    node-b   <none>           <none>
SQUEEZ_SYNTH_EOF
