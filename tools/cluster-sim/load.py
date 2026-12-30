#!/usr/bin/env python3
import argparse
import collections
import concurrent.futures
import contextlib
import json
import multiprocessing
import pathlib
import random
import re
import subprocess
import sys
import threading
import time

from automation import AUTOMATION
from driver import BUTTON_DEVICE, BUTTON_INSTANCE, LAMPS, Node, compose, each, join, prepare, stats_delta
from measure import (FIRST_LEVEL, HOUSE, HTTP_TIMEOUT_S, LEVELS, LOST_AFTER_US, PAGE_READS, SLOWEST, Caller, channel_path, group_level, judged,
                     line_shares, line_time, now_us, one_by_one, pid_of, polling, press, put, spread, statuses, trace, ws_connect, zone_of)
from processor import load_processor

ZONE_LAMPS = 8
LAMPS_IN_A_ROOM = 2
KEY_GESTURE = "press"
KEY_LEVEL = 99
WIDEST_LAMP_FRAME = 0xFFFF
PRESSES = 40
PRESS_SEEN_WITHIN_US = 500_000
SEED = 20
SINGLES, KINDS, UNDER_LOAD, UNDER_LOSS, AFTER_STORM = 120, 24, 60, 80, 24
ROUNDS = 100
ROUND_US = 450_000
SECOND_HAND_WITHIN_MS = 60
DELAY_BUCKET_MS = 10
DRAG_S, PAGE_S, STORM_S, ECHO_S = 6, 8, 8, 5
STEP_S = 0.04
STEPS = 24
HANDS_IN_THE_STORM = 6
STORM_LEVELS = (20, 200)
AFTER_STORM_LEVEL = 222


def load_single(nodes, report, args):
    report["single_command"] = judged(nodes, *one_by_one(nodes, HOUSE, SINGLES, 0.35))


def bind_key(node, action):
    answer = node.must("PUT", "/api/v1/adapters/0/input-devices/%d/keys/%d/%s" % (BUTTON_DEVICE, BUTTON_INSTANCE, KEY_GESTURE), {"action": action})
    if "operation_id" in answer and node.operation(answer)["status"] != "succeeded":
        raise RuntimeError("the key took no action")


def light_after(frames, pressed_us):
    lit = (at for frame, at in frames if pressed_us <= at < pressed_us + PRESS_SEEN_WITHIN_US and frame <= WIDEST_LAMP_FRAME and frame & 0xFF == KEY_LEVEL and not frame & 0x100)
    at_us = next(lit, None)
    return None if at_us is None else (at_us - pressed_us) / 1000


def press_and_see(nodes, target):
    bind_key(nodes[0], {"kind": "on", "targets": [target], "level": KEY_LEVEL})
    each(nodes, trace)
    pressed = [press(nodes[0], BUTTON_INSTANCE, random.uniform(0.3, 0.5)) for _ in range(PRESSES)]
    traces = each(nodes, trace)
    lines = traces if target["scope"] == "cluster_channel" else traces[:1]
    took = [light_after(frames, at_us) for at_us in pressed for frames in lines]
    arrived = [ms for ms in took if ms is not None]
    return {"presses": len(pressed), "event_to_light_ms": spread(arrived), "deliveries_missing": len(took) - len(arrived), "deliveries_expected": len(took)}


@contextlib.contextmanager
def events_kept(node):
    node.must("PATCH", "/api/v1/cluster", {"share_input_events": False})
    try:
        yield
    finally:
        node.must("PATCH", "/api/v1/cluster", {"share_input_events": True})


def load_button(nodes, report, args):
    lamp, house = {"scope": "virtual_lamp", "adapter_id": 0, "id": 1}, {"scope": "cluster_channel", "id": HOUSE}
    out = {"its_own_lamp": press_and_see(nodes, lamp), "every_lamp_of_the_house": press_and_see(nodes, house)}
    with events_kept(nodes[0]):
        out["every_lamp_of_the_house_events_not_shared"] = press_and_see(nodes, house)
    report["a_wall_button"] = out


def unit_time(nodes, sent, traces):
    first, last, frames = [], [], []
    for index, command in enumerate(sent):
        until = sent[index + 1]["sent"] if index + 1 < len(sent) else command["sent"] + LOST_AFTER_US
        for node in nodes:
            unit = [(frame, at) for frame, at in traces[node.index] if command["sent"] <= at < until and frame <= WIDEST_LAMP_FRAME]
            if unit:
                first.append((unit[0][1] - command["sent"]) / 1000)
                last.append((unit[-1][1] - command["sent"]) / 1000)
                frames.append(len(unit))
    return {"first_frame_ms": spread(first), "last_frame_ms": spread(last), "frames": spread(frames),
            "lines_without_a_frame": len(sent) * len(nodes) - len(frames), "statuses": statuses(sent)}


def load_kinds(nodes, report, args):
    kinds = {
        "level": lambda level: {"level": level},
        "temperature": lambda level: {"color_mode": "cct", "color_temperature_kelvin": 2700 + level * 10},
        "level_and_temperature": lambda level: {"level": level, "color_mode": "cct", "color_temperature_kelvin": 2700 + level * 10},
        "colour": lambda level: {"color_mode": "rgb", "rgb": {"r": level, "g": 254 - level, "b": 30}},
    }
    out = {}
    for name, body_of in kinds.items():
        sent, traces = one_by_one(nodes, HOUSE, KINDS, 0.8, body_of)
        out[name] = unit_time(nodes, sent, traces)
        out[name]["example_frames"] = " ".join("%04X" % frame for frame, at in traces[0] if at >= sent[-1]["sent"])
    report["kinds_of_command"] = out


class Ground:
    def __init__(self, stop):
        self.stop = stop
        self.counts = collections.Counter()
        self.took = []


def read_apart(node, workers, stop, out):
    node.leave_connections()
    ground = Ground(stop)
    threads = [threading.Thread(target=work, args=(node, ground), daemon=True) for work in workers]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    out.put((dict(ground.counts), ground.took))


class Background:
    def __init__(self, nodes, workers):
        apart = multiprocessing.get_context("fork")
        self.stop, self.out = apart.Event(), apart.Queue()
        self.counts, self.took = collections.Counter(), []
        self.crowds = [apart.Process(target=read_apart, args=(node, workers, self.stop, self.out), daemon=True) for node in nodes if workers]

    def __enter__(self):
        for crowd in self.crowds:
            crowd.start()
        time.sleep(1)
        self.since = now_us()
        return self

    def __exit__(self, *exc):
        until = now_us()
        self.stop.set()
        for _ in self.crowds:
            counts, took = self.out.get(timeout=2 * HTTP_TIMEOUT_S)
            self.counts.update(counts)
            self.took += [ms for at, ms in took if self.since <= at < until]
        for crowd in self.crowds:
            crowd.join(HTTP_TIMEOUT_S)


def page_reader(period_s):
    def work(node, ground):
        while not ground.stop.is_set():
            for path in PAGE_READS:
                started = now_us()
                status, _ = node.call("GET", path, timeout=HTTP_TIMEOUT_S)
                ground.took.append((started, (now_us() - started) / 1000))
                ground.counts["GET %d" % status] += 1
                if ground.stop.wait(period_s):
                    return
    return work


def ws_reader(node, ground):
    try:
        client = ws_connect(node)
        ground.counts["ws_opened"] += 1
        while not ground.stop.is_set():
            with contextlib.suppress(TimeoutError):
                client.recv(timeout=0.5)
                ground.counts["ws_frames"] += 1
        client.close()
    except Exception as error:
        ground.counts["ws_" + type(error).__name__] += 1


def load_background(nodes, report, args):
    out = {}
    pages = [page_reader(0.2)] * 4 + [ws_reader] * 4
    grounds = {"quiet": (False, []), "poller": (True, []), "pages": (False, pages), "everything": (True, pages)}
    for name, (polled, workers) in grounds.items():
        with polling(nodes) if polled else contextlib.nullcontext(), Background(nodes, workers) as ground:
            sent, traces = one_by_one(nodes, HOUSE, UNDER_LOAD, 0.3)
        out[name] = judged(nodes, sent, traces)
        out[name]["frames_per_s_on_lines"] = line_shares(nodes, traces, sent[0]["sent"], sent[-1]["sent"])
        if workers:
            out[name].update({"page_answers": dict(ground.counts), "page_ms": spread(ground.took)})
    report["under_background_work"] = out


def first_level(hand):
    return 30 + hand * (STEPS + 1)


def slider(origin, number, base, period_s, stop_at):
    def work():
        sent, step = [], 0
        while time.time() < stop_at:
            started = time.time()
            sent.append(put(origin, channel_path(number), {"level": base + step % STEPS}))
            step += 1
            time.sleep(max(0, period_s - (time.time() - started)))
        sent.append(put(origin, channel_path(number), {"level": base + STEPS}))
        return sent
    return work


def steps_on_the_lines(sent, traces):
    last_ms, steps, gaps, lost = [], [], [], 0
    for hand, rows in enumerate(sent):
        base, final = first_level(hand), rows[-1]
        for frames in traces:
            mine = [at for frame, at in frames if group_level(frame) is not None and base <= group_level(frame) <= base + STEPS]
            end = next((at for frame, at in frames if group_level(frame) == base + STEPS and at >= final["sent"]), None)
            lost += end is None
            last_ms += [] if end is None else [(end - final["sent"]) / 1000]
            steps.append(len(mine) / DRAG_S)
            gaps += [(after - before) / 1000 for before, after in zip(mine, mine[1:])]
    return {"steps_per_s_on_each_line": spread(steps), "gap_between_steps_ms": spread(gaps),
            "last_position_on_the_line_ms": spread(last_ms), "last_position_never_came": lost}


def load_sliders(nodes, report, args):
    out = {}
    for hands in (1, 2, 4, 8):
        each(nodes, trace)
        stats = each(nodes, Node.cluster_stats)
        for node in nodes:
            node.open(1)
        stop_at = time.time() + DRAG_S
        jobs = [slider(nodes[hand % len(nodes)], zone_of(nodes[hand % len(nodes)]), first_level(hand), STEP_S, stop_at) for hand in range(min(hands, len(nodes)))]
        with concurrent.futures.ThreadPoolExecutor(len(jobs)) as pool:
            sent = [job.result() for job in [pool.submit(job) for job in jobs]]
        time.sleep(4)
        traces = each(nodes, trace)
        rows = [row for each_rows in sent for row in each_rows]
        out["%d" % hands] = {
            "requests_per_s": round(len(rows) / DRAG_S, 1), "statuses": statuses(rows),
            "http_ms": spread([(row["answered"] - row["sent"]) / 1000 for row in rows]), **steps_on_the_lines(sent, traces),
            "frames_per_s_on_lines": line_shares(nodes, traces, rows[0]["sent"], int(stop_at * 1e6)), "counters": stats_delta(nodes, stats)}
    report["sliders_at_once"] = out


def drag(node, path, stop_at):
    sent = []
    while time.time() < stop_at:
        sent.append(put(node, path, {"level": FIRST_LEVEL + len(sent) % LEVELS}))
    return sent


def load_page(nodes, report, args):
    node, own = nodes[0], "/api/v1/adapters/0/virtual-lamps/%d/target-state"
    paths = {"nobody_drags": [], "a_channel_is_dragged": [channel_path(zone_of(node))], "a_lamp_is_dragged": [own % 1],
             "two_channels_are_dragged": [channel_path(zone_of(node)), channel_path(zone_of(nodes[1]))]}
    out = {}
    node.open(2)
    for name, dragged in paths.items():
        with Background([node], [page_reader(0.1)]) as ground:
            stop_at = time.time() + PAGE_S
            with concurrent.futures.ThreadPoolExecutor(2) as pool:
                sent = [row for rows in pool.map(lambda path: drag(node, path, stop_at), dragged) for row in rows]
            time.sleep(max(0, stop_at - time.time()))
        out[name] = {"page_request_ms": spread(ground.took), "page_answers": dict(ground.counts), "steps_per_s": round(len(sent) / PAGE_S, 1),
                     "step_statuses": statuses(sent), "step_ms": spread([(row["answered"] - row["sent"]) / 1000 for row in sent])}
    report["a_page_beside_a_hand"] = out


def ws_echo(client, seconds):
    frames, octets, until = collections.Counter(), collections.Counter(), time.time() + seconds
    while time.time() < until:
        try:
            _, payload = client.recv(timeout=0.2)
        except TimeoutError:
            continue
        said = json.loads(payload)
        kind = "%s %s" % (said.get("channel") or said.get("op"), said.get("type") or said.get("event") or "")
        frames[kind] += 1
        octets[kind] += len(payload)
    return {"frames": sum(frames.values()), "bytes": sum(octets.values()), "by_kind": {kind: [count, octets[kind]] for kind, count in frames.most_common()}}


def load_echo(nodes, report, args):
    client, out = ws_connect(nodes[0]), {}
    ws_echo(client, ECHO_S)
    out["nothing_happens"] = ws_echo(client, ECHO_S)
    for name, number in (("every_lamp_changes", HOUSE), ("eight_lamps_change", zone_of(nodes[0]))):
        said = statuses([put(nodes[0], channel_path(number), {"level": 77})])
        out[name] = dict(ws_echo(client, ECHO_S), statuses=said)
    client.close()
    report["one_command_to_an_open_page"] = out


def lamp_wave(nodes, path_of, owners_of, level, connections):
    each(nodes, trace)
    each(list(owners_of), lambda origin: origin.open(connections))
    jobs = {origin: [path_of(owner, lamp) for owner in owners for lamp in range(LAMPS)] for origin, owners in owners_of.items()}
    pools = {origin: concurrent.futures.ThreadPoolExecutor(connections) for origin in jobs}
    started = now_us()
    waves = [pools[origin].map(lambda path, origin=origin: put(origin, path, {"level": level}), paths) for origin, paths in jobs.items()]
    rows = [row for wave in waves for row in wave]
    answered = now_us()
    time.sleep(5)
    traces = each(nodes, trace)
    lines = {}
    for owner in (owner for owners in owners_of.values() for owner in owners):
        hits = [(frame >> 9, at) for frame, at in traces[owner.index] if frame < 0x8000 and not frame & 0x100 and frame & 0xFF == level]
        lines[owner.index] = {"lamps_reached": len({lamp for lamp, _ in hits}), "first_ms": round((hits[0][1] - started) / 1000, 1) if hits else None,
                              "last_ms": round((hits[-1][1] - started) / 1000, 1) if hits else None}
    return {"requests": len(rows), "all_answered_ms": round((answered - started) / 1000, 1),
            "statuses": statuses(rows),
            "http_ms": spread([(row["answered"] - row["sent"]) / 1000 for row in rows]), "lines": lines}


def load_lamps(nodes, report, args):
    own = lambda owner, lamp: "/api/v1/adapters/0/virtual-lamps/%d/target-state" % lamp
    across = lambda owner, lamp: "/api/v1/cluster/nodes/%d/lamps/%d/target-state" % (owner.index, lamp)
    out = {}
    for connections in (1, 8, 32):
        out["each_node_its_own_64_over_%d_connections" % connections] = lamp_wave(nodes, own, {node: [node] for node in nodes}, 100 + connections, connections)
    out["one_node_the_64_of_one_neighbour"] = lamp_wave(nodes, across, {nodes[0]: [nodes[1]]}, 150, 8)
    out["one_node_every_neighbours_64"] = lamp_wave(nodes, across, {nodes[0]: nodes[1:]}, 151, 8)
    report["every_lamp_by_itself"] = out


def two_hands(nodes, pool, index):
    first, second = random.sample(nodes, 2)
    low, high = FIRST_LEVEL + index, FIRST_LEVEL + LEVELS // 2 + index
    one = pool.submit(put, first, channel_path(HOUSE), {"level": low})
    time.sleep(random.uniform(0, SECOND_HAND_WITHIN_MS / 1000))
    two = put(second, channel_path(HOUSE), {"level": high})
    rows = [one.result(), two]
    time.sleep(ROUND_US / 1e6)
    return rows


def ended_at(rows, traces):
    started, levels = rows[0]["sent"], [row["level"] for row in rows]
    ends = [[group_level(frame) for frame, at in frames if started <= at < started + ROUND_US and group_level(frame) in levels] for frames in traces]
    return [mine[-1] if mine else None for mine in ends]


def outcome_of(rows, ends):
    if any(row["status"] != 200 for row in rows):
        return "a_hand_was_refused"
    if None in ends:
        return "a_line_got_nothing"
    return "together" if len(set(ends)) == 1 else "apart"


def load_contest(nodes, report, args):
    each(nodes, trace)
    for node in nodes:
        node.open(1)
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        rounds = [two_hands(nodes, pool, index) for index in range(ROUNDS)]
    traces = each(nodes, trace)
    outcomes, examples = collections.defaultdict(collections.Counter), []
    for rows in rounds:
        delay_ms, ends = (rows[1]["sent"] - rows[0]["sent"]) / 1000, ended_at(rows, traces)
        outcome = outcome_of(rows, ends)
        bucket = int(delay_ms // DELAY_BUCKET_MS) * DELAY_BUCKET_MS
        outcomes["%d-%d ms" % (bucket, bucket + DELAY_BUCKET_MS)][outcome] += 1
        if outcome != "together":
            examples.append({"delay_ms": round(delay_ms, 1), "rows": rows, "ended_at": ends})
    report["two_hands_on_one_channel"] = {"rounds": len(rounds), "outcomes": dict(sum(outcomes.values(), collections.Counter())),
                                          "by_delay": {bucket: dict(outcomes[bucket]) for bucket in sorted(outcomes)}, "examples": examples[:SLOWEST]}


def load_loss(nodes, report, args):
    out = {}
    for loss in (1, 5, 10, 20):
        subprocess.run([args.segment_script, "impair", str(len(nodes)), str(loss), "2"], check=True)
        try:
            sent, traces = one_by_one(nodes, HOUSE, UNDER_LOSS, 0.25)
        finally:
            subprocess.run([args.segment_script, "clear", str(len(nodes))], check=True)
        row = judged(nodes, sent, traces)
        out["%d%%" % loss] = {key: row[key] for key in ("commands", "refused", "others_after_own_ms", "deliveries_missing", "deliveries_expected")}
    report["lost_datagrams"] = out


def hammer(nodes, node, stop_at):
    rows, numbers = [], [HOUSE, *[zone_of(other) for other in nodes]]
    while time.time() < stop_at:
        rows.append(put(node, channel_path(random.choice(numbers)), {"level": random.randint(*STORM_LEVELS)}))
    return rows


def load_storm(nodes, report, args):
    stats = each(nodes, Node.cluster_stats)
    each(nodes, trace)
    each(nodes, lambda node: node.open(HANDS_IN_THE_STORM))
    stop_at, started = time.time() + STORM_S, now_us()
    hands = [node for node in nodes for _ in range(HANDS_IN_THE_STORM)]
    with concurrent.futures.ThreadPoolExecutor(len(hands)) as pool:
        rows = [row for part in pool.map(lambda node: hammer(nodes, node, stop_at), hands) for row in part]
    final = put(nodes[0], channel_path(HOUSE), {"level": AFTER_STORM_LEVEL})
    time.sleep(4)
    traces = each(nodes, trace)
    last = [next(((at - final["sent"]) / 1000 for frame, at in frames if group_level(frame) == AFTER_STORM_LEVEL and at >= final["sent"]), None) for frames in traces]
    after = [[group_level(frame) for frame, _ in frames if group_level(frame) is not None][-1] for frames in traces]
    report["storm"] = {"requests_per_s": round(len(rows) / STORM_S, 1), "statuses": statuses(rows),
                       "http_ms": spread([(row["answered"] - row["sent"]) / 1000 for row in rows]),
                       "frames_per_s_on_lines": line_shares(nodes, traces, started, int(stop_at * 1e6)),
                       "command_after_the_storm_ms": last, "last_level_on_each_line": after, "counters": stats_delta(nodes, stats)}
    report["after_the_storm"] = judged(nodes, *one_by_one(nodes, HOUSE, AFTER_STORM, 0.3))


def memory_kib(node):
    text = pathlib.Path("/proc/%d/status" % pid_of(node)).read_text()
    return int(re.search(r"VmRSS:\s+(\d+)", text).group(1))


def load_rooms(nodes, report, args):
    node, added, saved, read, table = nodes[0], [], [], [], {"rooms": []}

    def timed(into, method, path, body=None):
        started = now_us()
        answer = node.must(method, path, body)
        into.append((now_us() - started) / 1000)
        return answer

    for index in range(LAMPS // LAMPS_IN_A_ROOM):
        room = timed(added, "POST", "/api/v1/rooms", {"name": "Room %d" % (index + 1)})
        lamps = range(index * LAMPS_IN_A_ROOM, (index + 1) * LAMPS_IN_A_ROOM)
        rows = [{"target": {"scope": "virtual_lamp", "adapter_id": 0, "id": lamp}, "usual": 200, "night": 86, "pause_ms": None} for lamp in lamps]
        body = {"revision": room["revision"], "name": room["name"], "off_order": "reversed", "pause_ms": 0, "rows": rows}
        timed(saved, "PUT", "/api/v1/rooms/%d" % room["id"], body)
    for _ in range(50):
        table = timed(read, "GET", "/api/v1/rooms")
    report["a_full_table_of_rooms"] = {"rooms": len(table["rooms"]), "add_ms": spread(added), "save_ms": spread(saved),
                                       "read_ms": spread(read), "bytes": len(json.dumps(table, separators=(",", ":")))}


def load_long(nodes, report, args):
    before, stats, stop_at = each(nodes, memory_kib), each(nodes, Node.cluster_stats), time.time() + args.long_s
    each(nodes, trace)
    workers = [page_reader(0.5)] * 2 + [ws_reader] * 3
    parts, memory = [], []
    with polling(nodes), Background(nodes, workers) as ground:
        while time.time() < stop_at:
            sent, traces = one_by_one(nodes, HOUSE, UNDER_LOAD, 0.4)
            row = judged(nodes, sent, traces)
            parts.append({key: row[key] for key in ("http_ms", "own_line_ms", "other_lines_ms", "deliveries_missing", "refused", "slowest")})
            memory.append(sum(each(nodes, memory_kib)) // len(nodes))
    report["long_run"] = {"seconds": args.long_s, "parts": parts, "memory_kib_before": before, "memory_kib_per_node": memory,
                          "page_answers": dict(ground.counts), "page_ms": spread(ground.took), "counters": stats_delta(nodes, stats)}


def lay_out(nodes, report):
    line_time(nodes, "off")
    prepare(nodes, report)
    each(nodes, lambda node: node.operation(node.must("POST", "/api/v1/adapters/0/input-devices/scan", {})))
    join(nodes, report)
    _, house = compose(nodes, nodes[0], HOUSE, "house", lambda node: list(range(LAMPS)))
    zones = []
    for home in nodes:
        first = home.index * ZONE_LAMPS
        zones.append(compose(nodes, home, zone_of(home), "zone %d" % home.index, lambda node: list(range(first, first + ZONE_LAMPS)))[1])
    bad = [row for rows in [house, *zones] for row in rows if row["status"] != "succeeded"]
    if bad:
        raise RuntimeError("a channel was not laid out: %s" % bad)
    line_time(nodes, "on")


LOADS = {"single": load_single, "button": load_button, "kinds": load_kinds, "background": load_background, "sliders": load_sliders,
         "page": load_page, "echo": load_echo, "lamps": load_lamps, "contest": load_contest, "loss": load_loss, "storm": load_storm,
         "rooms": load_rooms, **AUTOMATION, "processor": load_processor, "long": load_long}


def arguments():
    parser = argparse.ArgumentParser()
    parser.add_argument("--nodes", type=int, default=8)
    parser.add_argument("--subnet", default="10.77.0")
    parser.add_argument("--run-dir", required=True)
    parser.add_argument("--binary", default="")
    parser.add_argument("--segment-script", default=str(pathlib.Path(__file__).with_name("segment.sh")))
    parser.add_argument("--report", default="report.json")
    parser.add_argument("--long-s", type=int, default=240)
    parser.add_argument("loads", nargs="*", default=list(LOADS))
    return parser.parse_args()


def main():
    args = arguments()
    random.seed(SEED)
    nodes = [Caller(index, args.subnet, args.run_dir) for index in range(args.nodes)]
    report, failed = {"nodes": args.nodes, "lamps": args.nodes * LAMPS}, False
    lay_out(nodes, report)
    print("laid out", flush=True)
    for name in args.loads:
        started = time.time()
        try:
            LOADS[name](nodes, report, args)
            print("%-12s done %.1fs" % (name, time.time() - started), flush=True)
        except Exception as error:
            failed = True
            report.setdefault("errors", {})[name] = repr(error)
            print("%-12s FAIL %.1fs %r" % (name, time.time() - started, error), flush=True)
        pathlib.Path(args.report).write_text(json.dumps(report, indent=1, ensure_ascii=False))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
