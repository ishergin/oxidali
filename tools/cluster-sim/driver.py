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
OPERATION_DEADLINE_S = 300
WIRE_DEADLINE_S = 20
CLUSTER_NAME = "sim"
FRAMES_LINE = re.compile(r"^  frames (\d+)\.\.(\d+): (.*)")
LEVELS_LINE = re.compile(r"^  levels (.*)")
STEADY_WINDOW_S = 30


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

    def operation(self, answer):
        operation_id = answer["operation_id"]
        deadline = time.time() + OPERATION_DEADLINE_S
        while time.time() < deadline:
            view = self.get("/api/v1/operations/" + operation_id)
            if view.get("status") in ("succeeded", "failed", "partially_failed"):
                return view
            time.sleep(0.2)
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
    outcome["frames_per_wire"] = [len(n.frames()) for n in nodes]
    outcome["counters"] = stats_delta(nodes, before)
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
    outcome["frames_per_wire"] = [len(n.frames()) for n in nodes]
    outcome["counters"] = stats_delta(nodes, before)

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
    slider["frames_per_wire"] = [len(n.frames()) for n in nodes]
    slider["counters"] = stats_delta(nodes, before)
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
    outcome["frames_per_wire"] = [len(n.frames()) for n in nodes]
    outcome["counters"] = stats_delta(nodes, before)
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
    outcome["frames_per_wire"] = [len(n.frames()) for n in nodes]
    outcome["counters"] = stats_delta(nodes, before)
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
            frames = [len(n.frames()) for n in nodes]
            row = {"origin": origin.index, "status": status, "answer": answer, "frames_per_wire": frames, "counters": stats_delta(nodes, before)}
            if status != 200 or sum(frames) != 1:
                row["error"] = "expected one frame on the one wire"
            outcomes.append(row)
    finally:
        restored = [node.call("PATCH", "/api/v1/cluster", {"wire_same_as": None})[0] for node in nodes[1:]]
    if any(status != 200 for status in restored):
        raise RuntimeError("wire_same_as not restored: %s" % restored)
    report["all_on_one_wire"] = outcomes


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
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--nodes", type=int, default=8)
    parser.add_argument("--subnet", default="10.77.0")
    parser.add_argument("--run-dir", required=True)
    parser.add_argument("--binary", default="")
    parser.add_argument("--nodes-script", default=str(pathlib.Path(__file__).with_name("nodes.sh")))
    parser.add_argument("--report", default="report.json")
    parser.add_argument("scenarios", nargs="*", default=["prepare", "join", *SCENARIOS, "silent"])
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
            elif name == "silent":
                scenario_silent(nodes, report, args)
            else:
                SCENARIOS[name](nodes, report)
            found = [hit for hit in errors_in(report) if hit not in seen] + [key for key in report.get("errors", {}) if key not in seen]
            seen.update(found)
            if found:
                raise RuntimeError("; ".join(found))
            print("%-12s ok   %.1fs" % (name, time.time() - started), flush=True)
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
