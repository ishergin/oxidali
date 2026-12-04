from __future__ import annotations

import argparse
import contextlib
import dataclasses
import json
import os
import re
import subprocess
import sys
import time
import traceback
from pathlib import Path

import requests

DESCRIPTION = """Acceptance of the transparent cluster in Home Assistant (ADR-037).

read       read-only tier: REST of every inspected node, the broker's retained discovery
           configs and Home Assistant's registry; writes nothing anywhere.
move E     write tier, HIL_ALLOW_HA_DEVICE_MOVE=1: moves the named entity E (vl:N,
           group:N, input:N or scene-select) Controller -> Cluster -> Controller.
handover   write tier, HIL_ALLOW_FACE_HANDOVER=1: show_cluster off on the face, the next
           node takes it over, show_cluster back on, the face returns.
restore    puts back what a killed write step left in its restore file."""

sys.path.insert(0, str(Path(__file__).resolve().parent))

from hil import cluster_ha as ch
from hil import config as config_mod
from hil import durable
from hil.api import ApiError, Client
from hil.wait import wait_until

MOVE_ENV = "HIL_ALLOW_HA_DEVICE_MOVE"
HANDOVER_ENV = "HIL_ALLOW_FACE_HANDOVER"
SNAPSHOT_GAP_S = 5.0
REGISTRY_SETTLE_S = 60.0
REGISTRY_QUIET_S = 15.0
REGISTRY_POLL_S = 5.0
WAIT_POLL_S = 2.0
MOVE_DEADLINE_S = 60.0
CONSENSUS_DEADLINE_S = 30.0
HANDOVER_DEADLINE_S = 120.0
HANDOVER_SETTLE_S = 20.0
RESTORE_DEADLINE_S = 60.0
TAP_ATTACH_S = 30.0
MOVE_TAP_BOUND_S = (TAP_ATTACH_S + 2 * (2 * MOVE_DEADLINE_S + REGISTRY_SETTLE_S)
                    + RESTORE_DEADLINE_S + 4 * ch.SSH_SLACK_S)
HANDOVER_TAP_BOUND_S = (TAP_ATTACH_S + 2 * HANDOVER_DEADLINE_S + HANDOVER_SETTLE_S
                        + RESTORE_DEADLINE_S + 4 * ch.SSH_SLACK_S)
STATE_SUBPATH = Path("tools") / "hil" / "state"
PENDING_SUBPATH = Path("cluster_ha") / "pending.json"
GIT_SLACK_S = 10.0
GREEN, RED, INVALID = 0, 1, 2
ENTITY = re.compile(r"(vl|group|input):(\d+)|scene-select")
ROUTES = {"vl": "virtual-lamps", "group": "groups", "input": "input-devices"}
OBJECT_IDS = {"vl": r"a%d_vl_%d", "group": r"a%d_group_%d", "input": r"a%d_in%d_\d+"}


def client_for(cfg, base):
    return Client(dataclasses.replace(cfg, base=base))


def node_clients(cfg, extra):
    bases = [cfg.base] + ([cfg.peer().base] if cfg.has_peer else []) + list(extra)
    seen, out = set(), []
    for base in bases:
        if base and base.rstrip("/") not in seen:
            seen.add(base.rstrip("/"))
            out.append(client_for(cfg, base))
    return out


def observe(clients):
    nodes = [ch.observe_node(ch.ReadOnlyRest(c)) for c in clients]
    return ch.publishing_nodes(nodes)


def config_filter(nodes):
    return "%s/+/+/+/config" % nodes[0].ha["discovery_prefix"]


def availability_topic(nodes):
    return ch.face_root(nodes[0]) + "availability"


def retained(broker, nodes):
    found = broker.retained([config_filter(nodes), availability_topic(nodes)])
    availability = found.pop(availability_topic(nodes), None)
    return found, availability


def settled_registry(registry, clock=time.monotonic, sleep=time.sleep):
    previous, since = registry.snapshot(), clock()
    deadline = since + REGISTRY_SETTLE_S
    while clock() < deadline:
        sleep(REGISTRY_POLL_S)
        current = registry.snapshot()
        if current != previous:
            previous, since = current, clock()
        elif clock() - since >= REGISTRY_QUIET_S:
            return current
    return None


TRANSIENT = (ApiError, requests.RequestException, ch.InstrumentUnreadable,
             subprocess.TimeoutExpired)
UNREADABLE = TRANSIENT + (ValueError, KeyError)


def patiently(predicate, errors=None):
    def attempt():
        try:
            return predicate()
        except TRANSIENT as exc:
            if errors is not None:
                errors[:] = [exc]
            return None

    return attempt


def settled_nodes(clients, errors=None):
    def unpending():
        nodes = observe(clients)
        return nodes if nodes and all(n.face.get("state") != ch.PENDING for n in nodes) else None

    return wait_until(patiently(unpending, errors), CONSENSUS_DEADLINE_S,
                      interval_s=WAIT_POLL_S)


def read_tier(cfg, clients, broker, registry, sleep=time.sleep):
    try:
        return judged(clients, broker, registry, sleep)
    except UNREADABLE as exc:
        return INVALID, ["an instrument did not answer: %r" % exc], []


def judged(clients, broker, registry, sleep):
    errors = []
    nodes = settled_nodes(clients, errors)
    if not nodes:
        return INVALID, ["no publishing node, or a face state still pending after %.0f s%s"
                         % (CONSENSUS_DEADLINE_S,
                            "; last error: %r" % errors[0] if errors else "")], []
    face, _ = ch.face_consensus(nodes)
    if face is not None and face not in {n.number for n in nodes}:
        return INVALID, ["INCONCLUSIVE: node %s publishes the cluster but was not inspected "
                         "(--extra-node)" % face], []
    first, earlier = retained(broker, nodes)
    sleep(SNAPSHOT_GAP_S)
    second, availability = retained(broker, nodes)
    invalid = ch.validity(nodes, first, second)
    if earlier != availability:
        invalid.append("the cluster availability changed between two reads: %r, then %r"
                       % (earlier, availability))
    if invalid:
        return INVALID, invalid, []
    reg = settled_registry(registry)
    if reg is None:
        return INVALID, ["Home Assistant's registry kept changing for %.0f s"
                         % REGISTRY_SETTLE_S], []
    findings = [f for n in nodes for f in ch.check_own_entities(n, second)]
    findings += ch.check_face(nodes, second, availability)
    findings += ch.check_missing(nodes, observe(clients), second)
    findings += ch.check_device_blocks(nodes, second)
    orphans, unattributed = ch.check_orphans(nodes, second)
    findings += orphans + ch.check_registry(nodes, second, reg)
    return (RED if findings else GREEN), findings, unattributed


def report(verdict, findings, unattributed, out=print):
    out("cluster HA acceptance: %s" % {GREEN: "GREEN", RED: "RED", INVALID: "INVALID"}[verdict])
    for line in findings:
        out("  - %s" % line)
    if unattributed:
        out("INCONCLUSIVE for %d dali2rust config(s) of a node not inspected here: %s"
            % (len(unattributed), unattributed))
    return verdict if verdict != GREEN or not unattributed else INVALID


@dataclasses.dataclass(frozen=True)
class Entity:
    kind: str
    number: int

    @classmethod
    def parse(cls, spec):
        match = ENTITY.fullmatch(spec)
        if not match:
            raise Refused("entity %r: expected vl:N, group:N, input:N or scene-select" % spec)
        return cls("scene-select", 0) if match.group(1) is None else \
            cls(match.group(1), int(match.group(2)))

    def route(self, adapter):
        if self.kind == "scene-select":
            return "adapters/%d" % adapter
        return "adapters/%d/%s/%d" % (adapter, ROUTES[self.kind], self.number)

    @property
    def field(self):
        return "scene_select_ha_device" if self.kind == "scene-select" else "ha_device"

    def object_id(self, adapter):
        if self.kind == "scene-select":
            return re.compile(r"a%d_scene_select" % adapter)
        return re.compile(OBJECT_IDS[self.kind] % (adapter, self.number))


def shared_state_dir(cfg, run=subprocess.run):
    if Path(cfg.state_dir) != config_mod.HIL_ROOT / "state":
        return Path(cfg.state_dir)
    try:
        proc = run(["git", "-C", str(config_mod.HIL_ROOT), "rev-parse",
                    "--path-format=absolute", "--git-common-dir"],
                   capture_output=True, timeout=GIT_SLACK_S)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise Refused("git did not name the main checkout, where the restore record "
                      "lives: %r" % exc)
    common = Path(proc.stdout.decode("utf-8", "replace").strip() or ".")
    if proc.returncode != 0 or not common.is_absolute():
        raise Refused("git did not name the main checkout, where the restore record "
                      "lives: exit %s, %s" % (proc.returncode,
                                              proc.stderr.decode("utf-8", "replace")[:200]))
    return common.parent / STATE_SUBPATH


class Pending:
    def __init__(self, cfg, run=subprocess.run):
        self.path = shared_state_dir(cfg, run) / PENDING_SUBPATH
        self.local = Path(cfg.state_dir) / PENDING_SUBPATH

    def load(self):
        try:
            return json.loads(self.path.read_text())
        except FileNotFoundError:
            return []

    def refuse_if_held(self):
        if self.path.exists():
            raise Refused("%s holds what an earlier write step has not put back: run "
                          "`cluster_ha_acceptance.py restore` first (tools/hil/CLUSTER_HA.md)"
                          % self.path)
        if self.local.exists():
            raise Refused("%s holds what a write step of this checkout has not put back: "
                          "move it to %s and run `cluster_ha_acceptance.py restore`"
                          % (self.local, self.path))

    def hold(self, steps):
        self.refuse_if_held()
        self.path.parent.mkdir(parents=True, exist_ok=True)
        durable.write_json(self.path, steps)

    def clear(self):
        self.path.unlink(missing_ok=True)


def restore_step(client, node, path, field, value):
    return {"base": client.base, "controller_id": node.controller_id, "path": path,
            "field": field, "value": value}


def put_back(client, step, log=print):
    if client._req("GET", step["path"]).get(step["field"]) != step["value"]:
        client._req("PATCH", step["path"], {step["field"]: step["value"]})
        log("restored %s %s %s=%r" % (step["base"], step["path"], step["field"], step["value"]))
    now = client._req("GET", step["path"]).get(step["field"])
    return [] if now == step["value"] else [
        "%s %s: %s reads %r after the restore, not %r"
        % (step["base"], step["path"], step["field"], now, step["value"])]


@contextlib.contextmanager
def held_write(pending, client, step, findings, log):
    pending.hold([step])
    try:
        yield
    finally:
        back = put_back(client, step, log)
        if not back:
            pending.clear()
        findings += back


def replay(cfg, steps, log=print):
    failed = []
    for step in steps:
        client = client_for(cfg, step["base"])
        try:
            answers = client._req("GET", "settings/home-assistant").get("controller_id")
            if answers != step["controller_id"]:
                failed.append("%s answers as %r, the restore file names %r: nothing written"
                              % (step["base"], answers, step["controller_id"]))
                continue
            failed += put_back(client, step, log)
        except Exception as exc:
            failed.append("%s %s: %r" % (step["base"], step["path"], exc))
    return failed


class Refused(Exception):
    pass


def gate(env):
    if os.environ.get(env) != "1":
        raise Refused("this step changes the owner's Home Assistant: it runs only with %s=1 "
                         "and the owner's go-ahead for this run (tools/hil/CLUSTER_HA.md)"
                         % env)


def entity_topics(node, configs, entity):
    pattern = entity.object_id(node.adapter_id)
    prefix = node.ha["discovery_prefix"]
    return {t: p for t, p in configs.items()
            if (lambda c: c is not None and c.node_id == node.controller_id
                and pattern.fullmatch(c.object_id))(ch.parse_config_topic(t, prefix))}


def watch_leg(tap, t0, topics, wanted):
    def verdicts():
        return {t: ch.moved(tap.since(t0, {t}), wanted) for t in topics}

    wait_until(lambda: all(v in ("moved", "in_place") for v in verdicts().values()),
               MOVE_DEADLINE_S)
    return ["%s: %s towards %s" % (t, v, wanted) for t, v in verdicts().items() if v != "moved"]


def registry_follows(registry, before, wanted):
    def landed():
        now = registry.snapshot()
        return all(uid in now and now[uid].registry_id == e.registry_id
                   and now[uid].entity_id == e.entity_id
                   and set(wanted) <= now[uid].device_identifiers
                   for uid, e in before.items()) and now

    seen = wait_until(patiently(landed), MOVE_DEADLINE_S + REGISTRY_SETTLE_S,
                      interval_s=REGISTRY_POLL_S)
    if seen:
        return []
    now = registry.snapshot()
    return ["Home Assistant %s: before %s, now %s, wanted under %s"
            % (uid, e, now.get(uid), list(wanted)) for uid, e in before.items()]


def move_leg(client, node, entity, setting, tap, topics, registry, before):
    t0 = time.monotonic()
    client._req("PATCH", entity.route(node.adapter_id), {entity.field: setting})
    wanted = ch.wanted_ids(node, setting)
    found = watch_leg(tap, t0, topics, wanted)
    return found or registry_follows(registry, before, wanted)


def move_preconditions(node, configs, entity, setting, before):
    out = [] if node.role != "standby" else ["%s is a standby: it publishes nothing" % node.base]
    if not node.cluster.get("enabled") or not node.cluster.get("cluster_name"):
        out.append("the node is in no named cluster, so there is no cluster device")
    if setting != ch.CONTROLLER:
        out.append("the entity starts on %r; this step starts from controller" % setting)
    if not configs:
        out.append("the entity has no retained discovery config: nothing to observe")
    missing = sorted(set(unique_ids(configs)) - set(before))
    if missing:
        out.append("Home Assistant's registry has no entity for %s" % missing)
    return out


def unique_ids(configs):
    return [(ch.config_doc(p) or {}).get("unique_id") for p in configs.values()]


def run_move(cfg, args, broker, registry, tap_factory, log=print):
    gate(MOVE_ENV)
    pending = Pending(cfg)
    pending.refuse_if_held()
    client = client_for(cfg, args.node or cfg.base)
    node = ch.observe_node(ch.ReadOnlyRest(client))
    entity = Entity.parse(args.entity)
    setting = client._req("GET", entity.route(node.adapter_id)).get(entity.field)
    configs = entity_topics(node, broker.retained([config_filter([node])]), entity)
    reg = registry.snapshot()
    before = {uid: reg[uid] for uid in unique_ids(configs) if uid in reg}
    refused = move_preconditions(node, configs, entity, setting, before)
    if refused:
        return INVALID, refused
    step = restore_step(client, node, entity.route(node.adapter_id), entity.field, setting)
    findings = []
    with held_write(pending, client, step, findings, log):
        findings += move_legs(cfg, args, (client, node, entity), tap_factory, configs,
                              registry, before, log)
    findings += configs_back(broker, node, configs)
    return (RED if findings else GREEN), findings


def move_legs(cfg, args, target, tap_factory, configs, registry, before, log):
    client, node, entity = target
    findings = []
    with tap_factory(cfg, [config_filter([node])], MOVE_TAP_BOUND_S) as tap:
        tap.attach(set(configs), TAP_ATTACH_S)
        for leg in (ch.CLUSTER, ch.CONTROLLER):
            log("move %s -> %s" % (args.entity, leg))
            findings += move_leg(client, node, entity, leg, tap, set(configs), registry, before)
            if findings:
                break
        tap.verify()
    return findings


def configs_back(broker, node, configs):
    def back():
        now = broker.retained([config_filter([node])])
        return all(now.get(t) == p for t, p in configs.items())

    if wait_until(patiently(back), RESTORE_DEADLINE_S, interval_s=WAIT_POLL_S):
        return []
    return ["the retained configs %s did not come back byte for byte within %.0f s"
            % (sorted(configs), RESTORE_DEADLINE_S)]


def handover_plan(nodes):
    face, disagreement = ch.face_consensus(nodes)
    if disagreement or face is None:
        return None, None, disagreement or ["no node publishes the cluster"]
    by_number = {n.number: n for n in nodes}
    if face not in by_number:
        return None, None, ["the face, node %s, is not REST-reachable here" % face]
    heard = by_number[face].status.get("nodes") or ()
    wanting = sorted(h["node"] for h in heard
                     if h.get("heard") and h.get("home_assistant_face") and h["node"] != face)
    if not wanting:
        return None, None, ["no other live node has show_cluster on to take the face over"]
    if wanting[0] not in by_number:
        return None, None, ["the next face, node %s, is not REST-reachable here" % wanting[0]]
    return by_number[face], by_number[wanting[0]], []


def face_is(clients, number):
    face, disagreement = ch.face_consensus(observe(clients))
    return not disagreement and face == number


def handover_leg(clients, wanted):
    reached = wait_until(patiently(lambda: face_is(clients, wanted)), HANDOVER_DEADLINE_S,
                         interval_s=WAIT_POLL_S)
    return [] if reached else ["node %s did not become the face within %.0f s"
                               % (wanted, HANDOVER_DEADLINE_S)]


def tap_verdict(tap, t0, shared, availability):
    out = ["%s retracted during the hand-over" % m.topic
           for m in tap.since(t0, set(shared)) if m.empty]
    out += ["the cluster availability went %r during the hand-over" % m.payload
            for m in tap.since(t0, {availability}) if m.payload != ch.ONLINE]
    return out


def shared_restored(broker, nodes, shared):
    now, availability = retained(broker, nodes)
    face_now = ch.face_topics(nodes[0], now)
    out = [] if availability == ch.ONLINE else ["cluster availability is %r" % availability]
    if face_now != shared:
        out.append("the cluster configs differ from before: %s"
                   % ch.changed_topics(shared, face_now))
    return out


def run_handover(cfg, args, broker, tap_factory, log=print, sleep=time.sleep):
    gate(HANDOVER_ENV)
    pending = Pending(cfg)
    pending.refuse_if_held()
    clients = node_clients(cfg, args.extra_node)
    nodes = observe(clients)
    face, successor, refused = handover_plan(nodes)
    if refused:
        return INVALID, refused
    shared = ch.face_topics(nodes[0], retained(broker, nodes)[0])
    if not shared:
        return INVALID, ["no cluster config is retained, so a hand-over shows nothing"]
    face_client = client_for(cfg, face.base)
    step = restore_step(face_client, face, "settings/home-assistant", "show_cluster", True)
    findings = []
    with held_write(pending, face_client, step, findings, log):
        findings += handover_legs(cfg, (clients, nodes, face, successor), tap_factory, shared,
                                  (log, sleep))
    findings += shared_restored(broker, nodes, shared)
    return (RED if findings else GREEN), findings


def handover_legs(cfg, plan, tap_factory, shared, io):
    clients, nodes, face, successor = plan
    log, sleep = io
    face_client, availability = client_for(cfg, face.base), availability_topic(nodes)
    findings = []
    with tap_factory(cfg, [config_filter(nodes), availability], HANDOVER_TAP_BOUND_S) as tap:
        tap.attach(set(shared) | {availability}, TAP_ATTACH_S)
        try:
            log("show_cluster off on node %s; node %s should take over"
                % (face.number, successor.number))
            t0 = time.monotonic()
            face_client._req("PATCH", "settings/home-assistant", {"show_cluster": False})
            findings += handover_leg(clients, successor.number)
        finally:
            log("show_cluster back on on node %s" % face.number)
            face_client._req("PATCH", "settings/home-assistant", {"show_cluster": True})
            findings += handover_leg(clients, face.number)
        sleep(HANDOVER_SETTLE_S)
        tap.verify()
        findings += tap_verdict(tap, t0, shared, availability)
    return findings


def restore(cfg, log=print):
    pending = Pending(cfg)
    if not pending.path.exists() and pending.local.exists():
        raise Refused("%s holds a record of this checkout: move it to %s first"
                      % (pending.local, pending.path))
    if not pending.path.exists():
        log("cluster HA acceptance: nothing to restore (%s is absent)" % pending.path)
        return GREEN
    failed = replay(cfg, pending.load(), log)
    if not failed:
        pending.clear()
    return report(RED if failed else GREEN, failed, [], out=log)


def tools(cfg):
    registry = ch.HaRegistry(cfg, cfg.ha_config_dir)
    return ch.BrokerReader(cfg), registry


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=DESCRIPTION,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("step", choices=("read", "move", "handover", "restore"))
    parser.add_argument("entity", nargs="?", help="for move: vl:N, group:N, input:N, scene-select")
    parser.add_argument("--node", help="for move: the node whose entity moves (default HIL_BASE)")
    parser.add_argument("--extra-node", action="append", default=[],
                        help="another cluster node's URL to inspect (repeatable)")
    args = parser.parse_args(argv)
    if args.step == "move" and not args.entity:
        parser.error("move needs an entity")
    try:
        return run_step(args)
    except Refused as exc:
        print("cluster HA acceptance: INVALID — %s" % (exc,), file=sys.stderr)
        return INVALID
    except UNREADABLE as exc:
        print("cluster HA acceptance: INVALID — %s" % (exc,), file=sys.stderr)
        note_held(args.step)
        return INVALID
    except Exception:
        print("cluster HA acceptance: INVALID — the toolkit failed:\n%s"
              % traceback.format_exc(), file=sys.stderr)
        note_held(args.step)
        return INVALID


def note_held(step):
    if step not in ("move", "handover"):
        return
    try:
        path = Pending(config_mod.load()).path
    except Refused as exc:
        print("cluster HA acceptance: a restore record may be held under the main checkout's "
              "%s, and it cannot be looked for: %s" % (STATE_SUBPATH / PENDING_SUBPATH, exc),
              file=sys.stderr)
        return
    if path.exists():
        print("cluster HA acceptance: %s still holds what this step did not put back: run "
              "`cluster_ha_acceptance.py restore`" % path, file=sys.stderr)


def run_step(args):
    cfg = config_mod.load()
    broker, registry = tools(cfg)
    if args.step == "read":
        verdict, findings, unattributed = read_tier(cfg, node_clients(cfg, args.extra_node),
                                                    broker, registry)
        return report(verdict, findings, unattributed)
    if args.step == "restore":
        return restore(cfg)
    if args.step == "move":
        return report(*run_move(cfg, args, broker, registry, ch.LiveTap), [])
    return report(*run_handover(cfg, args, broker, ch.LiveTap), [])


if __name__ == "__main__":
    sys.exit(main())
