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
            config = json.loads(payload)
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
            lines = ["1 %d %s %s" % (len(p), t, p) for t, p in sorted(self.retained.items())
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

    def __call__(self, cfg, filters):
        self.filters = filters
        return self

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
    for name in ("SNAPSHOT_GAP_S", "REGISTRY_POLL_S", "TAP_ATTACH_S"):
        monkeypatch.setattr(ACCEPT, name, 0)
    monkeypatch.setattr(ACCEPT, "CONSENSUS_DEADLINE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "MOVE_DEADLINE_S", 0.2)
    monkeypatch.setattr(ACCEPT, "REGISTRY_SETTLE_S", 0.2)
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


def test_a_subscriber_line_carries_retain_length_topic_and_a_payload_with_spaces():
    assert ch.parse_sub_line("1 9 a/b/c {\"x\": 1}\n") == (True, 9, "a/b/c", '{"x": 1}')
    assert ch.parse_sub_line("0 0 a/b") == (False, 0, "a/b", "")
    assert ch.parse_sub_line("garbage") is None


def test_the_subscriber_command_is_quoted_and_formats_the_length():
    command = ch.sub_command(["home/+/x y/#"], 3)
    assert shlex.split(command) == ["mosquitto_sub", "-F", ch.SUB_FORMAT, "-W", "3",
                                    "-t", "home/+/x y/#"]


def test_the_retained_reader_keeps_only_retained_non_empty_messages():
    out = b"1 2 a/x {}\n0 2 a/live {}\n1 0 a/gone \nnoise\n"
    reader = ch.BrokerReader(HilConfig(), run=lambda *a, **k: subprocess.CompletedProcess(
        a, 0, out, b""))
    assert reader.retained(["a/#"]) == {"a/x": "{}"}


def test_the_live_tap_stamps_every_message_and_sees_an_empty_retraction():
    class _Proc:
        stdout = [b"0 0 t/c \n", b"0 2 t/c {}\n"]

        def terminate(self):
            pass

        def wait(self, timeout=None):
            return 0

    stamps = iter([1.0, 2.0])
    with ch.LiveTap(HilConfig(), ["t/#"], popen=lambda *a, **k: _Proc(),
                    clock=lambda: next(stamps)) as tap:
        tap.reader.join(timeout=5)
    assert [(m.at, m.empty, m.payload) for m in tap.since(0)] == [(1.0, True, ""),
                                                                   (2.0, False, "{}")]
    assert tap.since(1.5) == [tap.messages[1]]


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
    pending.hold([{"base": PEER, "path": "settings/home-assistant",
                   "body": {"show_cluster": True}}])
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
