#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: kubectl is not installed on this machine (`kubectl version --client` exits 127).
# Renamed from dockertab_kubectl_svc; the original text is kept as it was.
cat > "$D/dockertab_kubectl_svc_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
NAME         TYPE           CLUSTER-IP    EXTERNAL-IP   PORT(S)        AGE
kubernetes   ClusterIP      10.96.0.1     <none>        443/TCP        120d
api          LoadBalancer   10.96.12.40   203.0.113.5   80:31080/TCP   3d
SQUEEZ_SYNTH_EOF
