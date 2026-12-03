#!/bin/bash
set -eu
D=$(cd "$(dirname "$0")" && pwd)
# SYNTHETIC (not a real capture). Reason: kubectl is not installed on this machine (`kubectl version --client` exits 127).
# Renamed from dockertab_kubectl_ns; the original text is kept as it was.
cat > "$D/dockertab_kubectl_ns_synthetic.original" <<'SQUEEZ_SYNTH_EOF'
NAME           STATUS   AGE
default        Active   120d
cert-manager   Active   12d
SQUEEZ_SYNTH_EOF
