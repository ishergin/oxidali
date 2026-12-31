import importlib.util
import json
import shlex
import subprocess
import sys
import time
from pathlib import Path

import pytest
import requests

from hil import cluster_ha as ch
from hil import mqtt_tap
from hil.config import HilConfig

HIL_ROOT = Path(__file__).resolve().parent.parent
DUT, PEER = "http://dut", "http://peer"
CID_A, CID_B = "dali-aaa", "dali-bbb"
FACE = ch.cluster_id("hall")
DISC, SP = "homeassistant", "dali"
CHANNEL_MARK = (1, 2, 0xDEADBEEF)


def _script(name):
    spec = importlib.util.spec_from_file_location(name, HIL_ROOT / ("%s.py" % name))
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


ACCEPT = _script("cluster_ha_acceptance")


def _dump(doc):
    return json.dumps(doc, sort_keys=True, separators=(",", ":"))


def _device(cid, cluster):
    if cluster:
        return {"identifiers": [FACE], "manufacturer": "dali2rust", "model": "DALI-2 cluster",
                "name": "DALI cluster hall"}
    return {"identifiers": [cid], "manufacturer": "dali2rust", "model": "DALI-2 controller",
            "name": "DALI controller %s" % cid, "sw_version": "0.1.1"}


def _lamp(cid, n, cluster=False):
    root = "%s/%s/a0/vl/%d" % (SP, cid, n)
    return _dump({"availability": [{"topic": "%s/%s/availability" % (SP, cid)},
                                   {"topic": root + "/availability"}],
                  "availability_mode": "all", "command_topic": root + "/set",
                  "device": _device(cid, cluster), "name": "Lamp %d" % n,
                  "object_id": "a0_vl_%d" % n, "state_topic": root + "/state",
                  "unique_id": "%s_a0_vl_%d" % (cid, n)})


def _channel(number, generation, nonce):
    oid = "ch%d_%d_%08x" % (number, generation, nonce)
    root = "%s/%s/ch/%d" % (SP, FACE, number)
    return oid, _dump({"availability_topic": "%s/%s/availability" % (SP, FACE),
                       "command_topic": root + "/set", "device": _device(None, True),
                       "name": "Channel %d" % number, "object_id": oid,
                       "state_topic": root + "/state", "unique_id": "%s_%s" % (FACE, oid)})


def _lamp_topic(cid, n):
    return "%s/light/%s/a0_vl_%d/config" % (DISC, cid, n)


def _matches(topic_filter, topic):
    want, have = topic_filter.split("/"), topic.split("/")
    if want[-1] == "#":
        return have[:len(want) - 1] == want[:-1]
    return len(want) == len(have) and all(w in ("+", h) for w, h in zip(want, have))


def _sub_line(retained, topic, payload):
    raw = payload.encode()
    return "%d %d %s %s" % (retained, len(raw), raw.hex(), topic)


class _Response:
    def __init__(self, status, doc):
        self.status_code, self._doc = status, doc
        self.content = json.dumps(doc).encode()
        self.text = self.content.decode()

    def json(self):
        return self._doc


class World:
    def __init__(self):
        self.http, self.ssh, self.messages = [], [], []
        self.in_place = False
        oid, payload = _channel(*CHANNEL_MARK)
        self.retained = {_lamp_topic(CID_A, 1): _lamp(CID_A, 1),
                         _lamp_topic(CID_B, 1): _lamp(CID_B, 1),
                         "%s/light/%s/%s/config" % (DISC, FACE, oid): payload,
                         "%s/%s/availability" % (SP, FACE): "online"}
        self.show = {0: True, 1: True}
        self.placement = {DUT: "controller", PEER: "controller"}
        self.ids = {}
        self.moved_in_ha = {}

    def node(self, base):
        number, cid = (0, CID_A) if base == DUT else (1, CID_B)
        face = min(k for k, on in self.show.items() if on) if any(self.show.values()) else None
        state = ({"state": "publishing", "node": None} if face == number else
                 {"state": "another_node_publishes", "node": face} if face is not None else
                 {"state": "off", "node": None})
        other = 1 - number
        return {
            "health": {"role": "active"},
            "settings/home-assistant": {"enabled": True, "discovery_prefix": DISC,
                                        "state_topic_prefix": SP, "controller_id": cid,
                                        "show_cluster": self.show[number],
                                        "new_entities_ha_device": "controller"},
            "cluster": {"enabled": True, "cluster_name": "hall", "node_number": number},
            "cluster/status": {"own": {"node_number": number, "home_assistant_face": state},
                               "nodes": [{"node": other, "heard": True,
                                          "home_assistant_face": self.show[other]}],
                               "ignored": []},
            "adapters/0": {"adapter_id": 0, "enabled": True,
                           "scene_select_ha_device": "controller"},
            "adapters/0/virtual-lamps": {"virtual_lamps": [
                {"virtual_lamp_id": 1, "ha_entity_enabled": True, "cluster_lamp": False,
                 "ha_device": self.placement[base]}]},
            "adapters/0/virtual-lamps/1": {"virtual_lamp_id": 1,
                                           "ha_device": self.placement[base]},
            "adapters/0/groups": {"groups": []},
            "adapters/0/scenes": {"scenes": []},
            "adapters/0/input-devices": {"input_devices": []},
            "rooms": {"rooms": []},
            "cluster/channels": {"channels": [{"number": 1, "birth_mark": {
                "generation": 2, "nonce": 0xDEADBEEF}}]},
            "cluster/scenes": {"scenes": []},
            "diagnostics": {"mqtt": {"connected": True}},
        }

    def request(self, method, url, json=None, timeout=None):
        self.http.append((method.upper(), url))
        base, path = url.split("/api/v1/", 1)
        if method.upper() == "PATCH":
            self.patch(base, path, json or {})
            return _Response(200, {})
        doc = self.node(base).get(path.split("?", 1)[0])
        return _Response(404, {"error": "not_found"}) if doc is None else _Response(200, doc)

    def say(self, topic, payload):
        self.messages.append(ch.Message(time.monotonic(), False, len(payload), topic, payload))
        if payload:
            self.retained[topic] = payload

    def patch(self, base, path, body):
        if "ha_device" in body:
            self.placement[base] = body["ha_device"]
            cid = CID_A if base == DUT else CID_B
            topic, cluster = _lamp_topic(cid, 1), body["ha_device"] == "cluster"
            if not self.in_place:
                self.say(topic, "")
                self.moved_in_ha["%s_a0_vl_1" % cid] = cluster
            self.say(topic, _lamp(cid, 1, cluster))
        if "show_cluster" in body:
            self.show[0 if base == DUT else 1] = body["show_cluster"]
            for topic, payload in sorted(self.retained.items()):
                if "/%s/" % FACE in topic and topic.endswith("/config"):
                    self.say(topic, payload)
            self.say("%s/%s/availability" % (SP, FACE), "online")

    def registry(self, name):
        entities, devices = [], {}
        for topic, payload in sorted(self.retained.items()):
            if not topic.endswith("/config"):
                continue
            config = ch.config_doc(payload)
            if config is None:
                continue
            uid = config["unique_id"]
            home = config["device"]["identifiers"][0]
            if uid in self.moved_in_ha:
                home = FACE if self.moved_in_ha[uid] else uid.rsplit("_a0", 1)[0]
            elif self.in_place:
                home = uid.rsplit("_a0", 1)[0] if "_a0_" in uid else home
            devices.setdefault(home, {"id": "dev-" + home, "identifiers": [["mqtt", home]]})
            registry_id, entity_id = self.ids.setdefault(uid, ("r-" + uid, "light." + uid))
            entities.append({"id": registry_id, "entity_id": entity_id, "unique_id": uid,
                             "platform": "mqtt", "device_id": "dev-" + home})
        if name.endswith("core.entity_registry"):
            return {"data": {"entities": entities}}
        return {"data": {"devices": list(devices.values())}}

    def run(self, argv, capture_output=True, timeout=None, check=False):
        self.ssh.append(list(argv))
        words = shlex.split(argv[-1])
        if words[0] == "mosquitto_sub":
            filters = [words[i + 1] for i, w in enumerate(words) if w == "-t"]
            lines = [_sub_line(True, t, p) for t, p in sorted(self.retained.items())
                     if any(_matches(f, t) for f in filters)]
            out = ("\n".join(lines) + "\n").encode()
        elif words[0] == "cat":
            out = json.dumps(self.registry(words[1])).encode()
        else:
            out = b""
        return subprocess.CompletedProcess(argv, 0, out, b"")


class FakeTap:
    def __init__(self, world):
        self.world = world

    def __call__(self, cfg, filters, bound_s):
        self.filters, self.bound_s = filters, bound_s
        return self

    def attach(self, topics, deadline_s):
        self.attached = set(topics)

    def verify(self):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def since(self, t0, topics=None):
        return [m for m in self.world.messages
                if m.at >= t0 and (topics is None or m.topic in topics)]


@pytest.fixture()
def world(monkeypatch, tmp_path):
    w = World()
    monkeypatch.setattr(requests.Session, "request",
                        lambda session, method, url, **kw: w.request(method, url, **kw))
    monkeypatch.setattr(subprocess, "run", w.run)
    monkeypatch.setattr(subprocess, "Popen", lambda *a, **k: pytest.fail("no live tap here"))
    for name in ("SNAPSHOT_GAP_S", "REGISTRY_POLL_S", "TAP_ATTACH_S", "WAIT_POLL_S",
                 "HANDOVER_SETTLE_S"):
        monkeypatch.setattr(ACCEPT, name, 0)
    monkeypatch.setattr(ACCEPT, "CONSENSUS_DEADLINE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "MOVE_DEADLINE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "REGISTRY_SETTLE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "REGISTRY_QUIET_S", 0)
    monkeypatch.setattr(ACCEPT, "RESTORE_DEADLINE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "HANDOVER_DEADLINE_S", 0.2)
    cfg = HilConfig(state_dir=tmp_path, runs_dir=tmp_path / "runs", base=DUT, peer_base=PEER,
                    serial_remote="", lamps_read_only=True)
    monkeypatch.setattr(ACCEPT.config_mod, "load", lambda: cfg)
    w.cfg = cfg
    return w


def _remote_words(argv):
    return shlex.split(argv[-1])


def test_the_tag_is_the_firmware_fnv1a_of_the_cluster_name():
    assert ch.cluster_tag("") == 0x811C9DC5
    assert ch.cluster_tag("a") == 0xE40C292C
    assert ch.cluster_tag("foobar") == 0xBF9CF968
    assert ch.cluster_id("hall") == "dali-cluster-d0bebf32"


def test_the_device_block_is_cut_from_the_payload_bytes_not_reserialised():
    payload = '{"a":1,"device": {"name":"x","identifiers":["y"]},"z":{"device":2}}'
    assert ch.raw_device_block(payload) == '{"name":"x","identifiers":["y"]}'
    assert ch.raw_device_block('{"a":1}') is None
    assert ch.device_identifiers(payload) == ("y",)


def test_a_subscriber_line_carries_retain_length_topic_and_a_hex_payload():
    assert ch.parse_sub_line(_sub_line(True, "a/b/c", '{"x":\n 1}') + "\n") == (
        True, 9, "a/b/c", '{"x":\n 1}')
    assert ch.parse_sub_line("0 0  a/b") == (False, 0, "a/b", "")
    assert ch.parse_sub_line(_sub_line(True, "a/odd name", "{}")) == (True, 2, "a/odd name", "{}")
    assert ch.parse_sub_line("garbage") is None


def test_a_line_whose_length_disagrees_with_its_payload_is_not_read():
    assert ch.parse_sub_line("1 5 %s a/b" % b"{}".hex()) is None
    assert ch.parse_sub_line("1 2 {} a/b") is None


def test_the_subscriber_command_is_quoted_and_formats_the_length():
    command = ch.sub_command(["home/+/x y/#"], 3)
    assert shlex.split(command) == ["mosquitto_sub", "-F", ch.SUB_FORMAT, "-W", "3",
                                    "-t", "home/+/x y/#"]


def _reader(code, out, err=b""):
    return ch.BrokerReader(HilConfig(), run=lambda *a, **k: subprocess.CompletedProcess(
        a, code, out, err))


def test_the_retained_reader_keeps_only_retained_non_empty_messages():
    out = "\n".join([_sub_line(True, "a/x", "{}"), _sub_line(False, "a/live", "{}"),
                     _sub_line(True, "a/gone", "")]) + "\n"
    assert _reader(0, out.encode()).retained(["a/#"]) == {"a/x": "{}"}
    assert _reader(ch.SUB_TIMED_OUT, out.encode(), b"Timed out\n").retained(["a/#"]) == {
        "a/x": "{}"}


@pytest.mark.parametrize("code, out, err", [
    (1, b"", b"Error: Connection refused\n"),
    (0, b"", b"Error: Unknown format\n"),
    (255, b"", b"ssh: connect to host"),
    (0, b"1 2 {} a/x\n", b""),
])
def test_a_subscriber_that_failed_or_printed_garbage_is_unreadable(code, out, err):
    with pytest.raises(ch.InstrumentUnreadable):
        _reader(code, out, err).retained(["a/#"])


class _Proc:
    def __init__(self, lines, errors=(), code=None):
        self.stdout = [(line + "\n").encode() for line in lines]
        self.stderr, self.code, self.argv = list(errors), code, None

    def poll(self):
        return self.code

    def terminate(self):
        pass

    def wait(self, timeout=None):
        return 0


def _tap(proc, clock=time.monotonic):
    def popen(argv, **kw):
        proc.argv = argv
        return proc

    return ch.LiveTap(HilConfig(), ["t/#"], 90, popen=popen, clock=clock)


def test_the_live_tap_stamps_every_message_and_sees_an_empty_retraction():
    proc = _Proc([_sub_line(True, "t/c", "{}"), _sub_line(False, "t/c", ""),
                  _sub_line(False, "t/c", "{}")])
    stamps = iter([0.5, 1.0, 2.0])
    with _tap(proc, clock=lambda: next(stamps)) as tap:
        tap.attach({"t/c"}, 1)
        for reader in tap.readers:
            reader.join(timeout=5)
        tap.verify()
    assert [(m.at, m.empty, m.payload) for m in tap.since(0.6)] == [(1.0, True, ""),
                                                                     (2.0, False, "{}")]
    assert tap.since(1.5) == [tap.messages[2]]
    assert shlex.split(proc.argv[-1])[3:5] == ["-W", "90"]


def test_a_tap_that_never_showed_the_retained_configs_is_unreadable():
    with _tap(_Proc([_sub_line(False, "t/c", "{}")])) as tap:
        with pytest.raises(ch.InstrumentUnreadable, match="did not show the retained"):
            tap.attach({"t/c"}, 0.3)


@pytest.mark.parametrize("proc", [
    _Proc([_sub_line(True, "t/c", "{}")], code=1),
    _Proc([_sub_line(True, "t/c", "{}")], errors=[b"Error: lost connection\n"]),
    _Proc([_sub_line(True, "t/c", "{}"), "1 9 7b7d t/c"]),
])
def test_a_tap_that_died_or_complained_is_unreadable(proc):
    with _tap(proc) as tap:
        for reader in tap.readers:
            reader.join(timeout=5)
        with pytest.raises(ch.InstrumentUnreadable, match="exited"):
            tap.verify()


def _msg(payload):
    return ch.Message(0.0, False, len(payload), "t", payload)


def test_a_move_is_an_empty_config_then_the_config_under_the_wanted_device():
    cluster, own = _lamp(CID_A, 1, True), _lamp(CID_A, 1)
    assert ch.moved([_msg(""), _msg(cluster)], (FACE,)) == "moved"
    assert ch.moved([_msg(cluster)], (FACE,)) == "in_place"
    assert ch.moved([_msg(own), _msg("")], (FACE,)) == "retracted"
    assert ch.moved([_msg(own)], (FACE,)) == "waiting"


def test_the_registry_index_keeps_mqtt_entities_and_their_mqtt_device_ids():
    entities = {"entities": [
        {"id": "r1", "entity_id": "light.a", "unique_id": "u1", "platform": "mqtt",
         "device_id": "d1"},
        {"id": "r2", "entity_id": "light.z", "unique_id": "u2", "platform": "zha",
         "device_id": "d1"}]}
    devices = {"devices": [{"id": "d1", "identifiers": [["mqtt", "x"], ["zha", "y"]]}]}
    assert ch.registry_index(entities, devices) == {
        "u1": ch.HaEntity("r1", "light.a", frozenset({"x"}))}


def test_the_read_tier_is_green_on_a_consistent_cluster(world):
    assert ACCEPT.main(["read"]) == ACCEPT.GREEN


def test_the_read_tier_issues_only_gets_and_only_reads_the_broker_and_registry(world):
    ACCEPT.main(["read"])
    assert world.http and {method for method, _url in world.http} == {"GET"}
    assert world.ssh
    for argv in world.ssh:
        assert "mosquitto_pub" not in " ".join(argv)
        assert _remote_words(argv)[0] in ch.READ_COMMANDS, argv


def test_the_recorder_would_catch_a_write_on_either_transport(world):
    ACCEPT.client_for(world.cfg, DUT)._req("PATCH", "settings/home-assistant", {"x": 1})
    mqtt_tap.publish(world.cfg, "t", "p")
    assert ("PATCH", DUT + "/api/v1/settings/home-assistant") in world.http
    assert any(_remote_words(a)[0] == "mosquitto_pub" for a in world.ssh)


def test_a_wrong_device_block_and_an_orphan_and_a_stray_face_config_are_red(world):
    world.retained[_lamp_topic(CID_A, 1)] = _lamp(CID_A, 1, cluster=True)
    world.retained[_lamp_topic(CID_B, 9)] = _lamp(CID_B, 9)
    oid, payload = _channel(7, 1, 1)
    world.retained["%s/light/%s/%s/config" % (DISC, FACE, oid)] = payload
    lines = []
    assert ACCEPT.report(*ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                           *ACCEPT.tools(world.cfg)), out=lines.append) \
        == ACCEPT.RED
    text = "\n".join(lines)
    assert "a0_vl_1/config: ha_device controller" in text
    assert "a0_vl_9/config: no entity of controller dali-bbb owns it" in text
    assert "%s/config: no cluster record owns it" % oid in text


def test_the_switches_of_the_night_and_of_a_key_are_owned_while_what_they_show_is_there(world):
    node = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))[0]
    config = "%s/switch/%s/%%s/config" % (DISC, CID_A)
    configs = {config % "night": "{}", config % "a0_in5_2_switch": "{}"}
    orphans, _ = ch.check_orphans([node], configs)
    assert len(orphans) == 2
    node.rooms = [{"id": 1}]
    node.inputs = [{"short_address": 5, "instance_count": 3}]
    assert ch.check_orphans([node], configs) == ([], [])


def test_two_publishing_faces_and_a_silent_availability_are_red(world):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    nodes[1].status["own"]["home_assistant_face"] = {"state": "publishing", "node": None}
    assert ch.check_face(nodes, world.retained, "online") == [
        "more than one node publishes the cluster: [0, 1]"]
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    assert ch.check_face(nodes, world.retained, None) == [
        "node 0 publishes but the cluster availability is None"]


def test_the_face_must_be_the_lowest_live_node_that_wants_it(world):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    nodes[0].status["own"]["home_assistant_face"] = {"state": "another_node_publishes",
                                                     "node": 1}
    nodes[1].status["own"]["home_assistant_face"] = {"state": "publishing", "node": None}
    assert ch.check_face(nodes, world.retained, "online") == [
        "node 1 publishes, but the lowest live node with show_cluster is 0"]


def test_a_config_of_a_node_not_inspected_is_inconclusive_not_green(world):
    stranger = _lamp("dali-zzz", 1)
    world.retained[_lamp_topic("dali-zzz", 1)] = stranger
    lines = []
    verdict = ACCEPT.report(*ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                              *ACCEPT.tools(world.cfg)), out=lines.append)
    assert verdict == ACCEPT.INVALID and "INCONCLUSIVE" in lines[-1]


def test_home_assistant_keeping_an_entity_elsewhere_is_red(world):
    world.retained[_lamp_topic(CID_A, 1)] = _lamp(CID_A, 1, cluster=True)
    world.placement[DUT] = "cluster"
    world.in_place = True
    verdict, findings, _ = ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                            *ACCEPT.tools(world.cfg))
    assert verdict == ACCEPT.RED
    assert any("Home Assistant keeps" in f for f in findings), findings


def test_an_unconnected_bridge_or_a_moving_broker_makes_the_read_invalid(world):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    nodes[1].mqtt = {"connected": False}
    first = dict(world.retained, a="1")
    assert ch.validity(nodes, first, dict(world.retained, a="2")) == [
        "http://peer: the bridge is not connected ({'connected': False})",
        "the retained configs changed between two reads: ['a']"]


def _move_args(entity="vl:1"):
    return ACCEPT.argparse.Namespace(entity=entity, node=None, extra_node=[])


def test_a_write_step_without_its_gate_changes_nothing(world, monkeypatch):
    monkeypatch.delenv(ACCEPT.MOVE_ENV, raising=False)
    monkeypatch.delenv(ACCEPT.HANDOVER_ENV, raising=False)
    assert ACCEPT.main(["move", "vl:1"]) == ACCEPT.INVALID
    assert ACCEPT.main(["handover"]) == ACCEPT.INVALID
    with pytest.raises(ACCEPT.Refused, match=ACCEPT.MOVE_ENV):
        ACCEPT.gate(ACCEPT.MOVE_ENV)
    assert {method for method, _url in world.http} <= {"GET"}


def test_a_move_goes_to_the_cluster_and_back_and_restores_the_bytes(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    original = world.retained[_lamp_topic(CID_A, 1)]
    verdict, findings = ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg),
                                        FakeTap(world), log=lambda line: None)
    assert (verdict, findings) == (ACCEPT.GREEN, [])
    patches = [url for method, url in world.http if method == "PATCH"]
    assert patches == [DUT + "/api/v1/adapters/0/virtual-lamps/1"] * 2
    assert world.retained[_lamp_topic(CID_A, 1)] == original
    assert world.placement[DUT] == "controller"
    assert not ACCEPT.Pending(world.cfg).path.exists()


def test_an_in_place_republish_is_red_and_the_entity_is_still_put_back(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    world.in_place = True
    verdict, findings = ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg),
                                        FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.RED and "in_place" in findings[0]
    assert world.placement[DUT] == "controller"


def test_a_move_refuses_an_entity_that_does_not_start_on_the_controller(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    world.placement[DUT] = "cluster"
    verdict, findings = ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg),
                                        FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.INVALID and "starts on 'cluster'" in findings[0]
    assert not [m for m, _u in world.http if m != "GET"]


def test_an_entity_spec_names_its_route_field_and_object_ids():
    lamp, select = ACCEPT.Entity.parse("vl:12"), ACCEPT.Entity.parse("scene-select")
    assert lamp.route(0) == "adapters/0/virtual-lamps/12" and lamp.field == "ha_device"
    assert select.route(1) == "adapters/1" and select.field == "scene_select_ha_device"
    assert ACCEPT.Entity.parse("input:5").object_id(0).fullmatch("a0_in5_2")
    with pytest.raises(ACCEPT.Refused):
        ACCEPT.Entity.parse("lamp 3")


def test_a_hand_over_moves_the_face_and_back_without_a_retraction(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    verdict, findings = ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                                            FakeTap(world), log=lambda line: None)
    assert (verdict, findings) == (ACCEPT.GREEN, [])
    bodies = [url for method, url in world.http if method == "PATCH"]
    assert bodies == [DUT + "/api/v1/settings/home-assistant"] * 2
    assert world.show == {0: True, 1: True}


def test_a_hand_over_that_retracts_a_channel_is_red(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    topic = next(t for t in world.retained if "/%s/" % FACE in t and t.endswith("config"))
    original = world.patch

    def retracting(base, path, body):
        original(base, path, body)
        world.say(topic, "")

    world.patch = retracting
    verdict, findings = ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                                            FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.RED and any("retracted" in f for f in findings)
    assert world.show[0] is True


def test_a_hand_over_needs_a_reachable_successor(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    world.show[1] = False
    verdict, findings = ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                                            FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.INVALID and "no other live node" in findings[0]


def test_a_killed_step_is_put_back_from_its_restore_file(world):
    pending = ACCEPT.Pending(world.cfg)
    pending.hold([{"base": PEER, "controller_id": CID_B, "path": "settings/home-assistant",
                   "field": "show_cluster", "value": True}])
    world.show[1] = False
    assert ACCEPT.main(["restore"]) == ACCEPT.GREEN
    assert world.show[1] is True and not pending.path.exists()


def test_a_blind_broker_read_is_invalid_not_green(world):
    for topic in [t for t in world.retained if t.endswith("/config")]:
        del world.retained[topic]
    assert ACCEPT.main(["read"]) == ACCEPT.INVALID


def test_a_failed_ssh_or_an_unreadable_registry_is_invalid_not_red(world, monkeypatch):
    real = world.run

    def broken(argv, **kw):
        if shlex.split(argv[-1])[0] == "cat":
            return subprocess.CompletedProcess(argv, 1, b"", b"No such file")
        return real(argv, **kw)

    monkeypatch.setattr(subprocess, "run", broken)
    assert ACCEPT.main(["read"]) == ACCEPT.INVALID
    monkeypatch.setattr(subprocess, "run", lambda argv, **kw: subprocess.CompletedProcess(
        argv, 255, b"", b"Connection refused"))
    assert ACCEPT.main(["read"]) == ACCEPT.INVALID


def test_a_dead_face_leaves_its_configs_under_offline_which_is_legal(world):
    world.show = {0: False, 1: False}
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    configs = {t: p for t, p in world.retained.items() if t.endswith("/config")}
    assert ch.check_face(nodes, configs, "offline") == []
    assert ch.check_face(nodes, configs, "online") == [
        "no node publishes, cluster configs are retained, and the cluster availability is "
        "'online', not 'offline'"]
    own = {t: p for t, p in configs.items() if FACE not in t}
    assert ch.check_face(nodes, own, None) == []


def _held(world):
    pending = ACCEPT.Pending(world.cfg)
    pending.hold([{"base": DUT, "controller_id": CID_A, "path": "adapters/0/virtual-lamps/1",
                   "field": "ha_device", "value": "controller"}])
    return pending, pending.path.read_text()


def test_a_write_step_refuses_while_an_earlier_restore_record_is_held(world, monkeypatch, capsys):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    pending, held = _held(world)
    assert ACCEPT.main(["move", "vl:1"]) == ACCEPT.INVALID
    assert ACCEPT.main(["handover"]) == ACCEPT.INVALID
    assert "restore" in capsys.readouterr().err
    assert pending.path.read_text() == held
    assert not [m for m, _u in world.http if m != "GET"]


def test_a_move_whose_tap_never_attached_writes_nothing_and_is_invalid(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    tap = FakeTap(world)

    def blind(topics, deadline_s):
        raise ch.InstrumentUnreadable("blind")

    tap.attach = blind
    with pytest.raises(ch.InstrumentUnreadable):
        ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg), tap,
                        log=lambda line: None)
    assert not [m for m, _u in world.http if m != "GET"]
    assert not ACCEPT.Pending(world.cfg).path.exists()


def test_a_hand_over_with_no_retained_cluster_config_is_invalid(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    for topic in [t for t in world.retained if "/%s/" % FACE in t and t.endswith("/config")]:
        del world.retained[topic]
    verdict, findings = ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                                            FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.INVALID and "no cluster config" in findings[0]
    assert not [m for m, _u in world.http if m != "GET"]


def test_a_node_with_only_inputs_or_only_the_face_is_blind_without_its_configs(world):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    for node in nodes:
        node.lamps = []
    nodes[1].inputs = [{"short_address": 5, "instance_count": 1, "ha_device": "controller"}]
    found = ch.validity(nodes, {}, {})
    assert any(f.startswith(DUT) and "blind" in f for f in found), found
    assert any(f.startswith(PEER) and "blind" in f for f in found), found


def test_an_unexpected_toolkit_error_is_invalid_with_its_traceback(world, capsys):
    real = world.node

    def nameless(base):
        doc = real(base)
        doc["cluster"]["cluster_name"] = None
        return doc

    world.node = nameless
    assert ACCEPT.main(["read"]) == ACCEPT.INVALID
    assert "Traceback" in capsys.readouterr().err


def test_a_node_that_never_answered_is_named_in_the_invalid_read(world):
    real = world.node
    world.node = lambda base: {} if base == PEER else real(base)
    verdict, findings, _ = ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                            *ACCEPT.tools(world.cfg))
    assert verdict == ACCEPT.INVALID and "last error" in findings[0] and "404" in findings[0]


def test_a_write_that_fails_midway_is_invalid_and_still_put_back(world, monkeypatch, capsys):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    original, calls = world.patch, []

    def refusing(base, path, body):
        original(base, path, body)
        calls.append(body)
        if len(calls) == 1:
            raise RuntimeError("LampNotAllowed")

    world.patch = refusing
    monkeypatch.setattr(ch, "LiveTap", FakeTap(world))
    assert ACCEPT.main(["move", "vl:1"]) == ACCEPT.INVALID
    assert "LampNotAllowed" in capsys.readouterr().err
    assert world.placement[DUT] == "controller"
    assert not ACCEPT.Pending(world.cfg).path.exists()


def test_restore_with_no_file_says_there_is_nothing_to_restore(world):
    lines = []
    assert ACCEPT.restore(world.cfg, log=lines.append) == ACCEPT.GREEN
    assert "nothing to restore" in lines[0]
    assert not world.http


def test_restore_refuses_a_node_that_is_not_the_one_recorded(world):
    pending = ACCEPT.Pending(world.cfg)
    pending.hold([{"base": PEER, "controller_id": CID_A, "path": "settings/home-assistant",
                   "field": "show_cluster", "value": True}])
    world.show[1] = False
    lines = []
    assert ACCEPT.restore(world.cfg, log=lines.append) == ACCEPT.RED
    assert world.show[1] is False and pending.path.exists()
    assert not [m for m, _u in world.http if m != "GET"]


def test_a_restore_that_does_not_read_back_keeps_its_record(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    original = world.patch

    def sticky(base, path, body):
        if body.get("ha_device") != "controller":
            original(base, path, body)

    world.patch = sticky
    verdict, findings = ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg),
                                        FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.RED
    assert any("after the restore" in f for f in findings), findings
    assert ACCEPT.Pending(world.cfg).path.exists()


def test_a_face_that_was_not_inspected_is_inconclusive_not_red(world, monkeypatch):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    for node in nodes:
        node.status["own"]["home_assistant_face"] = {"state": ch.ELSEWHERE, "node": 2}
    assert ch.face_consensus(nodes) == (2, [])
    monkeypatch.setattr(ACCEPT, "settled_nodes", lambda clients, errors=None: nodes)
    verdict, findings, _ = ACCEPT.judged([], *ACCEPT.tools(world.cfg), sleep=lambda s: None)
    assert verdict == ACCEPT.INVALID and "INCONCLUSIVE" in findings[0]


def test_the_registry_is_settled_only_after_a_quiet_window_longer_than_its_save_delay(
        monkeypatch):
    monkeypatch.setattr(ACCEPT, "REGISTRY_POLL_S", 5.0)
    now = [0.0]
    snapshots = iter(["A", "A", "B", "B", "B", "B", "B"])

    class _Registry:
        def snapshot(self):
            return next(snapshots)

    def sleep(s):
        now[0] += s

    assert ACCEPT.REGISTRY_QUIET_S > 10
    assert ACCEPT.settled_registry(_Registry(), clock=lambda: now[0], sleep=sleep) == "B"
    assert now[0] >= 10 + ACCEPT.REGISTRY_QUIET_S


def test_a_move_refuses_a_standby_node(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    real = world.node

    def standby(base):
        doc = real(base)
        doc["health"]["role"] = "standby"
        return doc

    world.node = standby
    verdict, findings = ACCEPT.run_move(world.cfg, _move_args(), *ACCEPT.tools(world.cfg),
                                        FakeTap(world), log=lambda line: None)
    assert verdict == ACCEPT.INVALID and "standby" in findings[0]
    assert not [m for m, _u in world.http if m != "GET"]


def test_a_transient_rest_error_during_a_hand_over_is_waited_out(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    real, failed = world.request, []

    def flaky(method, url, json=None, timeout=None):
        if method.upper() == "GET" and "PATCH" in [m for m, _u in world.http] and not failed:
            failed.append(url)
            return _Response(500, {"error": "busy"})
        return real(method, url, json=json, timeout=timeout)

    world.request = flaky
    monkeypatch.setattr(requests.Session, "request",
                        lambda session, method, url, **kw: world.request(method, url, **kw))
    verdict, findings = ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                                            FakeTap(world), log=lambda line: None)
    assert failed and (verdict, findings) == (ACCEPT.GREEN, [])


def test_a_foreign_config_that_is_not_json_does_not_spoil_the_read(world):
    world.retained["%s/sensor/zigbee/x/config" % DISC] = "not json"
    world.retained["%s/sensor/other/y/config" % DISC] = "[1, 2]"
    assert ACCEPT.main(["read"]) == ACCEPT.GREEN


def _handover(world, **kw):
    return ACCEPT.run_handover(world.cfg, _move_args(), ACCEPT.tools(world.cfg)[0],
                               FakeTap(world), log=lambda line: None, **kw)


def test_a_hand_over_whose_cluster_configs_end_different_is_red(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    topic = next(t for t in world.retained if "/%s/" % FACE in t and t.endswith("config"))
    original = world.patch

    def losing(base, path, body):
        original(base, path, body)
        if body.get("show_cluster") is True:
            del world.retained[topic]

    world.patch = losing
    verdict, findings = _handover(world)
    assert verdict == ACCEPT.RED, findings
    assert any("differ from before" in f and topic in f for f in findings), findings


def test_a_retraction_that_lands_after_the_face_returned_is_red(world, monkeypatch):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    topic = next(t for t in world.retained if "/%s/" % FACE in t and t.endswith("config"))
    payload = world.retained[topic]

    def late(seconds):
        world.say(topic, "")
        world.say(topic, payload)

    verdict, findings = _handover(world, sleep=late)
    assert verdict == ACCEPT.RED and any("retracted" in f for f in findings), findings


def test_the_read_tier_is_red_when_an_enabled_lamp_has_no_config(world):
    lamps = {"virtual_lamps": [
        {"virtual_lamp_id": n, "ha_entity_enabled": n != 3, "ha_device": "controller"}
        for n in (1, 2, 3)]}
    real = world.node

    def three_lamps(base):
        doc = real(base)
        if base == DUT:
            doc["adapters/0/virtual-lamps"] = lamps
        return doc

    world.node = three_lamps
    verdict, findings, _ = ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                            *ACCEPT.tools(world.cfg))
    assert verdict == ACCEPT.RED, findings
    assert [f for f in findings if "no retained config" in f] == [
        "%s: lamp entity a0_vl_2 is enabled for Home Assistant but has no retained config" % DUT]


def test_the_read_tier_is_red_when_a_cluster_channel_has_no_config(world):
    real = world.node

    def two_channels(base):
        doc = real(base)
        doc["cluster/channels"]["channels"].append(
            {"number": 4, "birth_mark": {"generation": 1, "nonce": 0x1234}})
        return doc

    world.node = two_channels
    verdict, findings, _ = ACCEPT.read_tier(world.cfg, ACCEPT.node_clients(world.cfg, []),
                                            *ACCEPT.tools(world.cfg))
    assert verdict == ACCEPT.RED, findings
    assert any("ch4_1_00001234 has no retained config" in f for f in findings), findings


def test_an_availability_that_flips_between_the_two_reads_is_invalid(world):
    availability = "%s/%s/availability" % (SP, FACE)

    def flip(seconds):
        world.retained[availability] = "offline"

    verdict, findings, _ = ACCEPT.judged(ACCEPT.node_clients(world.cfg, []),
                                         *ACCEPT.tools(world.cfg), sleep=flip)
    assert verdict == ACCEPT.INVALID, findings
    assert any("availability changed between two reads" in f for f in findings), findings


def test_a_restore_that_cannot_reach_the_node_keeps_the_record_and_names_it(
        world, monkeypatch, capsys):
    monkeypatch.setenv(ACCEPT.HANDOVER_ENV, "1")
    monkeypatch.setattr(ch, "LiveTap", FakeTap(world))
    original, calls = world.patch, []

    def dying(base, path, body):
        calls.append(body)
        if len(calls) > 1:
            raise requests.ConnectionError("node gone")
        original(base, path, body)

    world.patch = dying
    assert ACCEPT.main(["handover"]) == ACCEPT.INVALID
    pending = ACCEPT.Pending(world.cfg)
    assert pending.path.exists()
    err = capsys.readouterr().err
    assert str(pending.path) in err and "restore" in err


def test_the_restore_record_of_a_worktree_lives_in_the_main_checkout(tmp_path):
    cfg = HilConfig(base=DUT, serial_remote="", lamps_read_only=True)
    main = tmp_path / "main"

    def git(argv, **kw):
        assert argv[-2:] == ["--path-format=absolute", "--git-common-dir"]
        return subprocess.CompletedProcess(argv, 0, ("%s/.git\n" % main).encode(), b"")

    assert ACCEPT.shared_state_dir(cfg, run=git) == main / "tools" / "hil" / "state"

    def no_git(argv, **kw):
        return subprocess.CompletedProcess(argv, 69, b"", b"licence not agreed")

    def relative(argv, **kw):
        return subprocess.CompletedProcess(argv, 0, b"--path-format=absolute\n.git\n", b"")

    for broken in (no_git, relative):
        with pytest.raises(ACCEPT.Refused, match="main checkout"):
            ACCEPT.shared_state_dir(cfg, run=broken)
    elsewhere = HilConfig(state_dir=tmp_path, base=DUT, serial_remote="", lamps_read_only=True)
    assert ACCEPT.shared_state_dir(elsewhere, run=git) == tmp_path


def test_the_live_tap_keeps_its_own_connection_alive():
    cfg = HilConfig(base=DUT, serial_remote="", lamps_read_only=True)
    argv = ch.tap_argv(cfg, "mosquitto_sub")
    assert argv[:7] == ["ssh", "-o", "ControlPath=none", "-o", "ServerAliveInterval=5",
                        "-o", "ServerAliveCountMax=3"]
    assert argv[-1] == "mosquitto_sub"


def test_a_record_left_in_the_worktree_s_own_state_refuses_a_write_step(tmp_path, monkeypatch):
    monkeypatch.setattr(ACCEPT.config_mod, "HIL_ROOT", tmp_path / "wt")
    cfg = HilConfig(state_dir=tmp_path / "wt" / "state", base=DUT, serial_remote="",
                    lamps_read_only=True)
    main = tmp_path / "main"

    def git(argv, **kw):
        return subprocess.CompletedProcess(argv, 0, ("%s/.git\n" % main).encode(), b"")

    pending = ACCEPT.Pending(cfg, run=git)
    assert pending.path == main / "tools" / "hil" / "state" / "cluster_ha" / "pending.json"
    pending.refuse_if_held()
    pending.local.parent.mkdir(parents=True)
    pending.local.write_text("[]")
    with pytest.raises(ACCEPT.Refused, match="this checkout"):
        pending.refuse_if_held()


def test_a_face_with_its_configs_and_an_unannounced_input_is_not_blind(world):
    nodes = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    face = nodes[0]
    face.lamps = []
    face.inputs = [{"short_address": 5, "instance_count": 1, "ha_device": "controller"}]
    configs = {t: p for t, p in world.retained.items()
               if t.endswith("/config") and CID_A not in t}
    assert not ch.blind(face, configs)
    face.lamps = [{"virtual_lamp_id": 1, "ha_entity_enabled": True}]
    assert ch.blind(face, configs), "a node whose lamps have no config is blind beside its face"


def test_an_entity_that_changed_during_the_read_and_a_node_that_does_not_retain_are_not_missing(
        world):
    before = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    after = ACCEPT.observe(ACCEPT.node_clients(world.cfg, []))
    before[0].lamps.append({"virtual_lamp_id": 7, "ha_entity_enabled": True})
    configs = {t: p for t, p in world.retained.items() if t.endswith("/config")}
    assert ch.check_missing(before, after, configs) == []
    after[0].lamps.append({"virtual_lamp_id": 7, "ha_entity_enabled": True})
    assert len(ch.check_missing(before, after, configs)) == 1
    before[0].ha["retain_discovery"] = False
    assert ch.check_missing(before, after, configs) == []


def test_a_move_that_cannot_be_put_back_names_its_held_record(world, monkeypatch, capsys):
    monkeypatch.setenv(ACCEPT.MOVE_ENV, "1")
    monkeypatch.setattr(ch, "LiveTap", FakeTap(world))
    original, calls = world.patch, []

    def dying(base, path, body):
        calls.append(body)
        if len(calls) > 1:
            raise requests.ConnectionError("node gone")
        original(base, path, body)

    world.patch = dying
    assert ACCEPT.main(["move", "vl:1"]) == ACCEPT.INVALID
    assert str(ACCEPT.Pending(world.cfg).path) in capsys.readouterr().err


def test_a_step_that_cannot_look_for_its_record_says_one_may_be_held(monkeypatch, capsys):
    def refusing(cfg, run=None):
        raise ACCEPT.Refused("git did not name the main checkout")

    monkeypatch.setattr(ACCEPT, "Pending", refusing)
    monkeypatch.setattr(ACCEPT.config_mod, "load", lambda: None)
    ACCEPT.note_held("move")
    err = capsys.readouterr().err
    assert "may be held" in err and "pending.json" in err and "git did not name" in err
    ACCEPT.note_held("read")
    assert capsys.readouterr().err == ""
