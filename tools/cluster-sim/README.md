# Cluster simulation

Several host dev servers on one isolated Ethernet segment form a cluster the way boards
do: each is the composed product stack on a simulated DALI wire of 64 gear, with the
production broadcast link. What a host node is and its options:
[10](../../documentation/architecture/10-build-release-and-tooling.md) §Host dev server.

The segment is a Linux bridge with no uplink and one network namespace per node, and a
node sends only to its own subnet's broadcast address, so no datagram leaves the machine. It needs Linux and root; under Windows it runs inside WSL.

| File | Does |
|---|---|
| `segment.sh up\|down N`, `impair\|clear\|cut\|mend` | the bridge `dalisim0` (`10.77.0.1`) and namespaces `dalisim0…N-1` at `10.77.0.10…`; loss, delay and a cut link |
| `nodes.sh start\|start-one\|stop-one\|stop` | a host dev server per namespace: its console on a FIFO `n<i>/ctl`, its output in `n<i>/log`, its slices in `n<i>/data` |
| `driver.py` | the scenarios over REST and the consoles; writes `report.json` |
| `load.py`, `automation.py`, `processor.py`, `measure.py` | latency and load on the same fleet, the loads of rules, scenes and schedules, the processor time, and the instruments of all; writes `report.json` |
| `run.sh BINARY RUN_DIR N [SCENARIO…]` | segment up, nodes up, driver, everything down; `DALI_SIM_DRIVER=load.py` runs the loads in place of the scenarios |

```bash
cargo build -p dali2rust-adapters --example host_dev_server
sudo tools/cluster-sim/run.sh "$PWD/target/debug/examples/host_dev_server" /tmp/dali-sim 8
```

Scenarios, in the default order: `prepare` (scan and bind 64 lamps per node), `join`,
`one-group` (one channel holding every lamp of every node), `dozens` (six channels of ten
lamps per node, commanded at once, and a slider), `caches`, `relay` (a lamp batch relayed
to every node), `rules` (a rule on one node drives the channel of all), `shared-wire`
(every node declared on node 0's wire), `records` (a channel made, renamed, deleted and
born again, a stale revision refused), `limits` (a block of sixteen filled, the seventeenth
refused), `scenes` (a cluster scene recalled on every wire), `lamp-command` (a neighbour's
lamp commanded, and refused once it is not shared), `inputs` (a button of one node seen by
all), `foreign` (a foreign master's group frame on one wire drives the rest),
`number-contest` (a later board takes a held number and waits), `loss` (a fifth of the
frames lost and delayed: a record still spreads, sequence gaps are counted, a command
after it reaches everyone), `partition` (a node cut from the segment with its gear alive:
the rest follow a command, the node is forgotten, returns and follows the next one),
`silent` (a node killed and returned), `counters` (the counters with no cause here
stay at zero) and `pair` (the last node becomes the standby of node 0 and shares its number:
a change reaches it, a write on it is refused, a cut network moves no role, it answers for
the node once node 0 is killed, both leading are named a split pair, and what was changed on
it is back on node 0 at the end; a change made only on node 0 while the standby was off is
not undone by it, and one made on both keeps node 0's version and is named on the standby).
Each records what it measured and the cluster counters that moved; a
scenario that times out is reported and the next one runs; one the fleet is too small for
is reported as not applicable and fails nothing.

`segment.sh impair N LOSS_PERCENT DELAY_MS | clear N` puts `netem` on the bridge's side of
every node's link, so each node loses its own share of what the others send, and takes it
off; `cut NODE | mend NODE` takes one node's link down and up.
The bench fleet carries the demo bus's two button devices, so a node can press one.

Two processes share no DALI wire: in `pair` the console command `controller 1 on|off` of the
standby plays its primary's answer to the arbitration question, so the scenario proves the
network's half of a pair, and the lamps of the two are not the same lamps. The pair on one
wire is proved by `tests/dali2rust-bdd/features/redundancy/pair-on-one-line.feature`.

## Latency and load

`load.py` scans and binds every node, puts all lamps into one channel and eight lamps of
every node into a zone of each node, turns the line time on, and then runs, in order:
`single` (one level at a time from every node in turn), `button` (a wall button of one
node drives its own lamp, then every lamp of the house, then the same with the button's
events kept from the neighbours), `kinds` (level, temperature, both, colour),
`background` (levels over a poller, open pages and both), `sliders` (one, two, four and
eight zones dragged at once), `page` (page requests to a node while a hand drags there),
`echo` (the WebSocket frames one command brings to an open page), `lamps` (every lamp
commanded by itself, by its own node and by one node for all), `contest` (two nodes
command one channel within 60 ms), `loss` (1, 5, 10 and 20 % of the datagrams lost),
`storm` (48 hands without a pause, then one command), `rooms` (a full table of rooms),
the automation loads below, `processor` (the processor time one command, key, page read
and second of polling take in the asked node and in its neighbour, whole and by thread)
and `long` (levels over a poller and open pages for `--long-s` seconds, with the memory of
the nodes).

The automation loads bring rules, scenes and schedules up to a controller's limits, and
each takes its rules and schedules away when it ends, while the scenes stay: `watch` (64 rules on every node hear every lamp
and never act), `answer` (one key answered by one rule, by the last of 64, by 64 rules
of one node and by 512 of all), `quarrel` (rules of two nodes, then 512 of all, answer
one key with different levels of the same channels), `steps` (one rule goes through the
zones with a pause between them), `pauses` (64 rules of one node pause at once, twice
what the engine keeps waiting, so half lose their second step), `chain` (a rule's lamp
wakes the next rule), `scenes` (64 lamps programmed beside house commands, 16 cluster
scenes recalled one by one and at once), `schedules` (a moving curve for each group no
channel holds, seven a node, over two ticks; those groups are empty, so only the wire
carries it) and `all-scenarios` (rules, schedules, a scene and the poller together, over
a tick).

A latency runs from the request to the end of the frame on each line, taken from the
node's own `trace`, so every node is measured by one clock. The host server accepts a
new connection only every 50 ms, so the loads open theirs before the clock starts and
keep them; a load that opens one per request measures that poll. What this does not show
is the board: its Ethernet driver, its flash, its ten sockets and its own processor. The
`processor` load counts this computer's microseconds, so it compares one kind of work with
another and needs the `--release` build, whose optimisation is the firmware's. A press
is counted from the event, so the button's own frame and the settling after it are not
in it. An unanswered question holds the simulated line up to 10 ms longer than a real
one.

The simulated gear is not persisted: a node that restarts finds empty gear, so `silent`
judges presence and the stored parts, not the wire.
