# ADR-036: Cluster targets in the rule language

Status: Accepted; amends ADR-016 and ADR-035
Date: 2026-11-28

## Context

[ADR-035](ADR-035-cluster-of-installations-over-udp.md) built the cluster's channels, scenes,
lamps and input events and left rule targets across nodes to a stage with its own record.
What the stage finds in place:

- The rule language of [ADR-016](ADR-016-input-devices-and-rule-engine.md) names this
  node's lamps, groups, scenes and input devices: `lamp(N)`, `group(N)`, `scene(N)`,
  `input(dev=D, inst=I)` and `input(group=G, type=T)`, each with `adapter=N`. A stored
  document compiles whole: one error stops every rule of the node.
- A cluster channel or scene is a record, numbered below `CLUSTER_RECORD_NUMBER_COUNT`,
  that every node shares; a lamp of
  the cluster is a node, an adapter and a virtual lamp; an input event of another node
  arrives as `ClusterInputEventObservedEvent`. A command to the cluster is
  `ClusterCommandCommand`, and a channel command carries the record's birth mark beside
  its number.
- The lexer reads `1.6` as one decimal number.
- The rules engine derives a chain's depth from its own table of recent effects; no
  command it receives carries one.

## Decision

### Four targets, written with arguments

```
cluster.lamp(node, lamp[, adapter=N])
cluster.channel(n)
cluster.scene(n)
cluster.input(node, device, instance[, adapter=N])
cluster.input(node, group=G[, type=T][, adapter=N])
```

An address is written as arguments, never with dots: `cluster.lamp(1.6)` reads as one
decimal number, and the compiler refuses it with the form to write. Arguments are also
the local language's own form — the adapter is the same `adapter=N` qualifier, the input
takes the same positional or `dev=`/`inst=` numbers and the same group addressing — and
each number gets its own error position.

Each target is taken where its local twin is: a cluster lamp in the triggers, conditions
and light verbs of `lamp(…)`, a channel in those of `group(…)`, a cluster input in the
triggers and conditions of `input(…)`; a cluster scene is heard `recalled` and recalled,
on every node with a part of it or on one channel. What no cluster frame carries is
refused where it is written: a cluster target of HCL or of a local scene, a cluster
target read as a value, `apply` and `cycle` of a cluster scene, a device's own events
(power cycled, manual configuration changed), which stay on its node, and the actions of
an input device, which address the device on its own wire. The cluster's `All` target is
not offered: `broadcast` names this node's wire, and a cluster-wide broadcast gets its
own form when a case needs it.

### The same language, and no new `lang_id`

The four targets are an addition to `LANG_RULES_V1`. Every document stored before them
compiles and runs as it did, since `cluster` was an unknown word and no stored document
can contain it. ADR-016 is amended in place: a change that alters what a stored text
means is a new language with a new `lang_id`; an addition that no stored text can
contain stays in the language.

### Ranges at compile time, refusals with a cause at execution

The compiler checks the ranges, and only the ranges, from `dali2rust-domain`:
`CLUSTER_NODE_COUNT`, `CLUSTER_RECORD_NUMBER_COUNT`, `MAX_ADAPTERS`, `VIRTUAL_LAMP_COUNT`
and the Part 103 address limits of `dali::dev103`; the local limits a cluster target
shares come from the same home. It asks nothing that depends on another node — whether
the node exists, whether a channel has a record, whether a lamp is bound — because those
change without this node recompiling, and a document compiles whole: a silent neighbour
would stop every rule here.
A target that does not hold at execution is refused there, and the refusal names its cause
in the rule's status, its activation event and the dry-run probe.

### This node's number behaves as the local target

`cluster.lamp(k, …)` and `cluster.input(k, …)` where `k` is this node's number behave as
the local lamp or input. The engine decides it at match and at execution, from the node
number in the cluster settings, whether the cluster is enabled or not; the compiler and
the `NameResolver` never learn the node number. One document therefore compiles the same on every node, and a
renumbered node needs no recompile. A node does not receive its own events from the
network, and the sender refuses a lamp command naming its own node.

### A group linked to a channel reads the channel

A group of this node that holds a part of a channel is that channel wherever a rule reads
its state: a trigger (`becomes any_on`, `becomes all_off`), a condition (`any_on`,
`all_off`) and a value (`.any_on`, `.all_off`). While the group holds a part and the
cluster is on, the reading is the channel's aggregate; otherwise it is the own wire. An
optional second argument chooses the reading:

- `group(n)` is `group(n, cluster)`: every part of the channel. `any_on` holds once a
  fresh part has a lit member, whether or not its group was commanded; `all_off` only when
  every part is known and dark; anything else is unknown.
- `group(n, reachable)`: the parts of the nodes heard now, this node's own included. A
  silent neighbour's part leaves the reading, so `all_off` does not wait for it, and its
  last lit count is not believed.
- `group(n, local)`: the own wire, always.

`cluster.channel(n)` takes `cluster` and `reachable`; `local` is refused there, since the
own part is `group(n, local)`. The argument is written only where a rule reads state: an
action target, an HCL target and `member_count`, which counts the own wire's members,
refuse it. Actions do not change: a rule's action on a group reaches the channel only
through the `Rules` source of forwarding.

The group reads its channel while the cluster's socket is bound: enabled, with an
address and bound, the standby included. A node still listening or waiting reads the
channel, which is unknown until its neighbours are heard; a node that is off, has no
address or failed to bind reads its own wire. A part proven an orphan is no part, and the
group reads its own wire. A part whose record cannot be found is not the own wire either:
the part still says the group belongs to a channel, and the reading is refused with
`cluster_target_unknown`. A node the presence has forgotten holds no parts, so its part
leaves both readings. Rules read a part from its four counts — commanded, lit, known and
members — without the command: a member lamp switched on by itself, or through another
group it belongs to, makes the channel `any_on`, as it makes an unlinked group `any_on`.
The display of a channel keeps ADR-035's rule, which needs a command; the two verdicts
read the same counts, and no frame, slice or setting carries the second.

An unknown reading makes the condition false, with `cluster_state_unknown` in the dry-run
probe, and a value unevaluable. A trigger compares the reading with its last known value
(see the engine below); its baseline is dropped when the group's part moves to another
channel, the group is unlinked, the cluster stops reading channels, or the channel's
record cannot be found or carries another birth mark, so a change of source is no edge. A group read from its channel is a cluster trigger for the standby: it does not
fire there.

The argument is an addition no stored text contains: saved documents compile to the
same rules, the projection names `reads` only when it is not `cluster`, rules persist as
source text, so no slice version moves, and no node setting is added.

### No names in an address

A cluster address is numbers only. Another node renames its lamps and devices without
this node knowing, and a name would make this document's compile depend on a neighbour's
cache. The editor may offer a name and write the address.

### The engine

- An action publishes `ClusterCommandCommand` with the rules source and the activation's
  chain depth; the birth mark of a channel or a scene is looked up from its record by
  number at execution. The engine resolves a relative verb against the cache before it
  publishes, so the frame carries a verb the cluster carries.
- A refusal names its cause, `RulesPartialCause`, in the rule's `last_error`, the
  activation event's `partial` code and the `rules` feed's `cause`, and the dry-run probe:
  the standby (`controller_passive`), a cluster that is off or has no address, a silent
  node, an unknown target, an unknown state, a verb no frame carries, a neighbour's lamp
  that is not a cluster lamp (`lamp_not_shared`; its trigger and condition still read
  it). A node that still listens after its start takes a rule's command
  ([ADR-035](ADR-035-cluster-of-installations-over-udp.md) §Loops) and refuses only a
  relative verb that has no part here to run on. A refusal the cluster
  worker answers later — busy, no part, not running — reaches the rule's status and the
  feed when its confirmation arrives. None of them is a compile error.
- Conditions and triggers read the caches through one narrow read port; the engine keeps
  no copy of another node's state beyond the last value each watched lamp and channel had.
- Triggers wake on the cluster's state of lamps and channels, on the hint of a scene
  command and on `ClusterInputEventObservedEvent`. A cluster input trigger is input class:
  no default cooldown. Occupancy of a neighbour's sensor is inferred from its reports as
  for a local sensor: the first report that is not a still repeat is an edge, so a rule
  that turns light on for an occupied room acts after this node boots, and a sensor
  whose event filter sends movement may wake such a rule again in a room that stayed
  occupied. A neighbour that falls silent loses its occupancy and its last light value, so
  its first occupancy report after the silence is an edge and its first light value a new
  baseline, while an instance missing from its announced inventory keeps them.
- An unknown state wakes no trigger and makes a condition false. For a lamp the step
  from unknown to known after a boot, after a node returns or at a refresh is not an
  edge. A channel's reading — `cluster.channel(n)` and a linked group's — keeps its last
  known value across an unknown gap, so the first known value after it is an edge when it
  differs: `all_off` under `cluster` fires when the silent neighbour is heard again dark,
  and a neighbour that returns with its part lit fires `any_on`; a record that cannot be
  found drops it, and a record recreated under the same number starts a new one. A loaded rule takes the baselines of its groups and cluster targets when
  it loads, so the first change after the load is an edge.
- An action that needs the current state (`toggle`, a relative level or step) refuses
  when that state is unknown; a channel's `toggle` decides by its lit members. While the
  channel is unknown, our own part answers for it, so a silent neighbour does not stop our
  lamps; a node with no lamp in the channel refuses. `dim_alternate()` and
  `first_known(…)`, the question behind a key with several targets, take the same
  answer, the latter only after every target that is known whole. Written conditions and
  triggers keep the reading they name.
- The chain's depth travels in the command frame. A command of the rules class is
  written in the frame's second version, which carries the depth; every other command
  keeps the first, and a receiver decodes both. The version is per frame kind. On the
  receiving node the cluster worker publishes a hint event for every command it admits,
  before the state change arrives; a hint from a rules command seeds the engine's chain
  table with the target, this node's parts of it and the sending node, so a rule woken by
  that command starts one level deeper, and the chain is cut at the fifth activation, as
  a local chain is. A rule's command to a channel or a scene also keys every node that
  holds a part of it, and a command to a lamp the lamp's node; a state change of a
  neighbour's lamp is keyed by that node and a channel's by the nodes holding it, so a loop
  that answers a rule's cluster command through announced state is cut as well. The hint
  of a rules command this node sends — its own or a local one it forwards — seeds the chain
  the same way, so a forwarded group command and a rule that recalls its own part of the
  scene it hears are cut too. The node keys cut wide: any rule woken by that node's lamps
  within the chain window runs one level deeper.
- A rule's command to a local group is forwarded like the operator's when the `Rules`
  source of forwarding is switched on, and the forwarded frame carries the depth. The
  switch is off by default and no combination of settings is refused for it.
- A loop through anything that is not a rule (an operator, Home Assistant, a foreign
  master) gains no depth; the engine counts its consecutive rounds on one target and cuts
  it at `MAX_KEY_ROUNDS`.
- What neither catches: a link slower than the chain window, a change
  and its reversal that land between two reads of a neighbour's cache, and two nodes whose
  rules act only on their own lamps and hear each other only through announced state —
  no frame of lamp state carries a depth, so the default cooldown alone paces that loop.
- A late refusal travels as the cluster worker's confirmation, which the rules worker
  reads from a confirmations inbox of its own, every `CLUSTER_ANSWER_POLL_MS` while an
  answer is pending; a burst larger than the inbox between two reads drops it, and the
  drop shows in that subscriber's counter in `/api/v1/diagnostics`. An activation whose
  every action was a cluster command and was refused later is `refused`, otherwise
  `partial`. A refusal of a forwarded group command reaches no rule: the rule's own effect
  ran.
- Only the active controller of a pair runs rules: on the standby no cluster trigger
  fires and no cluster action is sent.
- The worker counts the cluster commands it publishes
  (`/api/v1/stats` `rules.cluster_commands_published`); a cut chain is the existing
  `chain_depth_exceeded`.

## Consequences

- The typed graph keeps its size: a cluster target fits beside the widest local variant,
  so the engine's frames do not grow. A test pins the sizes on the host.
- Eight trigger kinds, six condition kinds and one action kind join the registries; a
  cluster light action reuses the local `LightOp`, so a verb added for lamps is a verb for
  cluster lamps. The reading of a group or channel is a field of the group and channel
  kinds, not a kind of its own.
- A rule written for a local group reads the channel once its group is linked, without
  an edit, and the neighbours' parts count in it. A rule that must see only the own wire
  says `local`.
- A channel can be `any_on` for rules while Home Assistant shows its state unknown: a
  lamp lit without a command lights the first and leaves the second unknown.
- A rule can name a target that never exists; it is refused at each execution with its
  cause, not at the save.
- The forms the language takes are in
  [`cluster-targets.md`](../../product-design/runtime-modules/rules-engine/cluster-targets.md).
