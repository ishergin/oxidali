# Cluster simulation

Several host dev servers on one isolated Ethernet segment form a cluster the way boards
do: each is the composed product stack on a simulated DALI wire of 64 gear, with the
production broadcast link. What a host node is and its options:
[10](../../documentation/architecture/10-build-release-and-tooling.md) §Host dev server.

The segment is a Linux bridge with no uplink and one network namespace per node, and a
node sends only to its own subnet's broadcast address, so no datagram leaves the machine. It needs Linux and root; under Windows it runs inside WSL.

| File | Does |
|---|---|
| `segment.sh up\|down N` | the bridge `dalisim0` (`10.77.0.1`) and namespaces `dalisim0…N-1` at `10.77.0.10…` |
| `nodes.sh start\|start-one\|stop-one\|stop` | a host dev server per namespace: its console on a FIFO `n<i>/ctl`, its output in `n<i>/log`, its slices in `n<i>/data` |
| `driver.py` | the scenarios over REST and the consoles; writes `report.json` |
| `run.sh BINARY RUN_DIR N [SCENARIO…]` | segment up, nodes up, driver, everything down |

```bash
cargo build -p dali2rust-adapters --example host_dev_server
sudo tools/cluster-sim/run.sh "$PWD/target/debug/examples/host_dev_server" /tmp/dali-sim 8
```

Scenarios, in the default order: `prepare` (scan and bind 64 lamps per node), `join`,
`one-group` (one channel holding every lamp of every node), `dozens` (six channels of ten
lamps per node, commanded at once, and a slider), `caches`, `relay` (a lamp batch relayed
to every node), `rules` (a rule on one node drives the channel of all), `shared-wire`
(every node declared on node 0's wire) and `silent` (a node killed and returned). Each
records what it measured and the cluster counters that moved; a scenario that times out
is reported and the next one runs.

The simulated gear is not persisted: a node that restarts finds empty gear, so `silent`
judges presence and the stored parts, not the wire.
