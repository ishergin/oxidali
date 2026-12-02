# Cluster in Home Assistant

The bench acceptance of ADR-037; the toolkit's runbook is [README.md](README.md), the
bench's safety rules [STRATEGY.md](STRATEGY.md) §4. `move` and `handover` change the
owner's Home Assistant and run only with the owner's go-ahead for that run.

| Variable | Meaning | Default |
| --- | --- | --- |
| `HIL_HA_CONFIG_DIR` | Home Assistant's configuration directory on `HIL_WB_SSH`; `read` and `move` read `.storage/core.entity_registry` and `.storage/core.device_registry` there | a reference bench's Home Assistant container |
| `HIL_ALLOW_HA_DEVICE_MOVE=1` | allow `move` (a go-ahead per run) | off |
| `HIL_ALLOW_FACE_HANDOVER=1` | allow `handover` (a go-ahead per run) | off |

The broker is read with `mosquitto_sub -F '%r %l %t %p'` over `HIL_WB_SSH`, so the payload
length tells an empty retraction apart from a config.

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
gate, an entity it cannot name) and an instrument that does not answer are `2`, never red.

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
- Home Assistant's registry holds an `mqtt` entity for each of these configs, under a
  device that carries the config's identifiers.

A retained message does not say who published it, so the face is identified by the nodes'
consensus, not by the broker. The run is **invalid** when a node, the broker's ssh or the
registry does not answer, a bridge is not connected, a node exposes lamps or groups but
none of its configs is on the broker (a blind read), the nodes do not share prefixes or
one cluster name, a face state stays `pending`, the retained configs differ between two
reads some seconds apart, or the registry keeps changing (Home Assistant writes it with a
delay). A dali2rust config of a controller not inspected makes the run inconclusive, not
green. The broker keeps no retained message across its own restart, so a read just after
one sees an empty tree.

**`move E`** (`vl:N`, `group:N`, `input:N`, `scene-select`) moves one entity the owner
named Controller → Cluster → Controller on the owner's own discovery prefix. It refuses
an entity that does not start on the controller, has no retained config or no registry
entry. For each leg it asserts that the entity's config is first retracted (empty
retained) and then published under the wanted device — a config under the new device with
no retraction before it is the in-place republish Home Assistant does not move — and that
Home Assistant keeps the entity's registry id and `entity_id` and files it under the new
device. Afterwards it puts the setting back and waits for the original retained configs,
byte for byte. While the entity sits on the cluster device its display name follows that
device.

**`handover`** turns `show_cluster` off on the face, waits for the next live node with the
setting on to report `publishing` and every other node to name it, then turns it back on
and waits for the face to return. Both the face and its successor must answer over REST.
It asserts that no cluster config is retracted and the cluster availability never leaves
`online` during either hand-over, and that the cluster's retained configs end byte for
byte as they began.

Each write step first writes `state/cluster_ha/pending.json` with the value it will put
back and removes it once put back; `restore` replays a file a killed step left. The step
restores only what it wrote; bracket a run with `hil state save` and `hil --peer state
save` and diff both afterwards. Their snapshots compare and restore `ha_device` (virtual
lamps, groups, input devices), `cluster_lamp`, `scene_select_ha_device` and
`new_entities_ha_device`.

On a firmware with the delivery ledger (ADR-037), `ha_guard` (the `ha_bridge` tier) moves
the bridge to `hiltest` and back, which changes the bridge's delivery identity twice: on
its way back every entity of the owner's is retracted and announced again once.
