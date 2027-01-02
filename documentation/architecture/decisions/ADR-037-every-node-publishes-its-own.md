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
availability and last will, under the device the operator chose for the entity. Enabling
the cluster, being the face, another node being the face and a face falling silent
change none of these bytes. A Home Assistant
command to a lamp, group or scene select reaches that entity's own node on its own topic
and takes the ordinary path of that node's bridge.

### The face publishes only what no node has

The face is the lowest live node whose Home Assistant setting `show_cluster` is on; the
setting, its hello and the arbitration are ADR-035's. The face publishes one Home Assistant
device, `DALI cluster {name}`, identified by `dali-cluster-{tag:08x}`, with two kinds of
entity:

- a channel, a `light` whose `unique_id` carries the channel's number and birth mark, with
  brightness and colour; an unknown state is `{"state":null}`, never off; a channel of kind
  `switch` is a Home Assistant `switch` instead
  ([ADR-039](ADR-039-a-cluster-channel-without-lamps.md));
- the cluster's scene select, one `select` of the cluster's scenes.

Their topics live under `{state_topic_prefix}/dali-cluster-{tag:08x}/`, their availability
is one cluster topic there, and a command on them becomes a `ClusterCommandCommand` from
`HomeAssistant`. The face publishes nothing of another node's lamps or input devices, and
nothing of its own beyond what any node publishes. A node that is the face publishes its
own entities and the shared ones in one session.

### An entity may be shown under the cluster's device

Each lamp, group, input device and scene select carries a Home Assistant device setting:
its controller, the default, or the cluster. An entity on the cluster's device is still
published by its own node on its own topics with its own `unique_id`, availability and
commands; only its config's device block is the cluster's, built by the face's builder, and
a scene select there is named after its controller. A node whose stored cluster settings
are off or unnamed shows everything under its controller. A node-wide default is written
into an entity's setting when the entity is created, so changing it moves nothing.

Home Assistant moves an entity to another device only when its config is first removed;
a config republished with another device block leaves the entity where it was. A change
of device is therefore an empty retained config, then the config with the new device
block, carried as one unit per entity — every entity of an input device together — at the
face's pace. The registry keeps what the bridge last delivered under which device, so a
move survives a reconnect, a refused publish and a restart, and every cause of a
difference — the setting, enabling, disabling or renaming the cluster, an import — is the
same move. A move first makes the entity unknown in the registry, then sends the empty
config; it counts as delivered only when the broker has answered a SUBSCRIBE sent after
its last config on the same connection. A session lost before that answer, or a device
wanted back meanwhile, therefore finds the entity unknown and moves it again. What a unit does not know it delivered — nothing recorded, a record
under another cluster, a record made under another controller id, discovery prefix or
broker, a unit that has just changed role, or, in a redundant pair, any record carried
across a start — it moves, even to its controller, since the other unit of a pair
publishes the same entities and may have moved one while this unit was off.

The device block a node publishes for its own entity on the cluster is byte for byte the
one the face publishes for the shared entities: one builder makes both, so Home Assistant
shows one cluster device. That device therefore appears as soon as one node places an
entity on it, whether or not any node is the face.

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

### What was deleted while no face held it

A face retracts what the cluster no longer has, including what was deleted while no face
existed or while the face's broker session was down.

- A channel's topic carries its birth mark, which the home node's registry keeps only
  while the channel lives. Deleting a channel therefore leaves a tombstone, the deleted
  channel's birth mark, in the home node's block: stored in the cluster settings slice by
  the same write as the delete and announced to the neighbours in the node's info set. A
  tombstone is one per number: the next delete of that number replaces it, and a node that
  changes its number forgets the tombstones of its former block. A face that holds the
  home node's info set, heard live or shown from the cache, publishes one empty retained config on the tombstone's topic per bridge
  session unless that topic is the live channel's. Two deletes of one number with no face
  in between leave the first channel in Home Assistant.
- The scene select's topic is fixed, so a tombstone cannot say whether a node not heard
  yet still has scenes. The face keeps the mask of the nodes whose scenes its published
  select held and retracts an empty select only when it holds that mask and hears every
  node in it now: its own node, or a node it hears live, never a silent node shown from
  the cache. A node of a taken mask counts only on an info set that arrived after the mask
  was taken. A node leaves the mask only on that evidence. The face publishes a select
  whose mask grew only once its own info set, sent under its present node number, shows
  the grown mask, and states the mask again while it does not.
- The mask travels in info sets. The face announces it, and a node in `pending` keeps
  announcing what it announced before. A node that stops being the face keeps announcing
  its last mask until an info set of the face it then sees shows every node of that mask,
  and announces none after that; only a whole set that it began to receive after it
  stepped aside counts, and none while a newer set of that face lost a page. While no node
  is the face it keeps announcing it. A new cluster name or a restart drops the mask; a new
  node number, a disabled cluster or a lost link keep it. Every other node announces none.
- A node that becomes the face takes the mask every node announces and the mask its own
  node holds to announce, whether or not its last sent info set showed it, and later takes the nodes another node's newer info set announces that its mask lacks. The
  mask passes to the session that follows a lost connection under the same cluster tag.
  While any node the face heard when it took over holds a newer info set in part (any
  page of it arrived, the set did not arrive whole), the face retracts nothing, and it
  takes that node's mask once such a set arrives whole. If that node is forgotten first,
  the face does not retract the select until it stops being the face, reboots or the
  cluster tag changes. With no mask the select is never retracted.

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
  more: with the face's channels and scene select while some node is the face and the
  cluster has a channel or a scene, and with every node's entities placed on it while
  their node is up; a cluster device holding only placed entities exists without a
  face. A node whose bridge is off or has no
  broker is not in Home Assistant at all; no other node shows its lamps or inputs.
- A channel or cluster-scene command sent while no node is subscribed to the cluster's
  command topics is lost; the face's design bounds that gap during a handover.
- The setting in hello does not say the node reaches the broker. A live node with the
  setting on that has no broker session is the face nobody sees: its neighbours state
  nothing, and the retained `online` of a face that died before it stays until a node with
  a broker becomes the face.
- A tombstone costs no extra flash write, at most 16 entries in the cluster settings
  slice and one info element per channel number. The face's record of retracted tombstones
  lives in its session, so every new bridge session and every new face retracts every
  known tombstone again: up to 128 empty publishes at the face's pace.
- When in doubt the select stays. A face with no mask leaves an emptied select in Home
  Assistant; a node removed with Forget stays in the mask, so an emptied select holding
  its scenes stays too. A node that changes its number leaves its former number in the
  mask: nothing is heard live under that number again, so an emptied select holding scenes
  stays, and every later face takes that number with the mask. A former face whose
  successor never states a mask (the successor's bridge is off) announces its mask until
  its cluster name changes, it restarts or it is the face again; the extra nodes only keep
  a select. A node the face heard when it took over that died in the middle of an info
  set, or whose newer set lost a page before it died, holds every retraction back for the
  face's whole tenure.
- While the select waits for the face's own info set to show the grown mask, the face
  checks it on every bridge worker turn and states the mask on the bus once a second; an
  info set whose last page was not sent holds the select back until the next set, at the
  latest the periodic refresh.
- Two windows are known in which a live select is retracted. In both its config is
  emptied, Home Assistant removes the entity, and the face publishes the select again
  once the node of its scenes is heard, which Home Assistant creates anew.
  - Info sets are not acknowledged. A node lacks the nodes that the latest info set of a
    node announcing a mask (the face, or a former face handing it over) added when it
    received no page of that set, or when that node was forgotten after part of the set
    arrived and the face changed, rebooted or changed cluster tag since. If the announcing
    node dies before its next set, and that node becomes or is the face without hearing
    the node of the added scenes, it retracts the select that looks empty to it.
  - A reboot loses a mask that no other node announces: after a site-wide power cut,
    after the face reboots before another node took over, after a node reboots once the
    face died and then becomes the face, or when a former face reboots before an info set
    of the new face showed its mask. The face then publishes the select from what it
    hears; if the user deletes every visible scene while a node with other scenes is still
    down, the face retracts that select.
- Retained topics a broker holds for entities that no node publishes any more — another
  node's lamps or inputs proxied under the cluster's device, their `n{k}/…` state and
  availability — stay there; the firmware does not clean them.
- A move empties an entity's config for a moment; Home Assistant keeps its name, area
  and history because the same `unique_id` comes back. An entity whose node dies in the
  middle of a move stays removed until that node finishes it.
- The design of the face is in
  [`home-assistant-face`](../../product-design/runtime-modules/cluster/home-assistant-face.md).
