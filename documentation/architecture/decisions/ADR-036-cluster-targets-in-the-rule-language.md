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
  it). A refusal the cluster
  worker answers later — busy, no part, not running — reaches the rule's status and the
  feed when its confirmation arrives. None of them is a compile error.
- Conditions and triggers read the caches through one narrow read port; the engine keeps
  no copy of another node's state beyond the last value each watched lamp and channel had.
- Triggers wake on the cluster's state of lamps and channels, on the hint of a scene
  command and on `ClusterInputEventObservedEvent`. A cluster input trigger is input class:
  no default cooldown. Occupancy of a neighbour's sensor is inferred from its reports, the
  first report being the baseline, as for a local sensor; a neighbour that falls silent
  loses that baseline and its last light value, so its return is a new baseline, while an
  instance missing from its announced inventory keeps them.
- An unknown state wakes no trigger — the step from unknown to known after a boot, after
  a node returns or at a refresh is not an edge — and makes a condition false.
- An action that needs the current state (`toggle`, a relative level or step) refuses
  when that state is unknown; a channel's `toggle` decides by its lit members.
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
- What depth does not catch: a link through anything that is not a rule (an operator,
  Home Assistant, a foreign master), a link slower than the chain window, a change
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
  cluster lamps.
- A rule can name a target that never exists; it is refused at each execution with its
  cause, not at the save.
- The forms the language takes are in
  [`cluster-targets.md`](../../product-design/runtime-modules/rules-engine/cluster-targets.md).
