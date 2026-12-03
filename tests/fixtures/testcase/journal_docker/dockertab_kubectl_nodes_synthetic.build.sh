#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: kubectl is not installed on this machine (`kubectl version --client` exits 127).
# Renamed from dockertab_kubectl_nodes; the original text is kept as it was.
cat > "$D/dockertab_kubectl_nodes_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
NAME     STATUS     ROLES           AGE    VERSION
node-a   Ready      control-plane   120d   v1.29.4
node-b   NotReady   <none>          120d   v1.29.4
SQUEEZ_SYNTH_EOF
