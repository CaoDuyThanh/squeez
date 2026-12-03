#!/bin/bash
# Real captures of the `lsof` rows of tests/testcase.csv (rewrite.md entry 16, T-291).
# Each row's original is written to <outdir>/<row>.original and its command to
# <outdir>/<row>.command. The listeners are throw-away processes of this user on fixed
# loopback ports (47201-47221); they are stopped at the end.
#
# usage: builder.sh <outdir>
set -u
OUT=${1:?usage: builder.sh <outdir>}
mkdir -p "$OUT"
PIDS=()
cleanup() { for p in "${PIDS[@]:-}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT

# listen HOST PORT [udp]: a TCP listener (or a UDP socket) that stays up for the capture.
listen() {
  python3 -c '
import socket, sys, time
host, port, kind = sys.argv[1], int(sys.argv[2]), sys.argv[3]
family = socket.AF_INET6 if ":" in host else socket.AF_INET
s = socket.socket(family, socket.SOCK_DGRAM if kind == "udp" else socket.SOCK_STREAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind((host, port))
if kind != "udp":
    s.listen(5)
time.sleep(900)
' "$1" "$2" "${3:-tcp}" &
  PIDS+=($!)
}

run() {
  local name="$1"; shift
  printf '%s\n' "$*" > "$OUT/$name.command"
  "$@" > "$OUT/$name.original" 2>/dev/null
}

# ── listeners ────────────────────────────────────────────────────────────────
listen 127.0.0.1 47201
listen 127.0.0.1 47202 udp
listen ::1 47203
# A process whose name holds a space: lsof prints it escaped in COMMAND.
python3 -c '
import ctypes, socket, time
ctypes.CDLL(None).prctl(15, b"my proc", 0, 0, 0)
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", 47204)); s.listen(5); time.sleep(900)
' &
PIDS+=($!)
for p in $(seq 47210 47221); do listen 127.0.0.1 "$p"; done
sleep 1

# ── captures ─────────────────────────────────────────────────────────────────
run lsof_listen lsof -nP -iTCP:47201-47203 -sTCP:LISTEN
run lsof_udp lsof -nP -iUDP:47202
run lsof_ipv6 lsof -nP -iTCP:47203
run lsof_escaped_space lsof -nP -iTCP:47204
run lsof_many_listeners lsof -nP -iTCP:47210-47221 -sTCP:LISTEN

# A process of this user with no network option: not this layout.
sleep 900 </dev/null >/dev/null 2>&1 &
SLEEPER=$!
PIDS+=("$SLEEPER")
printf 'lsof -nP -p %s\n' "$SLEEPER" > "$OUT/lsof_no_i.command"
lsof -nP -p "$SLEEPER" > "$OUT/lsof_no_i.original" 2>/dev/null

echo "built in $OUT"
