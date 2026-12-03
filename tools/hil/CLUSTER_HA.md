# Cluster in Home Assistant

The bench acceptance of ADR-037; the toolkit's runbook is [README.md](README.md), the
bench's safety rules [STRATEGY.md](STRATEGY.md) §4. `move` and `handover` change the
owner's Home Assistant and run only with the owner's go-ahead for that run.

| Variable | Meaning | Default |
| --- | --- | --- |
| `HIL_HA_CONFIG_DIR` | Home Assistant's configuration directory on `HIL_WB_SSH`; `read` and `move` read `.storage/core.entity_registry` and `.storage/core.device_registry` there | a reference bench's Home Assistant container |
| `HIL_ALLOW_HA_DEVICE_MOVE=1` | allow `move` (a go-ahead per run) | off |
| `HIL_ALLOW_FACE_HANDOVER=1` | allow `handover` (a go-ahead per run) | off |

The broker is read with `mosquitto_sub -F '%r %l %x %t'` over `HIL_WB_SSH`: the payload
comes in hex and the topic last, so a line holds one message whatever it carries, and the
length must match the payload, which tells an empty retraction apart from a config. A read accepts exit `0` and `27`
(`MOSQ_ERR_TIMEOUT`, printed as `Timed out` when `-W` expires, as mosquitto 2.x does);
any other exit, any other line on stderr (an ssh warning included) or a line that does not parse makes the
instrument unreadable. Neither the format codes nor the exit code is verified on the
reference bench's broker yet.

`cluster_ha_acceptance.py` checks what ADR-037 promises Home Assistant: every node
publishes its own entities, one node (the face) publishes the cluster's channels and scene
select, and an entity's `ha_device` setting chooses its device by moving it. It inspects
every node it can reach over REST: `HIL_BASE`, the peer when one is named, and each
`--extra-node URL`; a standby is read and left out, since its active unit publishes.

```bash
.venv/bin/python3 cluster_ha_acceptance.py read [--extra-node URL]
HIL_ALLOW_HA_DEVICE_MOVE=1 .venv/bin/python3 cluster_ha_acceptance.py move vl:N [--node URL]
HIL_ALLOW_FACE_HANDOVER=1 .venv/bin/python3 cluster_ha_acceptance.py handover [--extra-node URL]
.venv/bin/python3 cluster_ha_acceptance.py restore
```

The exit code is `0` green, `1` red and `2` invalid or inconclusive; a refused step (no
gate, an entity it cannot name, a restore record still held), an instrument that does not
answer and an unexpected error in the toolkit (printed with its traceback) are `2`, never
red. A write step that fails still puts back what it changed.

**`read`** writes nothing: it sends only `GET`, reads the broker only through
`mosquitto_sub` and Home Assistant only through `cat` of its registry files
(`test_cluster_ha_unit.py` runs it on a recording transport and fails on anything else).
It asserts that:

- every retained config under a node's `controller_id` carries `unique_id`
  `<controller_id>_<object_id>`, and its state, command and availability topics sit under
  `<state_topic_prefix>/<controller_id>/`;
- the nodes agree on the face: at most one reports `publishing`, every other one names it
  in `another_node_publishes`, and it is the lowest live node with `show_cluster` on; while
  one publishes the cluster availability topic is `online` and a cluster with records has
  cluster configs; while none does, retained cluster configs (a face that died or whose
  bridge stopped retracts nothing) stand under `offline`, and without them the topic is
  `offline` or absent;
- every entity's `device` identifiers follow its `ha_device` (lamps, groups, input
  devices, the node's scene select), one node's controller block is the same bytes on all
  its entities, and the cluster block is the same bytes on the face's entities and on
  every node's entities placed on the cluster;
- no retained config of an inspected node or of the cluster names an entity that does not
  exist: a virtual lamp, group, input instance, channel (number and birth mark), or a scene
  select with no scene exposed to Home Assistant;
- every virtual lamp with an entity has its retained config on a node that retains its
  discovery, and while a node publishes the cluster so do every channel record and, with a
  cluster scene, the cluster's scene select — for what REST names both before and after
  the broker reads; a group's and an input instance's config is not asked for, since REST
  does not say which of them the bridge announces;
- Home Assistant's registry holds an `mqtt` entity for each of these configs, under a
  device that carries the config's identifiers.

A retained message does not say who published it, so the face is identified by the nodes'
consensus, not by the broker. The run is **invalid** when a node, the broker's ssh or the
registry does not answer within the deadline, a bridge is not connected, a node that
should announce something (a lamp or group with an entity, an input instance, a scene in
the select, or the face's channels and cluster scenes) has none of its configs on the
broker (a blind read), the nodes do not share prefixes or one cluster name, a face state
stays `pending`, the retained configs or the cluster availability differ between two reads
some seconds apart, or the
registry has not stayed unchanged for 15 s within a minute (Home Assistant saves it about
10 s after a change). A dali2rust config of a controller not inspected, and a face that
is not among the inspected nodes, make the run inconclusive, not green. A config that is
not dali2rust's, parsable or not, is ignored. The broker keeps no retained message across its own restart, so a read just after
one sees an empty tree.

**`move E`** (`vl:N`, `group:N`, `input:N`, `scene-select`) moves one entity the owner
named Controller → Cluster → Controller on the owner's own discovery prefix. It refuses
a standby node and an entity that does not start on the controller, has no retained
config or no registry entry. For each leg it asserts that the entity's config is first retracted (empty
retained) and then published under the wanted device — a config under the new device with
no retraction before it is the in-place republish Home Assistant does not move — and that
Home Assistant keeps the entity's registry id and `entity_id` and files it under the new
device. Afterwards it puts the setting back and waits for the original retained configs,
byte for byte. While the entity sits on the cluster device its display name follows that
device.

**`handover`** turns `show_cluster` off on the face, waits for the next live node with the
setting on to report `publishing` and every other node to name it, then turns it back on
and waits for the face to return. Both the face and its successor must answer over REST.
Once the face is back it keeps watching for 20 s, then asserts over the whole run that no
cluster config was retracted and the cluster availability never left `online`, and that
the cluster's retained configs end byte for byte as they began. It refuses a cluster with
no retained cluster config.

Both write steps watch the broker with a live `mosquitto_sub` bounded by `-W`, so a killed
run leaves no subscriber behind on the broker's host; it runs on an ssh connection of its
own with keepalives, so a stalled link ends the subscriber instead of looking like a
quiet broker. Before its first write a step waits
until that subscriber has shown the retained configs it watches; a subscriber that never
shows them, exits early or prints an error makes the run invalid. A REST, broker or
registry error inside a wait is retried until its deadline.

Before its first write a step records in `state/cluster_ha/pending.json` of the main
checkout (a worktree shares it; a step refuses when git cannot name that checkout, or
while a record of the worktree's own is left) the node's
`controller_id`, the route, the field and the value it will put back, and removes the
file only after reading that value back from the node. While the file exists every write
step refuses to start. After a killed run only `restore` puts the value back: these
writes are not in a session's write log, so `hil state restore` leaves them as they are
(`--all` writes a whole saved snapshot back instead).
`restore` writes only to a node that still answers with the recorded `controller_id`,
reads the value back, keeps the file when either fails, and says `nothing to restore`
when there is no file. A write step that ends with the file still held names it. The file holds the value from before the killed run, so restoring
it later undoes whatever the owner chose for that setting since; when that is so, delete
the file instead. `hil state diff` on each written node shows what is left, since its
snapshots compare `ha_device` (virtual lamps, groups, input devices), `cluster_lamp`,
`scene_select_ha_device` and `new_entities_ha_device`.

On a firmware with the delivery ledger (ADR-037), `ha_guard` (the `ha_bridge` tier) moves
the bridge to `hiltest` and back, which changes the bridge's delivery identity twice: on
its way back every entity of the owner's is retracted and announced again once.
