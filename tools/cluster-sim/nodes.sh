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
  setsid nohup env DALI_SIM_NODE_DIR="$dir" bash -c 'exec sleep infinity >"$1"' holder "$dir/ctl" >/dev/null 2>&1 &
  echo $! >"$dir/holder.pid"
  setsid nohup ip netns exec "dalisim$i" env \
    DALI_SIM_NODE_DIR="$dir" \
    DALI2RUST_DEV_SERVER_ADDR="$address:$HTTP_PORT" \
    DALI2RUST_DEV_SERVER_FLEET="${DALI_SIM_FLEET:-bench}" \
    DALI2RUST_DEV_DATA_DIR="$dir/data" \
    DALI2RUST_DEV_NODE_MAC="$i" \
    DALI2RUST_DEV_NODE_ADDRESS="$address/24" \
    DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT="$HTTP_PORT" \
    "$binary" <"$dir/ctl" >>"$dir/log" 2>&1 &
  echo $! >"$dir/node.pid"
}

ours() {
  local pid=$1 dir=$2
  [[ -r "/proc/$pid/environ" ]] && grep -Fxq -- "DALI_SIM_NODE_DIR=$dir" < <(tr '\0' '\n' <"/proc/$pid/environ")
}

stop_one() {
  local dir="$1/n$2" pid
  for kind in node holder; do
    [[ -f "$dir/$kind.pid" ]] || continue
    pid=$(cat "$dir/$kind.pid")
    if ours "$pid" "$dir"; then kill "$pid" 2>/dev/null || true; fi
    rm -f "$dir/$kind.pid"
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
