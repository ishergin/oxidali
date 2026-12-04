#!/bin/bash
set -euo pipefail

BRIDGE=dalisim0
SUBNET=10.77.0
FIRST_HOST=10

usage() {
  echo "usage: segment.sh up NODES | down NODES | impair NODES LOSS_PERCENT DELAY_MS | clear NODES | cut NODE | mend NODE" >&2
  exit 2
}

MOST_NODES=200
MOST_LOSS_PERCENT=90
MOST_DELAY_MS=1000

numbers() {
  local word
  for word in "$@"; do [[ $word =~ ^(0|[1-9][0-9]*)$ ]] || usage; done
}

[[ $# -ge 2 ]] || usage
numbers "${@:2}"
nodes=$2
((nodes <= MOST_NODES)) || usage

bridged_traffic() {
  command -v iptables >/dev/null || return 0
  iptables "$1" FORWARD -i "$BRIDGE" -o "$BRIDGE" -j ACCEPT 2>/dev/null || true
}

up() {
  ip link add "$BRIDGE" type bridge
  bridged_traffic -I
  ip addr add "$SUBNET.1/24" dev "$BRIDGE"
  ip link set "$BRIDGE" up
  for ((i = 0; i < nodes; i++)); do
    ns="dalisim$i"
    ip netns add "$ns"
    ip link add "dsim$i" type veth peer name eth0 netns "$ns"
    ip link set "dsim$i" master "$BRIDGE"
    ip link set "dsim$i" up
    ip -n "$ns" link set lo up
    ip -n "$ns" addr add "$SUBNET.$((FIRST_HOST + i))/24" brd "$SUBNET.255" dev eth0
    ip -n "$ns" link set eth0 up
  done
}

down() {
  for ns in $(ip netns list | awk '$1 ~ /^dalisim[0-9]+$/ { print $1 }'); do
    ip netns pids "$ns" | xargs -r kill 2>/dev/null || true
    ip netns del "$ns" 2>/dev/null || true
  done
  for link in $(ip -o link show | awk -F': ' '$2 ~ /^dsim[0-9]+(@|$)/ { sub(/@.*/, "", $2); print $2 }'); do
    ip link del "$link" 2>/dev/null || true
  done
  bridged_traffic -D
  ip link del "$BRIDGE" 2>/dev/null || true
}

impair() {
  local loss=$1 delay=$2
  ((loss <= MOST_LOSS_PERCENT && delay <= MOST_DELAY_MS)) || usage
  for ((i = 0; i < nodes; i++)); do
    tc qdisc replace dev "dsim$i" root netem loss "$loss%" delay "${delay}ms"
  done
}

clear_impairment() {
  for ((i = 0; i < nodes; i++)); do
    tc qdisc del dev "dsim$i" root 2>/dev/null || true
  done
}

case $1 in
  up) [[ $# -eq 2 ]] && ((nodes >= 1)) || usage; up ;;
  down) [[ $# -eq 2 ]] || usage; down ;;
  impair) [[ $# -eq 4 ]] || usage; impair "$3" "$4" ;;
  clear) [[ $# -eq 2 ]] || usage; clear_impairment ;;
  cut) [[ $# -eq 2 ]] || usage; ip link set "dsim$2" down ;;
  mend) [[ $# -eq 2 ]] || usage; ip link set "dsim$2" up ;;
  *) usage ;;
esac
