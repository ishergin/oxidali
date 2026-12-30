#!/usr/bin/env python3
import argparse
import concurrent.futures
import json
import pathlib
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

LAMPS = 64
HTTP_PORT = 8080
FIRST_HOST = 10
SETTLE_DEADLINE_S = 240
PEER_ON_THE_WIRE = 1
CONTROLLER_LINE = re.compile(r"^  controller dev=%d (on|off)" % PEER_ON_THE_WIRE)
ROLE_DEADLINE_S = 30
COPY_DEADLINE_S = 60
PAIR_LEVEL = 140
STANDBY_LEVEL = 60
RETURNED_LEVEL = 170
STANDBY_REFUSAL = "controller_standby"
OPERATION_DEADLINE_S = 300
WIRE_DEADLINE_S = 20
CLUSTER_NAME = "sim"
FRAMES_LINE = re.compile(r"^  frames (\d+)\.\.(\d+): (.*)")
LEVELS_LINE = re.compile(r"^  levels (.*)")
STEADY_WINDOW_S = 30
PRESS_LINE = re.compile(r"^  (press|release) dev=\d+ inst=\d+: (\d+) event frame")
FOREIGN_LINE = re.compile(r"^  foreign 0x[0-9A-F]{4}: (.*)")
NUMBERS_PER_NODE = 16
LOSS_PERCENT = 20
LOSS_DELAY_MS = 30
LOSS_WINDOW_S = 20
GO_TO_SCENE_4_FOR_ALL = "FF14"
LOCAL_SCENE = 4
BUTTON_DEVICE = 0
BUTTON_INSTANCE = 2
FEWEST_NODES = 3
RECORDS_OFFSET = 9
SCENE_OFFSET = 5
LOSSY_OFFSET = 10
NEIGHBOUR_LAMP = 7
NEIGHBOUR_LAMP_LEVEL = 91
FOREIGN_LEVEL = 150
GROUP_ADDRESS = 0x80
ADDRESS_SHIFT = 8
LOSS_LEVEL = 111
AFTER_LOSS_LEVEL = 112
CUT_LEVEL = 120
AFTER_CUT_LEVEL = 121
LOSS_COMMAND_WINDOW_S = 3
SPREAD_DEADLINE_S = 90
SLOW_SPREAD_DEADLINE_S = 240
SILENCE_DEADLINE_S = 60
RETURN_DEADLINE_S = 120
STALE_REVISION = "cluster_stale_revision"
BLOCK_FULL = "cluster_block_full"
LAMP_NOT_SHARED = "lamp_not_shared"
ALWAYS_ZERO = ("bind_failures_total", "rejected_frames_total", "unknown_version_frames_total", "other_cluster_frames_total")


class Node:
    def __init__(self, index, subnet, run_dir):
        self.index = index
        self.base = "http://%s.%d:%d" % (subnet, FIRST_HOST + index, HTTP_PORT)
        self.dir = pathlib.Path(run_dir) / ("n%d" % index)

    def call(self, method, path, body=None, timeout=30):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.base + path, data=data, method=method)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                raw = response.read()
                return response.status, (json.loads(raw) if raw else None)
        except urllib.error.HTTPError as error:
            raw = error.read()
            try:
                return error.code, json.loads(raw)
            except ValueError:
                return error.code, raw.decode(errors="replace")
        except OSError as error:
            return 0, repr(error)

    def get(self, path):
        return self.must("GET", path, ok=(200,))

    def must(self, method, path, body=None, ok=(200, 201, 202, 204)):
        status, answer = self.call(method, path, body)
        if status not in ok:
            raise RuntimeError("node %d %s %s -> %s %s" % (self.index, method, path, status, answer))
        return answer

    def console(self, line, pattern):
        log = self.dir / "log"
        before = log.stat().st_size
        with open(self.dir / "ctl", "w") as ctl:
            ctl.write(line + "\n")
        deadline = time.time() + 5
        while time.time() < deadline:
            with open(log, "rb") as handle:
                handle.seek(before)
                whole = handle.read().decode(errors="replace").rpartition("\n")[0]
                for text in whole.splitlines():
                    found = pattern.search(text)
                    if found:
                        return found
            time.sleep(0.02)
        raise RuntimeError("node %d console %r gave no answer" % (self.index, line))

    def frames(self):
        text = self.console("frames", FRAMES_LINE).group(3)
        return [] if text.strip() == "none" else text.split()

    def levels(self):
        pairs = self.console("levels", LEVELS_LINE).group(1).split()
        return {int(short): int(level) for short, level in (pair.split("=") for pair in pairs)}

    def operation(self, answer, poll_s=0.2):
        operation_id = answer["operation_id"]
        deadline, seen = time.time() + OPERATION_DEADLINE_S, False
        while time.time() < deadline:
            not_yet = () if seen else (404,)
            view = self.must("GET", "/api/v1/operations/" + operation_id, ok=(200, *not_yet))
            seen = seen or "status" in view
            if view.get("status") in ("succeeded", "failed", "partially_failed"):
                return view
            time.sleep(poll_s)
        raise RuntimeError("node %d operation %s did not end" % (self.index, operation_id))

    def cluster_stats(self):
        return self.get("/api/v1/stats")["cluster"]


def each(nodes, work):
    with concurrent.futures.ThreadPoolExecutor(len(nodes)) as pool:
        return list(pool.map(work, nodes))


def wait(what, predicate, deadline_s, step=0.25):
    started = time.time()
    while time.time() - started < deadline_s:
        if predicate():
            return time.time() - started
        time.sleep(step)
    raise RuntimeError("timed out after %ds: %s" % (deadline_s, what))


def stats_delta(nodes, before):
    after = each(nodes, Node.cluster_stats)
    total = {}
    for old, new in zip(before, after):
        for key, value in new.items():
            moved = value - old.get(key, 0)
            if moved:
                total[key] = total.get(key, 0) + moved
    return total


def measured(nodes, before):
    frames = [len(n.frames()) for n in nodes]
    return {"frames_per_wire": frames, "counters": stats_delta(nodes, before)}


def prepare(nodes, report):
    def one(node):
        started = time.time()
        scan = node.operation(node.must("POST", "/api/v1/adapters/0/discovery-runs", {"mode": "scan_known_short_addresses"}))
        for lamp in range(LAMPS):
            node.must("PUT", "/api/v1/adapters/0/virtual-lamps/%d/binding" % lamp, {"physical_short_address": lamp})
            node.must("PATCH", "/api/v1/adapters/0/virtual-lamps/%d" % lamp, {"cluster_lamp": True})
        devices = len(node.get("/api/v1/adapters/0/physical-devices")["physical_devices"])
        if scan["status"] != "succeeded" or devices != LAMPS:
            raise RuntimeError("node %d: scan %s found %d gear of %d" % (node.index, scan["status"], devices, LAMPS))
        return {"node": node.index, "scan": scan["status"], "devices": devices, "seconds": round(time.time() - started, 1)}

    report["prepare"] = each(nodes, one)
    started = time.time()
    for node in nodes:
        node.levels()
    report["levels_poll_seconds"] = round(time.time() - started, 3)


def settled(node, others):
    status = node.get("/api/v1/cluster/status")
    heard = sum(1 for row in status["nodes"] if row.get("heard"))
    return status["own"]["block"] == "settled" and heard == others


def join(nodes, report):
    before = each(nodes, Node.cluster_stats)
    started = time.time()
    for node in nodes:
        node.must("PATCH", "/api/v1/cluster", {"enabled": True, "cluster_name": CLUSTER_NAME, "node_number": node.index})
    wait("every node settled and hearing the rest", lambda: all(settled(n, len(nodes) - 1) for n in nodes), SETTLE_DEADLINE_S)
    took = time.time() - started
    joining = stats_delta(nodes, before)
    before = each(nodes, Node.cluster_stats)
    time.sleep(STEADY_WINDOW_S)
    steady = stats_delta(nodes, before)
    report["join"] = {
        "seconds_to_settle": round(took, 1),
        "counters_while_joining": joining,
        "idle_datagrams_sent_per_node_per_s": round(steady.get("datagrams_sent_total", 0) / len(nodes) / STEADY_WINDOW_S, 2),
        "idle_counters_per_%ds" % STEADY_WINDOW_S: steady,
    }


def record_ref(record):
    return {"number": record["number"], "birth_mark": record["birth_mark"]}


def channel_known(node, number):
    status, _ = node.call("GET", "/api/v1/cluster/channels/%d" % number)
    return status == 200


def compose(nodes, home, number, name, lamps_of):
    record = record_ref(home.must("POST", "/api/v1/cluster/channels", {"number": number, "name": name}))
    wait("channel %d known on every node" % number, lambda: all(channel_known(n, number) for n in nodes), 60)

    def one(node):
        lamps = lamps_of(node)
        if not lamps:
            return None
        body = {"channels": [dict(record, virtual_lamps=lamps)]}
        started = time.time()
        view = node.operation(node.must("PUT", "/api/v1/cluster/channel-lamps", body))
        result = view.get("result") or {}
        return {"node": node.index, "status": view["status"], "programmed": result.get("programmed_total"),
                "failed": result.get("failed_total"), "seconds": round(time.time() - started, 1)}

    return record, [row for row in each(nodes, one) if row]


def command(nodes, origin, number, body, expect):
    for node in nodes:
        node.frames()
    before = each(nodes, Node.cluster_stats)
    started = time.time()
    status, answer = origin.call("PUT", "/api/v1/cluster/channels/%d/target-state" % number, body)
    outcome = {"request": body, "status": status, "answer": answer}
    if status != 200:
        outcome["error"] = "refused"
    if expect is not None:
        try:
            wait("lamps reach %s" % body, lambda: all(expect(n.levels()) for n in nodes), WIRE_DEADLINE_S, 0.02)
            outcome["seen_within_seconds"] = round(time.time() - started, 3)
        except RuntimeError as error:
            outcome["error"] = str(error)
    time.sleep(1.0)
    outcome.update(measured(nodes, before))
    return outcome


def scenario_one_group(nodes, report):
    everyone = list(range(LAMPS))
    record, composed = compose(nodes, nodes[0], 0, "everything", lambda node: everyone)
    all_at = lambda level: (lambda levels: all(levels.get(short) == level for short in everyone))
    lit = lambda levels: all(levels.get(short, 0) > 0 for short in everyone)
    steps = []
    steps.append(command(nodes, nodes[0], 0, {"power": "off"}, all_at(0)))
    steps.append(command(nodes, nodes[0], 0, {"power": "on"}, lit))
    steps.append(command(nodes, nodes[3 % len(nodes)], 0, {"level": 128}, all_at(128)))
    for _ in range(5):
        steps.append(command(nodes, nodes[1 % len(nodes)], 0, {"dim": "step_up"}, None))
    time.sleep(1)
    after_steps = sorted({level for node in nodes for level in node.levels().values()})
    if after_steps != [133]:
        report.setdefault("errors", {})["five steps"] = "levels %s, expected 133 on every lamp" % after_steps
    steps.append(command(nodes, nodes[-1], 0, {"power": "off"}, all_at(0)))
    report["one_group_of_all"] = {"lamps": LAMPS * len(nodes), "compose": composed, "commands": steps,
                                  "levels_after_five_steps": after_steps, "record": record}


def scenario_dozens(nodes, report):
    channels = []
    for index in range(6):
        number = 1 + index
        home = nodes[index % len(nodes)]
        lamps = list(range(index * 10, index * 10 + 10))
        _, composed = compose(nodes, home, home.index * 16 + number, "zone %d" % index, lambda node, lamps=lamps: lamps)
        channels.append({"number": home.index * 16 + number, "lamps": lamps, "compose_failed": [row for row in composed if row["status"] != "succeeded"]})
    before = each(nodes, Node.cluster_stats)
    for node in nodes:
        node.frames()

    def fire(pair):
        origin, channel = pair
        return origin.call("PUT", "/api/v1/cluster/channels/%d/target-state" % channel["number"], {"level": 100 + channel["number"] % 50})[0]

    started = time.time()
    statuses = each([(nodes[(i * 3) % len(nodes)], channel) for i, channel in enumerate(channels)], fire)
    def reached(node):
        levels = node.levels()
        return all(levels.get(short) == 100 + channel["number"] % 50 for channel in channels for short in channel["lamps"])

    outcome = {"statuses": statuses}
    try:
        wait("six channels at their levels", lambda: all(reached(n) for n in nodes), WIRE_DEADLINE_S, 0.05)
        outcome["seen_within_seconds"] = round(time.time() - started, 3)
    except RuntimeError as error:
        outcome["error"] = str(error)
    if any(status != 200 for status in statuses):
        outcome["error"] = "refused"
    outcome.update(measured(nodes, before))

    slider_channel = channels[0]
    before = each(nodes, Node.cluster_stats)
    for node in nodes:
        node.frames()
    origin = nodes[2 % len(nodes)]
    started = time.time()
    refused = 0
    for level in range(40, 241, 4):
        status, _ = origin.call("PUT", "/api/v1/cluster/channels/%d/target-state" % slider_channel["number"], {"level": level})
        refused += status != 200
        time.sleep(0.04)
    slider = {"setpoints": 51, "refused": refused, "seconds_sending": round(time.time() - started, 2)}
    if refused:
        slider["error"] = "refused"
    try:
        slider["final_level_seen_within_seconds"] = round(wait("slider's last level everywhere", lambda: all(at_level(n, slider_channel["lamps"], 240) for n in nodes), WIRE_DEADLINE_S, 0.05), 3)
    except RuntimeError as error:
        slider["error"] = str(error)
    slider.update(measured(nodes, before))
    report["dozens_across_nodes"] = {"channels": channels, "six_at_once": outcome, "slider": slider,
                                     "burst": burst(nodes, origin, slider_channel)}


def at_level(node, lamps, level):
    levels = node.levels()
    return all(levels.get(short) == level for short in lamps)


def burst(nodes, origin, channel):
    before = each(nodes, Node.cluster_stats)
    for node in nodes:
        node.frames()
    started = time.time()
    statuses = [origin.call("PUT", "/api/v1/cluster/channels/%d/target-state" % channel["number"], {"level": level})[0] for level in range(10, 211, 2)]
    outcome = {"setpoints": len(statuses), "refused": sum(status != 200 for status in statuses), "seconds_sending": round(time.time() - started, 2)}
    if outcome["refused"]:
        outcome["error"] = "refused"
    try:
        outcome["final_level_seen_within_seconds"] = round(wait("burst's last level everywhere", lambda: all(at_level(n, channel["lamps"], 210) for n in nodes), WIRE_DEADLINE_S, 0.05), 3)
    except RuntimeError as error:
        outcome["error"] = str(error)
    outcome.update(measured(nodes, before))
    return outcome


def scenario_caches(nodes, report):
    def full(node):
        rows = node.get("/api/v1/cluster/lamps")["nodes"]
        return sum(1 for row in rows if row["source"] == "cached" and row["lamps"] == LAMPS) == len(nodes) - 1

    wait("every node caches every other node's 64 lamps", lambda: all(full(n) for n in nodes), 180, 1)
    sizes = each(nodes, lambda node: len(json.dumps(node.get("/api/v1/cluster/nodes/%d/lamps" % ((node.index + 1) % len(nodes))))))
    report["caches"] = {"every_node_holds_every_other_nodes_lamps": True, "lamp_list_bytes": sizes,
                        "counters": {node.index: {k: v for k, v in node.cluster_stats().items() if k.startswith("info_") or k.startswith("lamp_") or "gap" in k} for node in nodes}}


def scenario_relay(nodes, report):
    origin = nodes[0]
    record = record_ref(origin.must("POST", "/api/v1/cluster/channels", {"number": 12, "name": "relayed"}))
    wait("relayed channel known everywhere", lambda: all(channel_known(n, 12) for n in nodes), 60)

    def one(target):
        body = {"channels": [dict(record, virtual_lamps=[60, 61, 62, 63])]}
        started = time.time()
        status, answer = origin.call("PUT", "/api/v1/cluster/nodes/%d/channel-lamps" % target.index, body)
        if status != 202:
            return {"node": target.index, "status": status, "answer": answer, "error": "refused"}
        view = origin.operation(answer)
        row = {"node": target.index, "operation": view["status"], "result": view.get("result"), "seconds": round(time.time() - started, 1)}
        if (view.get("result") or {}).get("outcome") != "applied":
            row["error"] = "not applied"
        return row

    report["relay_to_every_node"] = each(nodes[1:], one)


def scenario_silent(nodes, report, args):
    victim = nodes[len(nodes) // 2]
    watcher = nodes[0]
    subprocess.run([args.nodes_script, "stop-one", args.run_dir, str(victim.index)], check=True)
    row_of = lambda rows: next((row for row in rows if row["node"] == victim.index), None)
    heard = lambda: (row_of(watcher.get("/api/v1/cluster/status")["nodes"]) or {}).get("heard")
    restart = lambda: subprocess.run([args.nodes_script, "start-one", args.binary, args.run_dir, str(victim.index)], check=True)
    try:
        silent_after = wait("node %d seen silent" % victim.index, lambda: not heard(), 60)
        listed = row_of(watcher.get("/api/v1/cluster/status")["nodes"]) is not None
        stale = (row_of(watcher.get("/api/v1/cluster/lamps")["nodes"]) or {}).get("source")
        refusal = watcher.call("PUT", "/api/v1/cluster/nodes/%d/lamps/0/target-state" % victim.index, {"level": 10})
    finally:
        restart()
    wait("node %d answers again" % victim.index, lambda: victim.call("GET", "/api/v1/health")[0] == 200, 60)
    back_after = wait("node %d heard again" % victim.index, lambda: bool(heard()), 120)
    wait("node %d settled again" % victim.index, lambda: settled(victim, len(nodes) - 1), SETTLE_DEADLINE_S)
    parts = victim.get("/api/v1/cluster/channel-parts")["channel_parts"]
    report["node_killed_and_back"] = {"node": victim.index, "seconds_until_silent": round(silent_after, 1), "listed_while_silent": listed,
                                      "lamps_source_while_silent": stale,
                                      "lamp_command_while_silent": refusal, "seconds_until_heard_again": round(back_after, 1),
                                      "parts_after_return": [(part["group"], part["link"]) for part in parts]}


def scenario_rules(nodes, report):
    author = nodes[1 % len(nodes)]
    author.must("PATCH", "/api/v1/cluster", {"forward_rules": True})
    source = 'rule "sim all" {\n  when group(15) becomes any_on\n  do cluster.channel(0).level(77)\n}\n'
    revision = author.get("/api/v1/rules")["revision"]
    author.operation(author.must("PUT", "/api/v1/rules", {"base_revision": revision, "source": source}))
    for node in nodes:
        node.frames()
    before = each(nodes, Node.cluster_stats)
    started = time.time()
    status, answer = author.call("POST", "/api/v1/rules/sim%20all/run", {})
    outcome = {"run": [status, answer]}
    everyone = list(range(LAMPS))
    try:
        wait("rule's level on every lamp", lambda: all(at_level(n, everyone, 77) for n in nodes), WIRE_DEADLINE_S, 0.05)
        outcome["seen_within_seconds"] = round(time.time() - started, 3)
    except RuntimeError as error:
        outcome["error"] = str(error)
    outcome.update(measured(nodes, before))
    outcome["rules_stats"] = author.get("/api/v1/stats").get("rules")
    report["rule_on_one_node_drives_a_channel_of_all"] = outcome


def scenario_shared_wire(nodes, report):
    for node in nodes[1:]:
        node.must("PATCH", "/api/v1/cluster", {"wire_same_as": 0})
    owner = lambda node: (node.get("/api/v1/cluster/status")["own"]["wire_owner"] or {}).get("node")
    outcomes = []
    try:
        wait("every node names node 0 as the wire's owner", lambda: all(owner(n) == 0 for n in nodes), 120)
        for origin in (nodes[0], nodes[-1]):
            for node in nodes:
                node.frames()
            before = each(nodes, Node.cluster_stats)
            status, answer = origin.call("PUT", "/api/v1/cluster/channels/0/target-state", {"level": 50 + origin.index})
            time.sleep(2)
            row = {"origin": origin.index, "status": status, "answer": answer, **measured(nodes, before)}
            if status != 200 or sum(row["frames_per_wire"]) != 1:
                row["error"] = "expected one frame on the one wire"
            outcomes.append(row)
    finally:
        restored = [node.call("PATCH", "/api/v1/cluster", {"wire_same_as": None})[0] for node in nodes[1:]]
    if any(status != 200 for status in restored):
        raise RuntimeError("wire_same_as not restored: %s" % restored)
    report["all_on_one_wire"] = outcomes


def refusal(answer):
    status, body = answer
    return "%s %s" % (status, body.get("message") if isinstance(body, dict) else body)


def record_of(node, kind, number):
    status, answer = node.call("GET", "/api/v1/cluster/%s/%d" % (kind, number))
    return answer if status == 200 else None


class NotApplicable(Exception):
    pass


def needs_nodes(nodes, scenario):
    if len(nodes) < FEWEST_NODES:
        raise NotApplicable("%s needs at least %d nodes" % (scenario, FEWEST_NODES))


def delete_record(home, kind, number):
    held = record_of(home, kind, number)
    if held is not None:
        home.call("DELETE", "/api/v1/cluster/%s/%d" % (kind, number), {"revision": held["revision"]})


def everywhere(nodes, what, holds, deadline_s=SPREAD_DEADLINE_S):
    return round(wait(what, lambda: all(holds(node) for node in nodes), deadline_s), 2)


def scenario_records(nodes, report):
    home = nodes[6 % len(nodes)]
    number = home.index * NUMBERS_PER_NODE + RECORDS_OFFSET
    path = "/api/v1/cluster/channels/%d" % number
    named = lambda name: (lambda node: (record_of(node, "channels", number) or {}).get("name") == name)
    gone = lambda node: record_of(node, "channels", number) is None
    first = home.must("POST", "/api/v1/cluster/channels", {"number": number, "name": "first"})
    out = {"home": home.index, "number": number}
    try:
        out["known_everywhere_s"] = everywhere(nodes, "the new channel everywhere", named("first"))
        home.must("PATCH", path, {"name": "second", "revision": first["revision"]})
        out["renamed_everywhere_s"] = everywhere(nodes, "the rename everywhere", named("second"))
        out["stale_revision"] = refusal(home.call("PATCH", path, {"name": "late", "revision": first["revision"]}))
        if out["stale_revision"] != "409 %s" % STALE_REVISION:
            out["error"] = "a stale revision was not refused as one"
        delete_record(home, "channels", number)
        out["gone_everywhere_s"] = everywhere(nodes, "the deletion everywhere", gone)
        again = home.must("POST", "/api/v1/cluster/channels", {"number": number, "name": "third"})
        out["generations"] = [first["birth_mark"]["generation"], again["birth_mark"]["generation"]]
        if out["generations"][1] <= out["generations"][0]:
            out["error"] = "a number born again kept its generation"
        reborn = lambda node: (record_of(node, "channels", number) or {}).get("birth_mark") == again["birth_mark"]
        out["reborn_everywhere_s"] = everywhere(nodes, "the reborn channel everywhere", reborn)
    finally:
        delete_record(home, "channels", number)
    everywhere(nodes, "the reborn channel gone", gone)
    report["record_made_renamed_deleted_reborn"] = out


def block_numbers(node, home):
    listed = node.get("/api/v1/cluster/channels")["channels"]
    return sorted(row["number"] for row in listed if row["number"] // NUMBERS_PER_NODE == home)


def scenario_limits(nodes, report):
    home = nodes[-1]
    block = list(range(home.index * NUMBERS_PER_NODE, (home.index + 1) * NUMBERS_PER_NODE))
    made = [number for number in block if number not in block_numbers(home, home.index)]
    started = time.time()
    out = {"home": home.index, "created": len(made)}
    try:
        for number in made:
            home.must("POST", "/api/v1/cluster/channels", {"number": number, "name": "full %d" % number})
        out["seventeenth"] = refusal(home.call("POST", "/api/v1/cluster/channels", {"name": "one too many"}))
        if out["seventeenth"] != "409 %s" % BLOCK_FULL:
            out["error"] = "a seventeenth channel was not refused as a full block"
        out["block_known_everywhere_s"] = everywhere(nodes, "a full block everywhere", lambda node: block_numbers(node, home.index) == block, SLOW_SPREAD_DEADLINE_S)
        out["seconds"] = round(time.time() - started, 1)
    finally:
        for number in made:
            delete_record(home, "channels", number)
    out["block_emptied_everywhere_s"] = everywhere(nodes, "the emptied block everywhere", lambda node: not set(made) & set(block_numbers(node, home.index)), SLOW_SPREAD_DEADLINE_S)
    report["full_block_of_sixteen"] = out


def scenario_scenes(nodes, report):
    home = nodes[2 % len(nodes)]
    number = home.index * NUMBERS_PER_NODE + SCENE_OFFSET
    record = record_ref(home.must("POST", "/api/v1/cluster/scenes", {"number": number, "name": "evening"}))
    everywhere(nodes, "the scene everywhere", lambda node: record_of(node, "scenes", number) is not None)
    part = "/api/v1/cluster/scene-parts/0/%d" % LOCAL_SCENE
    for node in nodes:
        node.must("PUT", part, {"record": record, "send": True, "accept": True})
        node.frames()
    before = each(nodes, Node.cluster_stats)
    origin = nodes[-1]
    status, answer = origin.call("POST", "/api/v1/cluster/scenes/%d/recall" % number, {})
    recalled = set()

    def all_recalled():
        recalled.update(node.index for node in nodes if GO_TO_SCENE_4_FOR_ALL in node.frames())
        return len(recalled) == len(nodes)

    out = {"scene": number, "origin": origin.index, "recall": [status, answer]}
    try:
        out["recalled_everywhere_s"] = round(wait("the scene recalled on every wire", all_recalled, WIRE_DEADLINE_S, 0.1), 2)
    except RuntimeError as error:
        out["error"] = "%s; recalled on %s" % (error, sorted(recalled))
    out["counters"] = stats_delta(nodes, before)
    for node in nodes:
        node.call("DELETE", part)
    delete_record(home, "scenes", number)
    report["cluster_scene_recalled_on_every_node"] = out


def cached_lamp(node, owner, lamp):
    rows = node.get("/api/v1/cluster/nodes/%d/lamps" % owner)["lamps"]
    return next((row for row in rows if row["cluster_address"]["lamp"] == lamp), {})


def scenario_lamp_command(nodes, report):
    needs_nodes(nodes, "lamp-command")
    origin, owner = nodes[0], nodes[len(nodes) // 2]
    lamp, level = NEIGHBOUR_LAMP, NEIGHBOUR_LAMP_LEVEL
    path = "/api/v1/cluster/nodes/%d/lamps/%d/target-state" % (owner.index, lamp)
    setting = "/api/v1/adapters/0/virtual-lamps/%d" % lamp
    sent = origin.call("PUT", path, {"power": "on", "level": level})
    out = {"origin": origin.index, "owner": owner.index, "lamp": lamp, "command": list(sent)}
    out["executed_s"] = round(wait("the neighbour's lamp at its level", lambda: owner.levels().get(lamp) == level, WIRE_DEADLINE_S, 0.05), 2)
    if origin.levels().get(lamp) == level:
        out["error"] = "the sender's own lamp of that number moved"
    owner.must("PATCH", setting, {"cluster_lamp": False})
    try:
        out["withdrawal_seen_s"] = round(wait("the lamp no longer shared", lambda: cached_lamp(origin, owner.index, lamp).get("shared") is False, SPREAD_DEADLINE_S), 2)
        refused = origin.call("PUT", path, {"power": "on", "level": level + 1})
        out["command_to_a_lamp_not_shared"] = refusal(refused)
        time.sleep(1)
        if refusal(refused) != "409 %s" % LAMP_NOT_SHARED or owner.levels().get(lamp) != level:
            out["error"] = "a lamp that is not shared took a neighbour's command"
    finally:
        owner.must("PATCH", setting, {"cluster_lamp": True})
    out["shared_again_s"] = round(wait("the lamp shared again", lambda: cached_lamp(origin, owner.index, lamp).get("shared") is True, SPREAD_DEADLINE_S), 2)
    report["command_to_a_neighbours_lamp"] = out


def inventory(watcher, source):
    status, answer = watcher.call("GET", "/api/v1/cluster/nodes/%d/inputs" % source)
    return status == 200 and bool(answer.get("devices"))


def last_event(watcher, source):
    status, answer = watcher.call("GET", "/api/v1/cluster/nodes/%d/inputs" % source)
    devices = answer.get("devices", []) if status == 200 else []
    device = next((row for row in devices if row.get("short_address") == BUTTON_DEVICE), {})
    instance = next((row for row in device.get("instances", []) if row.get("instance_number") == BUTTON_INSTANCE), {})
    return (instance.get("runtime") or {}).get("last_event")


def scenario_inputs(nodes, report):
    needs_nodes(nodes, "inputs")
    source, watchers = nodes[3 % len(nodes)], [node for node in nodes if node.index != 3 % len(nodes)]
    scan = source.operation(source.must("POST", "/api/v1/adapters/0/input-devices/scan", {}))
    found = len(source.get("/api/v1/adapters/0/input-devices")["input_devices"])
    out = {"source": source.index, "scan": scan["status"], "input_devices": found}
    if not found:
        raise RuntimeError("node %d found no input device on its simulated wire" % source.index)
    out["inventory_everywhere_s"] = everywhere(watchers, "the input inventory on every neighbour", lambda node: inventory(node, source.index), RETURN_DEADLINE_S)
    for verb in ("press", "release"):
        frames = source.console("%s %d %d" % (verb, BUTTON_DEVICE, BUTTON_INSTANCE), PRESS_LINE).group(2)
        out["%s_frames" % verb] = int(frames)
        out["%s_everywhere_s" % verb] = everywhere(watchers, "the %s on every neighbour" % verb, lambda node: last_event(node, source.index) == verb, SPREAD_DEADLINE_S)
    report["button_of_one_node_seen_by_all"] = out


def scenario_foreign(nodes, report):
    needs_nodes(nodes, "foreign")
    source = nodes[5 % len(nodes)]
    others = [node for node in nodes if node is not source]
    parts = source.get("/api/v1/cluster/channel-parts")["channel_parts"]
    part = next((row for row in parts if row["record"]["number"] == 0 and row.get("group") is not None), None)
    if part is None:
        raise RuntimeError("node %d holds no part of channel 0: run one-group first" % source.index)
    level = FOREIGN_LEVEL
    address = GROUP_ADDRESS | part["group"] << 1
    frame = address << ADDRESS_SHIFT | level
    everyone = list(range(LAMPS))
    source.must("PATCH", "/api/v1/cluster", {"forward_foreign_master": True})
    try:
        for node in nodes:
            node.frames()
        before = each(nodes, Node.cluster_stats)
        heard = source.console("foreign %04X" % frame, FOREIGN_LINE).group(1)
        out = {"source": source.index, "group": part["group"], "frame": "%04X" % frame, "console": heard, "part_sends": part.get("send")}
        try:
            out["followed_s"] = round(wait("every other node at the foreign level", lambda: all(at_level(node, everyone, level) for node in others), WIRE_DEADLINE_S, 0.05), 2)
        except RuntimeError as error:
            out["error"] = str(error)
        time.sleep(1)
        again = [sent for sent in source.frames() if int(sent, 16) >> ADDRESS_SHIFT in (address, address | 1)]
        out["frames_to_the_group_on_the_source_wire"] = again
        if again:
            out["error"] = "the node that heard the foreign frame sent it to its own group again"
        out["counters"] = stats_delta(nodes, before)
        if not out["counters"].get("foreign_forwarded_total"):
            out["error"] = "no foreign frame was counted as forwarded"
    finally:
        source.must("PATCH", "/api/v1/cluster", {"forward_foreign_master": False})
    report["foreign_master_on_one_wire_drives_the_rest"] = out


def own_status(node):
    return node.get("/api/v1/cluster/status")["own"]


def scenario_number_contest(nodes, report):
    needs_nodes(nodes, "number-contest")
    holder = nodes[1]
    free = [node for node in nodes if node.index > holder.index and not block_numbers(node, node.index)]
    if not free:
        raise NotApplicable("every node after node %d holds records, so its number is pinned" % holder.index)
    mover = free[-1]
    mover.must("PATCH", "/api/v1/cluster", {"node_number": holder.index})
    out = {"later_board": mover.index, "board_with_the_number": holder.index}
    try:
        out["waiting_s"] = round(wait("the later board waiting for the number", lambda: own_status(mover)["state"] == "waiting", RETURN_DEADLINE_S), 2)
        yielding, keeping = own_status(mover), own_status(holder)
        out["later_board_status"] = {key: yielding.get(key) for key in ("state", "number_held_by", "yields_number", "block")}
        out["holder_status"] = {key: keeping.get(key) for key in ("state", "number_held_by", "yields_number", "block")}
        if not yielding.get("number_held_by") or keeping.get("state") != "running":
            out["error"] = "the board with the number did not keep it"
    finally:
        mover.must("PATCH", "/api/v1/cluster", {"node_number": mover.index})
    back = lambda: (own_status(mover)["state"], own_status(mover)["node_number"]) == ("running", mover.index)
    out["running_under_its_own_number_s"] = round(wait("the later board running under its own number", back, RETURN_DEADLINE_S), 2)
    out["settled_again_s"] = everywhere(nodes, "every node settled and hearing the rest", lambda node: settled(node, len(nodes) - 1), SETTLE_DEADLINE_S)
    report["two_boards_on_one_number"] = out


def segment(args, *words):
    subprocess.run([args.segment_script, *(str(word) for word in words)], check=True)


def unheard(node):
    return sum(1 for row in node.get("/api/v1/cluster/status")["nodes"] if not row.get("heard"))


def scenario_loss(nodes, report, args):
    home = nodes[1 % len(nodes)]
    number = home.index * NUMBERS_PER_NODE + LOSSY_OFFSET
    everyone = list(range(LAMPS))
    before = each(nodes, Node.cluster_stats)
    out = {"loss_percent": LOSS_PERCENT, "delay_ms": LOSS_DELAY_MS}
    try:
        segment(args, "impair", len(nodes), LOSS_PERCENT, LOSS_DELAY_MS)
        home.must("POST", "/api/v1/cluster/channels", {"number": number, "name": "lossy"})
        out["record_known_everywhere_s"] = everywhere(nodes, "a channel made under loss everywhere", lambda node: record_of(node, "channels", number) is not None, SLOW_SPREAD_DEADLINE_S)
        time.sleep(LOSS_WINDOW_S)
        out["neighbours_unheard_per_node"] = each(nodes, unheard)
        nodes[2 % len(nodes)].call("PUT", "/api/v1/cluster/channels/0/target-state", {"level": LOSS_LEVEL})
        time.sleep(LOSS_COMMAND_WINDOW_S)
        out["nodes_that_followed_a_command_under_loss"] = sum(1 for node in nodes if at_level(node, everyone, LOSS_LEVEL))
    finally:
        try:
            segment(args, "clear", len(nodes))
        finally:
            delete_record(home, "channels", number)
    out["heard_again_s"] = everywhere(nodes, "every node settled and hearing the rest", lambda node: settled(node, len(nodes) - 1), SETTLE_DEADLINE_S)
    out["counters"] = stats_delta(nodes, before)
    if not out["counters"].get("sequence_gaps_total"):
        out["error"] = "no sequence gap was counted: the loss reached no frame"
    out["command_after_loss"] = command(nodes, nodes[2 % len(nodes)], 0, {"level": AFTER_LOSS_LEVEL}, lambda levels: all(levels.get(short) == AFTER_LOSS_LEVEL for short in everyone))
    report["a_fifth_of_the_frames_lost"] = out


def scenario_partition(nodes, report, args):
    needs_nodes(nodes, "partition")
    cut, watcher = nodes[2 % len(nodes)], nodes[0]
    rest = [node for node in nodes if node is not cut]
    everyone = list(range(LAMPS))
    row = lambda: next((r for r in watcher.get("/api/v1/cluster/status")["nodes"] if r["node"] == cut.index), None)
    out = {"node": cut.index}
    segment(args, "cut", cut.index)
    try:
        out["seen_silent_s"] = round(wait("node %d seen silent" % cut.index, lambda: not (row() or {}).get("heard"), SILENCE_DEADLINE_S), 2)
        out["command_while_cut"] = command(rest, watcher, 0, {"level": CUT_LEVEL}, lambda levels: all(levels.get(short) == CUT_LEVEL for short in everyone))
        if at_level(cut, everyone, CUT_LEVEL):
            out["error"] = "a node cut from the segment followed the command"
        out["forget"] = watcher.call("DELETE", "/api/v1/cluster/nodes/%d" % cut.index)[0]
        if out["forget"] != 204 or row() is not None:
            out["error"] = "a silent node was not forgotten"
    finally:
        segment(args, "mend", cut.index)
    out["heard_again_s"] = round(wait("node %d heard again" % cut.index, lambda: bool((row() or {}).get("heard")), RETURN_DEADLINE_S), 2)
    everywhere(nodes, "every node settled and hearing the rest", lambda node: settled(node, len(nodes) - 1), SETTLE_DEADLINE_S)
    out["command_after_return"] = command(nodes, watcher, 0, {"level": AFTER_CUT_LEVEL}, lambda levels: all(levels.get(short) == AFTER_CUT_LEVEL for short in everyone))
    report["node_cut_from_the_segment_and_back"] = out


def leads(node):
    status, answer = node.call("GET", "/api/v1/redundancy")
    return status == 200 and answer["active"]


def peer_on_the_wire(node, state):
    node.console("controller %d %s" % (PEER_ON_THE_WIRE, state), CONTROLLER_LINE)


def manifest(node):
    status, rows = node.call("GET", "/api/v1/config/slices")
    return {row["name"]: (row["bytes"], row["crc32"]) for row in rows} if status == 200 else None


def in_step(leader, follower):
    held, copied = manifest(leader), manifest(follower)
    if held is None or copied is None:
        return False
    return all(copied.get(name) == row for name, row in held.items() if row[0] is not None)


def poller_interval(node):
    return node.get("/api/v1/settings/poller")["interval_ms"]


def names_a_split_pair(node):
    return node.get("/api/v1/cluster/status")["own"]["split_pair"]


def speaks(watcher, number, board):
    listed = watcher.get("/api/v1/cluster/status")["nodes"]
    return any(row["heard"] and (row["node"], row["board"]) == (number, own_status(board)["board"]) for row in listed)


def pair_up(primary, standby, out):
    peer_on_the_wire(standby, "on")
    for node, role, peer in ((primary, "primary", standby), (standby, "standby", primary)):
        node.must("PATCH", "/api/v1/settings/redundancy", {"enabled": True, "role": role, "peer_url": peer.base, "boot_listen_ms": 0})
    out["passive_s"] = round(wait("the standby passive", lambda: not leads(standby), ROLE_DEADLINE_S), 2)
    out["copied_s"] = round(wait("the standby holding the primary's slices", lambda: in_step(primary, standby), COPY_DEADLINE_S), 2)


def restart(args, node, verb):
    words = [args.binary, args.run_dir] if verb == "start-one" else [args.run_dir]
    subprocess.run([args.nodes_script, verb, *words, str(node.index)], check=True)


def start_again(args, node):
    restart(args, node, "start-one")
    wait("node %d answers again" % node.index, lambda: node.call("GET", "/api/v1/health")[0] == 200, RETURN_DEADLINE_S)


def changed_apart(args, primary, standby, on_the_standby, on_the_primary):
    before = standby.get("/api/v1/redundancy")["replication"]["conflicts"]
    restart(args, primary, "stop-one")
    peer_on_the_wire(standby, "off")
    wait("the standby leading", lambda: leads(standby), ROLE_DEADLINE_S)
    if on_the_standby is not None:
        saved = manifest(standby)
        standby.must("PATCH", "/api/v1/settings/poller", {"interval_ms": on_the_standby})
        wait("the change on the standby's flash", lambda: manifest(standby) not in (None, saved), COPY_DEADLINE_S)
    restart(args, standby, "stop-one")
    start_again(args, primary)
    primary.must("PATCH", "/api/v1/settings/poller", {"interval_ms": on_the_primary})
    start_again(args, standby)
    out = {"came_back_leading": leads(standby), "conflicts_before": before}
    peer_on_the_wire(standby, "on")
    wait("the standby passive", lambda: not leads(standby), ROLE_DEADLINE_S)
    wait("the primary's change on the standby", lambda: poller_interval(standby) == on_the_primary, COPY_DEADLINE_S)
    wait("the pair in step", lambda: in_step(primary, standby), COPY_DEADLINE_S)
    exchange = standby.get("/api/v1/redundancy")["replication"]
    out.update({key: exchange[key] for key in ("conflicts", "conflict_slices", "pending")})
    named = "poller_settings" in exchange["conflict_slices"]
    if poller_interval(primary) != on_the_primary:
        out["error"] = "the primary's newer change was overwritten"
    elif named != (on_the_standby is not None) or exchange["pending"]:
        out["error"] = "a change both made must be named, and one only the primary made must not"
    return out


def scenario_pair(nodes, report, args):
    needs_nodes(nodes, "pair")
    primary, standby, rest = nodes[0], nodes[-1], nodes[1:-1]
    lit = [node for node in rest if node.index != len(nodes) // 2]
    everyone = list(range(LAMPS))
    at = lambda level: (lambda levels: all(levels.get(short) == level for short in everyone))
    out = {"primary": primary.index, "standby": standby.index}
    report["a_pair_in_the_cluster"] = out
    pair_up(primary, standby, out)

    changed = poller_interval(primary) + 1
    primary.must("PATCH", "/api/v1/settings/poller", {"interval_ms": changed})
    out["change_on_the_standby_s"] = round(wait("the change on the standby", lambda: poller_interval(standby) == changed, COPY_DEADLINE_S), 2)
    status, answer = standby.call("PATCH", "/api/v1/settings/poller", {"interval_ms": changed + 1})
    out["write_on_the_standby"] = "%s %s" % (status, answer.get("error"))
    if out["write_on_the_standby"] != "409 %s" % STANDBY_REFUSAL:
        out["error"] = "a passive controller took a write its peer overwrites"
    out["command_before"] = command([primary, *lit], rest[0], 0, {"level": PAIR_LEVEL}, at(PAIR_LEVEL))
    if at_level(standby, everyone, PAIR_LEVEL):
        out["error"] = "the passive controller executed a cluster command"

    segment(args, "cut", standby.index)
    time.sleep(LOSS_WINDOW_S)
    segment(args, "mend", standby.index)
    if leads(standby) or not leads(primary):
        out["error"] = "a cut network moved the role"

    out["hears_after_the_cut_s"] = round(wait("the standby hearing every neighbour", lambda: unheard(standby) == 0, RETURN_DEADLINE_S), 2)
    wait("the pair in step again", lambda: in_step(primary, standby), COPY_DEADLINE_S)
    restart(args, primary, "stop-one")
    peer_on_the_wire(standby, "off")
    out["takeover_s"] = round(wait("the standby leading", lambda: leads(standby), ROLE_DEADLINE_S), 2)
    out["running_after_takeover_s"] = round(wait("the standby running as the node", lambda: own_status(standby)["state"] == "running", RETURN_DEADLINE_S), 2)
    if own_status(standby)["node_number"] != primary.index:
        out["error"] = "the standby took over under another node number"
    out["heard_after_takeover_s"] = round(wait("the node heard from the standby", lambda: speaks(rest[0], primary.index, standby), RETURN_DEADLINE_S), 2)
    out["command_from_the_standby"] = command([standby, *lit], standby, 0, {"level": STANDBY_LEVEL}, at(STANDBY_LEVEL))
    out["owns_the_wire_s"] = round(wait("the standby owning the wire", lambda: (own_status(standby)["wire_owner"] or {}).get("this_node"), RETURN_DEADLINE_S), 2)
    out["command_to_the_standby"] = command([standby, *lit], rest[0], 0, {"level": STANDBY_LEVEL + 1}, at(STANDBY_LEVEL + 1))

    changed += 10
    standby.must("PATCH", "/api/v1/settings/poller", {"interval_ms": changed})
    restart(args, primary, "start-one")
    wait("the primary answers again", lambda: primary.call("GET", "/api/v1/health")[0] == 200, RETURN_DEADLINE_S)
    out["both_led"] = leads(standby) and leads(primary)
    out["split_named_s"] = round(wait("two leaders named as a split pair", lambda: names_a_split_pair(standby), RETURN_DEADLINE_S), 2)
    peer_on_the_wire(standby, "on")
    out["given_back_s"] = round(wait("the standby passive again", lambda: not leads(standby), ROLE_DEADLINE_S), 2)
    out["change_back_on_the_primary_s"] = round(wait("the standby's change on the primary", lambda: poller_interval(primary) == changed, COPY_DEADLINE_S), 2)
    out["in_step_again_s"] = round(wait("the pair in step", lambda: in_step(primary, standby), COPY_DEADLINE_S), 2)
    out["whole_again_s"] = round(wait("no split pair", lambda: not names_a_split_pair(primary), RETURN_DEADLINE_S), 2)
    out["only_the_primary_changed"] = changed_apart(args, primary, standby, None, changed + 1)
    out["both_changed"] = changed_apart(args, primary, standby, changed + 2, changed + 3)


def scenario_counters(nodes, report):
    stats = each(nodes, Node.cluster_stats)
    loud = {node.index: {key: held[key] for key in ALWAYS_ZERO if held.get(key)} for node, held in zip(nodes, stats)}
    loud = {index: moved for index, moved in loud.items() if moved}
    report["counters_that_stay_zero"] = {"checked": list(ALWAYS_ZERO), "moved": loud}
    if loud:
        report["counters_that_stay_zero"]["error"] = "a counter that has no cause here moved"


def errors_in(value, path=""):
    if isinstance(value, dict):
        found = [path + "/error: %s" % value["error"]] if "error" in value else []
        return found + [hit for key, inner in value.items() if key != "errors" for hit in errors_in(inner, "%s/%s" % (path, key))]
    if isinstance(value, list):
        return [hit for index, inner in enumerate(value) if not isinstance(inner, str) for hit in errors_in(inner, "%s/%d" % (path, index))]
    return []


SCENARIOS = {
    "one-group": scenario_one_group,
    "dozens": scenario_dozens,
    "caches": scenario_caches,
    "relay": scenario_relay,
    "rules": scenario_rules,
    "shared-wire": scenario_shared_wire,
    "records": scenario_records,
    "limits": scenario_limits,
    "scenes": scenario_scenes,
    "lamp-command": scenario_lamp_command,
    "inputs": scenario_inputs,
    "foreign": scenario_foreign,
    "number-contest": scenario_number_contest,
}

ON_THE_SEGMENT = {
    "loss": scenario_loss,
    "partition": scenario_partition,
    "silent": scenario_silent,
    "pair": scenario_pair,
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--nodes", type=int, default=8)
    parser.add_argument("--subnet", default="10.77.0")
    parser.add_argument("--run-dir", required=True)
    parser.add_argument("--binary", default="")
    parser.add_argument("--nodes-script", default=str(pathlib.Path(__file__).with_name("nodes.sh")))
    parser.add_argument("--segment-script", default=str(pathlib.Path(__file__).with_name("segment.sh")))
    parser.add_argument("--report", default="report.json")
    parser.add_argument("scenarios", nargs="*", default=["prepare", "join", *SCENARIOS, *(name for name in ON_THE_SEGMENT if name != "pair"), "counters", "pair"])
    args = parser.parse_args()
    nodes = [Node(index, args.subnet, args.run_dir) for index in range(args.nodes)]
    report = {"nodes": args.nodes}
    failed = False
    seen = set()
    for name in args.scenarios:
        started = time.time()
        try:
            if name == "prepare":
                prepare(nodes, report)
            elif name == "join":
                join(nodes, report)
            elif name == "counters":
                scenario_counters(nodes, report)
            elif name in ON_THE_SEGMENT:
                ON_THE_SEGMENT[name](nodes, report, args)
            else:
                SCENARIOS[name](nodes, report)
            found = [hit for hit in errors_in(report) if hit not in seen] + [key for key in report.get("errors", {}) if key not in seen]
            seen.update(found)
            if found:
                raise RuntimeError("; ".join(found))
            print("%-12s ok   %.1fs" % (name, time.time() - started), flush=True)
        except NotApplicable as reason:
            report.setdefault("not_applicable", {})[name] = str(reason)
            print("%-12s n/a  %s" % (name, reason), flush=True)
        except Exception as error:
            failed = True
            report.setdefault("errors", {})[name] = repr(error)
            seen.update(errors_in(report), report["errors"])
            print("%-12s FAIL %.1fs %r" % (name, time.time() - started, error), flush=True)
        pathlib.Path(args.report).write_text(json.dumps(report, indent=1, ensure_ascii=False))
    counters = each(nodes, lambda node: node.call("GET", "/api/v1/stats"))
    report["final_counters"] = {node.index: {k: v for k, v in (answer or {}).get("cluster", {}).items() if v} if status == 200 else "no answer"
                                for node, (status, answer) in zip(nodes, counters)}
    pathlib.Path(args.report).write_text(json.dumps(report, indent=1, ensure_ascii=False))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
