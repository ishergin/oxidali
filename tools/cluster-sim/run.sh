#!/bin/bash
set -euo pipefail

usage() {
  echo "usage: run.sh BINARY RUN_DIR NODES [SCENARIO...]" >&2
  exit 2
}

[[ $# -ge 3 ]] || usage
unset http_proxy https_proxy HTTP_PROXY HTTPS_PROXY
here=$(cd "$(dirname "$0")" && pwd)
binary=$1 run=$2 nodes=$3
shift 3

cleanup() {
  "$here/nodes.sh" stop "$run" || true
  "$here/segment.sh" down "$nodes" || true
}
trap cleanup EXIT

MARKER=.dali-cluster-sim
HEALTH_DEADLINE_S=60

if [[ -e "$run" ]]; then
  [[ -f "$run/$MARKER" ]] || { echo "run.sh: $run exists and is not a simulation's run directory" >&2; trap - EXIT; exit 2; }
  "$here/nodes.sh" stop "$run" || true
  rm -rf "$run"
fi
mkdir -p "$run"
touch "$run/$MARKER"
"$here/segment.sh" down "$nodes"
"$here/segment.sh" up "$nodes"
"$here/nodes.sh" start "$binary" "$run" "$nodes"
for ((i = 0; i < nodes; i++)); do
  deadline=$((SECONDS + HEALTH_DEADLINE_S))
  until curl -s -m 2 "http://10.77.0.$((10 + i)):8080/api/v1/health" | grep -q '"status":"ok"'; do
    ((SECONDS < deadline)) || { echo "run.sh: node $i did not start: $(tail -n 3 "$run/n$i/log")" >&2; exit 1; }
    sleep 0.2
  done
done
python3 "$here/${DALI_SIM_DRIVER:-driver.py}" --nodes "$nodes" --run-dir "$run" --binary "$binary" --report "$run/report.json" "$@"
