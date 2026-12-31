import json
import re
import shlex
import subprocess
import threading
import time
from dataclasses import dataclass, field

from hil.sniffer import SSH_OPTS, ssh_argv
from hil.wait import wait_until

FNV_OFFSET_BASIS = 0x811C9DC5
FNV_PRIME = 0x01000193
U32 = 0xFFFFFFFF
CONTROLLER = "controller"
CLUSTER = "cluster"
PUBLISHING = "publishing"
ELSEWHERE = "another_node_publishes"
PENDING = "pending"
OFF = "off"
ONLINE = "online"
OFFLINE = "offline"
MQTT_DOMAIN = "mqtt"
DEVICE_KEY = '"device":'
SUB_FORMAT = "%r %l %x %t"
SUB_TIMED_OUT = 27
SUB_TIMED_OUT_LINE = "Timed out"
READ_COMMANDS = frozenset({"mosquitto_sub", "cat"})
SSH_FAILED = 255
RETAINED_WINDOW_S = 3
TAP_SSH_OPTS = ["-o", "ControlPath=none", "-o", "ServerAliveInterval=5",
                "-o", "ServerAliveCountMax=3"]
SSH_SLACK_S = 15.0
ENTITY_REGISTRY = ".storage/core.entity_registry"
DEVICE_REGISTRY = ".storage/core.device_registry"
LAMP = re.compile(r"a(\d+)_vl_(\d+)")
GROUP = re.compile(r"a(\d+)_group_(\d+)")
NODE_SELECT = re.compile(r"a(\d+)_scene_select")
INPUT = re.compile(r"a(\d+)_in(\d+)_(\d+)(_switch)?")
NIGHT = "night"
CHANNEL = re.compile(r"ch(\d+)_(\d+)_([0-9a-f]{8})")
FACE_SELECT = "scene_select"


def cluster_tag(name):
    value = FNV_OFFSET_BASIS
    for byte in name.encode("utf-8"):
        value = ((value ^ byte) * FNV_PRIME) & U32
    return value


def cluster_id(name):
    return "dali-cluster-%08x" % cluster_tag(name)


def raw_device_block(payload):
    at = payload.find(DEVICE_KEY)
    if at < 0:
        return None
    start = at + len(DEVICE_KEY)
    while start < len(payload) and payload[start].isspace():
        start += 1
    try:
        _value, end = json.JSONDecoder().raw_decode(payload, start)
    except ValueError:
        return None
    return payload[start:end]


def device_identifiers(payload):
    try:
        device = json.loads(payload).get("device") or {}
        return tuple(device.get("identifiers") or ())
    except (ValueError, AttributeError, TypeError):
        return None


@dataclass(frozen=True)
class ConfigTopic:
    component: str
    node_id: str
    object_id: str


def parse_config_topic(topic, discovery_prefix):
    parts = topic.split("/")
    if len(parts) != 5 or parts[0] != discovery_prefix or parts[4] != "config":
        return None
    return ConfigTopic(parts[1], parts[2], parts[3])


def node_id_of(topic, discovery_prefix):
    parsed = parse_config_topic(topic, discovery_prefix)
    return parsed.node_id if parsed else ""


def changed_topics(before, after):
    return sorted(set(before) ^ set(after)
                  | {t for t in set(before) & set(after) if before[t] != after[t]})


def tap_argv(cfg, remote_cmd):
    return ["ssh", *TAP_SSH_OPTS, *SSH_OPTS, cfg.wb_ssh, remote_cmd]


def parse_sub_line(line):
    fields = line.rstrip("\r\n").split(" ", 3)
    if len(fields) != 4 or fields[0] not in ("0", "1") or not fields[1].isdigit() \
            or not fields[3]:
        return None
    try:
        raw = bytes.fromhex(fields[2])
    except ValueError:
        return None
    if len(raw) != int(fields[1]):
        return None
    return fields[0] == "1", len(raw), fields[3], raw.decode("utf-8", "replace")


def sub_faults(stderr):
    return [line for line in stderr.decode("utf-8", "replace").splitlines()
            if line.strip() and line.strip() != SUB_TIMED_OUT_LINE]


def sub_command(filters, window_s=None):
    args = ["mosquitto_sub", "-F", SUB_FORMAT]
    if window_s is not None:
        args += ["-W", str(max(1, int(window_s)))]
    for topic_filter in filters:
        args += ["-t", topic_filter]
    return " ".join(shlex.quote(arg) for arg in args)


class BrokerReader:
    def __init__(self, cfg, run=None):
        self.cfg, self.run = cfg, run or subprocess.run

    def retained(self, filters, window_s=RETAINED_WINDOW_S):
        proc = self.run(ssh_argv(self.cfg, sub_command(filters, window_s)),
                        capture_output=True, timeout=window_s + SSH_SLACK_S)
        faults = sub_faults(proc.stderr)
        if proc.returncode not in (0, SUB_TIMED_OUT) or faults:
            raise InstrumentUnreadable("the broker over ssh exited %s: %s"
                                       % (proc.returncode, faults))
        out = {}
        for line in proc.stdout.decode("utf-8", "replace").splitlines():
            parsed = parse_sub_line(line)
            if parsed is None and line.strip():
                raise InstrumentUnreadable("the broker's subscriber printed %r" % line[:120])
            if parsed and parsed[0] and parsed[1] > 0:
                out[parsed[2]] = parsed[3]
        return out


@dataclass
class Message:
    at: float
    retained: bool
    length: int
    topic: str
    payload: str

    @property
    def empty(self):
        return self.length == 0


class LiveTap:
    def __init__(self, cfg, filters, bound_s, popen=None, clock=time.monotonic):
        self.cfg, self.filters, self.bound_s, self.clock = cfg, list(filters), bound_s, clock
        self.popen = popen or subprocess.Popen
        self.messages, self.faults, self.proc, self.readers = [], [], None, []
        self.lock = threading.Lock()

    def __enter__(self):
        self.proc = self.popen(tap_argv(self.cfg, sub_command(self.filters, self.bound_s)),
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.readers = [threading.Thread(target=self._read, daemon=True),
                        threading.Thread(target=self._read_errors, daemon=True)]
        for reader in self.readers:
            reader.start()
        return self

    def _read(self):
        for raw in self.proc.stdout:
            line = raw.decode("utf-8", "replace")
            parsed = parse_sub_line(line)
            with self.lock:
                if parsed:
                    self.messages.append(Message(self.clock(), *parsed))
                elif line.strip():
                    self.faults.append(line.strip()[:120])

    def _read_errors(self):
        for raw in self.proc.stderr:
            faults = sub_faults(raw)
            with self.lock:
                self.faults += faults

    def attach(self, topics, deadline_s, interval_s=0.2):
        wanted = set(topics)

        def shown():
            with self.lock:
                seen = {m.topic for m in self.messages if m.retained}
            return wanted <= seen or self.proc.poll() is not None

        wait_until(shown, deadline_s, interval_s)
        with self.lock:
            missing = wanted - {m.topic for m in self.messages if m.retained}
        if missing:
            raise InstrumentUnreadable("the live subscriber did not show the retained %s "
                                       "within %.0f s: %s" % (sorted(missing), deadline_s,
                                                              self.faults))
        self.verify()

    def verify(self):
        code = self.proc.poll()
        with self.lock:
            faults = list(self.faults)
        if code is not None or faults:
            raise InstrumentUnreadable("the live subscriber exited with %s: %s" % (code, faults))

    def since(self, t0, topics=None):
        with self.lock:
            return [m for m in self.messages
                    if m.at >= t0 and (topics is None or m.topic in topics)]

    def __exit__(self, *exc):
        self.proc.terminate()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        for reader in self.readers:
            reader.join(timeout=10)
        return False


def moved(messages, wanted_ids):
    retracted = False
    for message in messages:
        if message.empty:
            retracted = True
            continue
        if device_identifiers(message.payload) == wanted_ids:
            return "moved" if retracted else "in_place"
    return "retracted" if retracted else "waiting"


class HaRegistry:
    def __init__(self, cfg, config_dir, run=None):
        self.cfg, self.config_dir = cfg, config_dir.rstrip("/")
        self.run = run or subprocess.run

    def _read(self, name):
        command = "cat %s" % shlex.quote("%s/%s" % (self.config_dir, name))
        proc = self.run(ssh_argv(self.cfg, command), capture_output=True, timeout=SSH_SLACK_S)
        if proc.returncode != 0:
            raise InstrumentUnreadable("%s: %s" % (name, proc.stderr.decode("utf-8", "replace")))
        return json.loads(proc.stdout.decode("utf-8"))["data"]

    def snapshot(self):
        return registry_index(self._read(ENTITY_REGISTRY), self._read(DEVICE_REGISTRY))


class InstrumentUnreadable(RuntimeError):
    pass


@dataclass(frozen=True)
class HaEntity:
    registry_id: str
    entity_id: str
    device_identifiers: frozenset


def registry_index(entities, devices):
    by_device = {d["id"]: frozenset(i[1] for i in d.get("identifiers") or ()
                                    if len(i) == 2 and i[0] == MQTT_DOMAIN)
                 for d in devices.get("devices") or ()}
    return {e["unique_id"]: HaEntity(e["id"], e["entity_id"],
                                     by_device.get(e.get("device_id"), frozenset()))
            for e in entities.get("entities") or () if e.get("platform") == MQTT_DOMAIN}


@dataclass
class Node:
    base: str
    role: str
    ha: dict
    cluster: dict
    status: dict
    adapter: dict
    lamps: list
    groups: list
    scenes: list
    inputs: list
    channels: list
    cluster_scenes: list
    mqtt: dict = field(default_factory=dict)
    rooms: list = field(default_factory=list)

    @property
    def controller_id(self):
        return self.ha.get("controller_id")

    @property
    def number(self):
        return (self.status.get("own") or {}).get("node_number")

    @property
    def face(self):
        return (self.status.get("own") or {}).get("home_assistant_face") or {}

    @property
    def adapter_id(self):
        return self.adapter.get("adapter_id", 0)


class ReadOnlyRest:
    def __init__(self, client):
        self._client = client
        self.base = client.base

    def get(self, path):
        return self._client._req("GET", path)


def observe_node(rest):
    adapter = rest._client.adapter
    root = "adapters/%d" % adapter
    return Node(
        base=rest.base,
        role=rest.get("health").get("role", "?"),
        ha=rest.get("settings/home-assistant"),
        cluster=rest.get("cluster"),
        status=rest.get("cluster/status"),
        adapter=rest.get(root),
        lamps=rest.get(root + "/virtual-lamps").get("virtual_lamps") or [],
        groups=rest.get(root + "/groups").get("groups") or [],
        scenes=rest.get(root + "/scenes").get("scenes") or [],
        inputs=rest.get(root + "/input-devices").get("input_devices") or [],
        rooms=rest.get("rooms").get("rooms") or [],
        channels=rest.get("cluster/channels").get("channels") or [],
        cluster_scenes=rest.get("cluster/scenes").get("scenes") or [],
        mqtt=rest.get("diagnostics").get("mqtt") or {},
    )


def publishing_nodes(nodes):
    return [n for n in nodes if n.role != "standby"]


def node_topics(node):
    sp, cid = node.ha["state_topic_prefix"], node.controller_id
    return "%s/%s/" % (sp, cid)


def face_root(node):
    return "%s/%s/" % (node.ha["state_topic_prefix"], cluster_id(node.cluster["cluster_name"]))


def _topic_fields(config):
    out = [config.get(k) for k in ("state_topic", "command_topic", "availability_topic")]
    out += [a.get("topic") for a in config.get("availability") or () if isinstance(a, dict)]
    return [t for t in out if t]


def check_own_entities(node, configs):
    out, cid, prefix = [], node.controller_id, node.ha["discovery_prefix"]
    root = node_topics(node)
    for topic, payload in sorted(configs.items()):
        parsed = parse_config_topic(topic, prefix)
        if parsed is None or parsed.node_id != cid:
            continue
        config = config_doc(payload)
        if config is None:
            out.append("%s: the config is not a JSON object" % topic)
            continue
        if config.get("unique_id") != "%s_%s" % (cid, parsed.object_id):
            out.append("%s: unique_id %r is not %s_%s" % (topic, config.get("unique_id"), cid,
                                                         parsed.object_id))
        stray = [t for t in _topic_fields(config) if not t.startswith(root)]
        if stray:
            out.append("%s: topics outside %s: %s" % (topic, root, stray))
    return out


def own_config_count(node, configs):
    prefix = node.ha["discovery_prefix"]
    return sum(1 for t in configs if node_id_of(t, prefix) == node.controller_id)


def expects_own(node):
    return (any(row.get("ha_entity_enabled") for row in node.lamps + node.groups)
            or any((row.get("instance_count") or 0) > 0 for row in node.inputs)
            or any(scene.get("ha_select_enabled") for scene in node.scenes))


def expects_face(node):
    return node.face.get("state") == PUBLISHING and bool(node.channels or node.cluster_scenes)


def expects_lights(node):
    return any(row.get("ha_entity_enabled") for row in node.lamps + node.groups)


def blind(node, configs):
    own, face = own_config_count(node, configs), len(face_topics(node, configs))
    if (expects_own(node) or expects_face(node)) and not own + face:
        return True
    return (expects_lights(node) and not own) or (expects_face(node) and not face)


def face_topics(node, configs):
    cid = cluster_id(node.cluster["cluster_name"])
    prefix = node.ha["discovery_prefix"]
    return {t: p for t, p in configs.items() if node_id_of(t, prefix) == cid}


def expected_face(nodes):
    numbers = {}
    for node in nodes:
        for heard in node.status.get("nodes") or ():
            if heard.get("heard") and heard.get("home_assistant_face"):
                numbers[heard["node"]] = True
        if node.ha.get("show_cluster") and node.ha.get("enabled"):
            numbers[node.number] = True
    return min(numbers) if numbers else None


def face_consensus(nodes):
    states = {n.number: n.face for n in nodes}
    publishers = [k for k, f in states.items() if f.get("state") == PUBLISHING]
    if any(f.get("state") == PENDING for f in states.values()):
        return None, ["a node still reports pending: %s" % states]
    if len(publishers) > 1:
        return None, ["more than one node publishes the cluster: %s" % publishers]
    face = publishers[0] if publishers else uninspected_face(states)
    out = ["node %s reports %r, not %s naming node %s" % (k, f, ELSEWHERE, face)
           for k, f in states.items() if k != face and face is not None
           and (f.get("state") != ELSEWHERE or f.get("node") != face)]
    out += ["node %s reports %r while no node publishes" % (k, f)
            for k, f in states.items() if face is None and f.get("state") != OFF]
    return face, out


def uninspected_face(states):
    named = {f.get("node") for f in states.values() if f.get("state") == ELSEWHERE}
    if len(named) != 1 or not all(f.get("state") == ELSEWHERE for f in states.values()):
        return None
    face = named.pop()
    return face if face is not None and face not in states else None


def config_doc(payload):
    try:
        doc = json.loads(payload)
    except ValueError:
        return None
    return doc if isinstance(doc, dict) else None


def check_face(nodes, configs, availability):
    face, out = face_consensus(nodes)
    if out:
        return out
    wanted = expected_face(nodes)
    if face != wanted:
        out.append("node %s publishes, but the lowest live node with show_cluster is %s"
                   % (face, wanted))
    reference = nodes[0]
    shared = face_topics(reference, configs)
    has_records = bool(reference.channels or reference.cluster_scenes)
    if face is not None:
        if availability != ONLINE:
            out.append("node %s publishes but the cluster availability is %r"
                       % (face, availability))
        if has_records and not shared:
            out.append("node %s publishes and the cluster has records, but no cluster "
                       "config is retained" % face)
    elif shared and availability != OFFLINE:
        out.append("no node publishes, cluster configs are retained, and the cluster "
                   "availability is %r, not %r" % (availability, OFFLINE))
    elif availability not in (None, OFFLINE):
        out.append("no node publishes but the cluster availability is %r" % availability)
    return out


def wanted_ids(node, setting):
    if setting == CLUSTER:
        return (cluster_id(node.cluster["cluster_name"]),)
    return (node.controller_id,)


def _setting_of(node, parsed):
    match = LAMP.fullmatch(parsed.object_id)
    if match:
        return _field(node.lamps, "virtual_lamp_id", int(match.group(2)), "ha_device")
    match = GROUP.fullmatch(parsed.object_id)
    if match:
        return _field(node.groups, "group_id", int(match.group(2)), "ha_device")
    match = INPUT.fullmatch(parsed.object_id)
    if match:
        return _field(node.inputs, "short_address", int(match.group(2)), "ha_device")
    if NODE_SELECT.fullmatch(parsed.object_id):
        return node.adapter.get("scene_select_ha_device")
    return None


def _field(rows, key, value, wanted):
    for row in rows:
        if row.get(key) == value:
            return row.get(wanted)
    return None


def check_device_blocks(nodes, configs):
    out, cluster_blocks, own_blocks = [], {}, {}
    for node in nodes:
        prefix = node.ha["discovery_prefix"]
        for topic, payload in sorted(configs.items()):
            parsed = parse_config_topic(topic, prefix)
            if parsed is None or parsed.node_id != node.controller_id:
                continue
            setting = _setting_of(node, parsed)
            ids = device_identifiers(payload)
            if setting is not None and ids != wanted_ids(node, setting):
                out.append("%s: ha_device %s, device identifiers %r" % (topic, setting, ids))
            block = raw_device_block(payload)
            target = cluster_blocks if setting == CLUSTER else own_blocks.setdefault(
                node.controller_id, {})
            target.setdefault(block, []).append(topic)
        for topic, payload in sorted(face_topics(node, configs).items()):
            cluster_blocks.setdefault(raw_device_block(payload), []).append(topic)
    if len(cluster_blocks) > 1:
        out.append("the cluster device block differs between entities: %s"
                   % {b: sorted(set(t)) for b, t in cluster_blocks.items()})
    out += ["controller %s: its device block differs between entities: %s" % (cid, blocks)
            for cid, blocks in own_blocks.items() if len(blocks) > 1]
    return out


def _owned_own(node, object_id):
    lamp, group = LAMP.fullmatch(object_id), GROUP.fullmatch(object_id)
    select, inp = NODE_SELECT.fullmatch(object_id), INPUT.fullmatch(object_id)
    if lamp:
        return _field(node.lamps, "virtual_lamp_id", int(lamp.group(2)), "virtual_lamp_id") \
            is not None
    if group:
        return _field(node.groups, "group_id", int(group.group(2)), "group_id") is not None
    if select:
        return any(scene.get("ha_select_enabled") for scene in node.scenes)
    if inp:
        count = _field(node.inputs, "short_address", int(inp.group(2)), "instance_count")
        return count is not None and int(inp.group(3)) < count
    return object_id == NIGHT and bool(node.rooms)


def _owned_face(node, object_id):
    if object_id == FACE_SELECT:
        return bool(node.cluster_scenes)
    match = CHANNEL.fullmatch(object_id)
    if not match:
        return False
    wanted = (int(match.group(1)), int(match.group(2)), int(match.group(3), 16))
    return any((c.get("number"), (c.get("birth_mark") or {}).get("generation"),
                (c.get("birth_mark") or {}).get("nonce")) == wanted for c in node.channels)


def ours(payload):
    device = (config_doc(payload) or {}).get("device")
    return isinstance(device, dict) and device.get("manufacturer") == "dali2rust"


def check_orphans(nodes, configs):
    out, unattributed = [], []
    owners = {n.controller_id: n for n in nodes}
    face_ids = {cluster_id(n.cluster["cluster_name"]): n for n in nodes
                if n.cluster.get("cluster_name")}
    prefix = nodes[0].ha["discovery_prefix"]
    for topic, payload in sorted(configs.items()):
        parsed = parse_config_topic(topic, prefix)
        if parsed is None:
            continue
        if parsed.node_id in owners:
            if not _owned_own(owners[parsed.node_id], parsed.object_id):
                out.append("%s: no entity of controller %s owns it" % (topic, parsed.node_id))
        elif parsed.node_id in face_ids:
            if not _owned_face(face_ids[parsed.node_id], parsed.object_id):
                out.append("%s: no cluster record owns it" % topic)
        elif ours(payload):
            unattributed.append(topic)
    return out, unattributed


def check_registry(nodes, configs, registry):
    out = []
    for topic, payload in sorted(configs.items()):
        if not ours(payload) or not _attributed(nodes, topic):
            continue
        unique_id, ids = config_doc(payload).get("unique_id"), device_identifiers(payload)
        entity = registry.get(unique_id)
        if entity is None:
            out.append("%s: Home Assistant has no mqtt entity %r" % (topic, unique_id))
        elif not set(ids or ()) <= entity.device_identifiers:
            out.append("%s: Home Assistant keeps %s (%s) under %s, the config names %s"
                       % (topic, entity.entity_id, unique_id, sorted(entity.device_identifiers),
                          list(ids or ())))
    return out


def _attributed(nodes, topic):
    ids = {n.controller_id for n in nodes}
    ids |= {cluster_id(n.cluster["cluster_name"]) for n in nodes if n.cluster.get("cluster_name")}
    parsed = parse_config_topic(topic, nodes[0].ha["discovery_prefix"])
    return parsed is not None and parsed.node_id in ids


def validity(nodes, first, second):
    out = ["%s: the bridge is not connected (%r)" % (n.base, n.mqtt)
           for n in nodes if not n.mqtt.get("connected")]
    prefixes = {(n.ha.get("discovery_prefix"), n.ha.get("state_topic_prefix")) for n in nodes}
    if len(prefixes) > 1:
        out.append("the nodes do not share their discovery and state prefixes: %s" % prefixes)
    names = {n.cluster.get("cluster_name") for n in nodes}
    if len(names) > 1 or not all(n.cluster.get("enabled") for n in nodes):
        out.append("the nodes are not one enabled cluster: %s"
                   % [(n.base, n.cluster.get("enabled"), n.cluster.get("cluster_name"))
                      for n in nodes])
    out += ["%s: exposes entities but no retained config of %s is on the broker, so the "
            "broker read is blind" % (n.base, n.controller_id)
            for n in nodes if blind(n, second)]
    if first != second:
        out.append("the retained configs changed between two reads: %s"
                   % changed_topics(first, second))
    return out


def object_ids(node_id, configs, prefix):
    return {parse_config_topic(t, prefix).object_id for t in configs
            if node_id_of(t, prefix) == node_id}


def wanted_lamps(node):
    if not node.ha.get("retain_discovery", True):
        return set()
    return {"a%d_vl_%d" % (node.adapter_id, row["virtual_lamp_id"])
            for row in node.lamps if row.get("ha_entity_enabled")}


def wanted_face(node):
    if node.face.get("state") != PUBLISHING:
        return set()
    marks = [(c.get("number"), c.get("birth_mark") or {}) for c in node.channels]
    wanted = {"ch%d_%d_%08x" % (number, mark["generation"], mark["nonce"])
              for number, mark in marks if mark}
    return wanted | ({FACE_SELECT} if node.cluster_scenes else set())


def check_missing(before, after, configs):
    out, later = [], {n.base: n for n in after}
    for node in before:
        again = later.get(node.base)
        if again is None:
            continue
        prefix = node.ha["discovery_prefix"]
        lamps = wanted_lamps(node) & wanted_lamps(again)
        have = object_ids(node.controller_id, configs, prefix)
        out += ["%s: lamp entity %s is enabled for Home Assistant but has no retained config"
                % (node.base, oid) for oid in sorted(lamps - have)]
        shared = wanted_face(node) & wanted_face(again)
        have = object_ids(cluster_id(node.cluster["cluster_name"]), configs, prefix)
        out += ["node %s publishes the cluster, but %s has no retained config"
                % (node.number, oid) for oid in sorted(shared - have)]
    return out
