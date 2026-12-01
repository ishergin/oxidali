# ADR-037: Every node publishes its own; the face publishes only the shared entities

Status: Accepted; replaces ADR-035 §Home Assistant sees one device
Date: 2026-11-30

## Context

[ADR-035](ADR-035-cluster-of-installations-over-udp.md) joins installations into a cluster
whose channels and scenes are records no single node owns. Home Assistant needs an entity
for each of them, and each node already publishes its own lamps, groups, scene select and
input devices through its bridge
([`mqtt-home-assistant`](../../product-design/runtime-modules/mqtt-home-assistant/README.md)).

Forces:

- Home Assistant keys an entity by its `unique_id` and keeps its name, area and history
  only while that stays. An entity whose discovery config is emptied is deleted with them.
- A node's entities are known only to that node: their configuration, their state and
  whether they can be commanded. Another node sees them through the cluster cache, which is
  whole only while the node is heard.
- One MQTT connection carries one last will.
- Enabling the cluster or choosing which node shows it must not cost an installation its
  Home Assistant setup.

## Decision

### A node's own entities never depend on the cluster

Every node publishes its own lamps, groups, scene select and input devices as it does
without a cluster: the same `unique_id`, discovery topic, state and command topics,
availability, device and last will. Enabling the cluster, being the face, another node
being the face and a face falling silent change none of these bytes. A Home Assistant
command to a lamp, group or scene select reaches that entity's own node on its own topic
and takes the ordinary path of that node's bridge.

### The face publishes only what no node has

The face is the lowest live node whose Home Assistant setting `show_cluster` is on; the
setting, its hello and the arbitration are ADR-035's. The face publishes one Home Assistant
device, `DALI cluster {name}`, identified by `dali-cluster-{tag:08x}`, with two kinds of
entity:

- a channel, a `light` whose `unique_id` carries the channel's number and birth mark, with
  brightness and colour; an unknown state is `{"state":null}`, never off;
- the cluster's scene select, one `select` of the cluster's scenes.

Their topics live under `{state_topic_prefix}/dali-cluster-{tag:08x}/`, their availability
is one cluster topic there, and a command on them becomes a `ClusterCommandCommand` from
`HomeAssistant`. The face publishes nothing of another node's lamps or input devices, and
nothing of its own beyond what any node publishes. A node that is the face publishes its
own entities and the shared ones in one session.

### One will, on the node's own topic

The last will of every node, the face included, is on the node's own availability topic,
so a node that dies takes exactly its own entities offline. The face publishes `online` on
the cluster's availability topic when it becomes the face and answers an `offline` it finds
there with `online`. Leaving the face for another face retracts nothing and publishes
nothing on the cluster topic; leaving it while no node takes it over, or renaming the
cluster, publishes `offline` there and retracts the channels and the scene select at the
face's pace; a face whose bridge stops publishes `offline` there and retracts nothing.

A face that dies cannot leave, and its will is on its own topic. Every other node of the
cluster sees it fall silent: the next live node with the setting on becomes the face and
publishes the same entities on the same topics with the same bytes, `online` included;
with no such node, a node that saw the face fall silent publishes `offline` on the cluster
topic when it sees that and again in each new bridge session while it lasts. A node states
only a silence; a face that turns its cluster off or becomes a standby stops sending
datagrams, so its neighbours see it fall silent and repeat the retained `offline` its own
leave publishes; so does a successor's clean leave while the dead face's board is still
shown. A face that is in fact alive, cut off only from the cluster's datagrams,
answers that `offline` with `online`.

### Shared prefixes

The face builds the cluster's topics from its own `discovery_prefix` and
`state_topic_prefix`, so every node that may be the face shares them; then a new face
publishes the same channels under the same topics.

## Consequences

- No node retracts or republishes its own discovery because of the cluster, so the bridge
  keeps no role in which a node's own entities are withheld. The face reads only the
  cluster's records; its marks are one per channel and one for the scene select. Its pace
  is in the face's design below.
- Becoming or leaving the face happens inside the node's bridge session: the node
  subscribes to or unsubscribes from the cluster's command topics and never reconnects for
  it.
- A Home Assistant installation shows each node as its own device and the cluster as one
  more, the latter only while some node is the face and the cluster has a channel or a
  scene. A node whose bridge is off or has no
  broker is not in Home Assistant at all; no other node shows its lamps or inputs.
- A channel or cluster-scene command sent while no node is subscribed to the cluster's
  command topics is lost; the face's design bounds that gap during a handover.
- The setting in hello does not say the node reaches the broker. A live node with the
  setting on that has no broker session is the face nobody sees: its neighbours state
  nothing, and the retained `online` of a face that died before it stays until a node with
  a broker becomes the face.
- Retained topics a broker holds for entities that no node publishes any more — another
  node's lamps or inputs proxied under the cluster's device, their `n{k}/…` state and
  availability — stay there; the firmware does not clean them.
- The design of the face is in
  [`home-assistant-face`](../../product-design/runtime-modules/cluster/home-assistant-face.md).
