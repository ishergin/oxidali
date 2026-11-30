#!/bin/bash
set -euo pipefail

SUBNET=10.77.0
FIRST_HOST=10
HTTP_PORT=8080

usage() {
  echo "usage: nodes.sh start BINARY RUN_DIR NODES | start-one BINARY RUN_DIR NODE | stop-one RUN_DIR NODE | stop RUN_DIR" >&2
  exit 2
}

start_one() {
  local binary=$1 run=$2 i=$3
  local dir="$run/n$i" address="$SUBNET.$((FIRST_HOST + i))"
  mkdir -p "$dir/data"
  [[ -p "$dir/ctl" ]] || mkfifo "$dir/ctl"
  setsid nohup sleep infinity >"$dir/ctl" 2>/dev/null &
  echo $! >"$dir/holder.pid"
  setsid nohup ip netns exec "dalisim$i" env \
    DALI2RUST_DEV_SERVER_ADDR="$address:$HTTP_PORT" \
    DALI2RUST_DEV_SERVER_FLEET="${DALI_SIM_FLEET:-bench}" \
    DALI2RUST_DEV_DATA_DIR="$dir/data" \
    DALI2RUST_DEV_NODE_MAC="$i" \
    DALI2RUST_DEV_NODE_ADDRESS="$address" \
    DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT="$HTTP_PORT" \
    "$binary" <"$dir/ctl" >>"$dir/log" 2>&1 &
  echo $! >"$dir/node.pid"
}

stop_one() {
  local dir="$1/n$2"
  for pid in node holder; do
    [[ -f "$dir/$pid.pid" ]] && kill "$(cat "$dir/$pid.pid")" 2>/dev/null || true
    rm -f "$dir/$pid.pid"
  done
}

[[ $# -ge 2 ]] || usage
case $1 in
  start)
    [[ $# -eq 4 ]] || usage
    for ((i = 0; i < $4; i++)); do start_one "$2" "$3" "$i"; done
    ;;
  start-one)
    [[ $# -eq 4 ]] || usage
    start_one "$2" "$3" "$4"
    ;;
  stop-one)
    [[ $# -eq 3 ]] || usage
    stop_one "$2" "$3"
    ;;
  stop)
    for dir in "$2"/n*; do [[ -d "$dir" ]] && stop_one "$2" "${dir##*/n}"; done
    ;;
  *) usage ;;
esac
