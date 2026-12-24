#!/bin/bash
# arm.sh LABEL STYLE MODEL.gguf [compare.py options]: runs one model on the processor at the lowest priority, asks it all sentences, stops it.
# HEARD=ultra asks it what that speech model heard in the real recordings instead.
set -uo pipefail
B=/mnt/models/fernsay-bench; HERE=$(cd "$(dirname "$0")" && pwd); PORT=${PORT:-8099}
L=$1 S=$2 M=$3; shift 3
mkdir -p $B/raw $B/logs
BIN=$(find $B/llama -name llama-server | head -1)
nice -n 19 "$BIN" -m "$B/$M" --host 127.0.0.1 --port $PORT -t "${T:-6}" -c 4096 -np 1 --jinja  -cms 0 -b 64 -ub 64 --no-ui --device none -ngl 0 --cache-ram 256 > $B/logs/$L.log 2>&1 &
P=$!; trap 'kill $P 2>/dev/null; wait $P 2>/dev/null' EXIT
for _ in $(seq 120); do curl -sf http://127.0.0.1:$PORT/health >/dev/null && break; kill -0 $P 2>/dev/null || { echo "DIED $L"; tail -5 $B/logs/$L.log; exit 1; }; sleep 0.5; done
if [ -n "${HEARD:-}" ]; then python3 "$HERE/spoken.py" run "$HEARD" "$L" "$S" --url http://127.0.0.1:$PORT
else python3 "$HERE/compare.py" run "$L" "$S" --url http://127.0.0.1:$PORT "$@"; fi
grep VmHWM /proc/$P/status | sed "s/^/$L /" | tee -a $B/logs/memory.txt
