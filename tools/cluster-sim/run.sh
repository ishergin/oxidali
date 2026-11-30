#!/bin/bash
set -euo pipefail

usage() {
  echo "usage: run.sh BINARY RUN_DIR NODES [SCENARIO...]" >&2
  exit 2
}

[[ $# -ge 3 ]] || usage
here=$(cd "$(dirname "$0")" && pwd)
binary=$1 run=$2 nodes=$3
shift 3

cleanup() {
  "$here/nodes.sh" stop "$run" || true
  "$here/segment.sh" down "$nodes" || true
}
trap cleanup EXIT

rm -rf "$run"
mkdir -p "$run"
"$here/segment.sh" down "$nodes"
"$here/segment.sh" up "$nodes"
"$here/nodes.sh" start "$binary" "$run" "$nodes"
for ((i = 0; i < nodes; i++)); do
  until curl -s -m 2 "http://10.77.0.$((10 + i)):8080/api/v1/health" | grep -q '"status":"ok"'; do sleep 0.2; done
done
python3 "$here/driver.py" --nodes "$nodes" --run-dir "$run" --binary "$binary" --report "$run/report.json" "$@"
