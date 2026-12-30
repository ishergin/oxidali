import concurrent.futures
import contextlib
import threading
import time

from driver import BUTTON_DEVICE, BUTTON_INSTANCE, LAMPS, each, everywhere, record_of, record_ref
from measure import (HOUSE, JUST_BEFORE_US, LOST_AFTER_US, SETTLE_S, SLOWEST, first_at, group_level, group_named, groups_of, judged, latest, now_us, of_the_channel,
                     one_by_one, polling, press, put, spread, statuses, trace, zone_of)

RULES = 64
RULE_KEY = BUTTON_INSTANCE + 1
SILENT_KEY = BUTTON_INSTANCE + 2
RULE_LEVEL = 99
LEVEL_BEFORE = 50
CROSSED = 100
SWING = 120
LOW_LEVEL, LOW_LEVELS = 10, 80
SAVE_POLL_S = 0.005
NEVER_REACHED = 252
WATCHED_COMMANDS = 60
BESIDE_PROGRAMMING = 25
PRESSES_OF_ONE_RULE = 20
PRESSES_OF_MANY = 5
QUARRELS = 40
QUARREL_S = 0.5
WAVE_S = 4
ZONES = 8
ZONE_LAMPS = 8
PAUSE_MS = 200
FIRST_STEP_LEVEL = 40
SEQUENCES = 10
PAUSED_MS = 500
LINKS = 5
CHAINS = 10
LINK_LEVEL = 200
LINK_CROSSES = 100
SCENES = 16
RECALLS = 64
GO_TO_SCENE_FOR_ALL = 0xFF10
SCHEDULES = 7
CURVE_LEVELS = (50, 250)
CURVE_KELVIN = (2700, 6500)
HOURS = 24
MINUTES = 60
TWO_TICKS = 420
OVER_A_TICK = 220
DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
GROUPS = 16


def rule(name, when, do, condition=None):
    lines = ['rule "%s" cooldown 0ms {' % name, *("  when " + trigger for trigger in when)]
    lines += ["  if " + condition] if condition else []
    return "\n".join([*lines, "  do " + "\n     ".join(do), "}"])


def key(instance=RULE_KEY):
    return "input(dev=%d, inst=%d) is press" % (BUTTON_DEVICE, instance)


def key_of_the_first_node():
    return "cluster.input(0, %d, %d) is press" % (BUTTON_DEVICE, RULE_KEY)


def save(node, rules):
    body = {"base_revision": node.get("/api/v1/rules")["revision"], "source": "\n".join(rules) + "\n"}
    started = now_us()
    view = node.operation(node.must("PUT", "/api/v1/rules", body), SAVE_POLL_S)
    took = now_us() - started
    if view["status"] != "succeeded":
        raise RuntimeError("node %d took no rules: %s" % (node.index, view))
    return took / 1000


def rules_stats(node):
    return node.get("/api/v1/stats")["rules"]


def grown(nodes, before):
    after, total = each(nodes, rules_stats), {}
    for name, count in after[0].items():
        if isinstance(count, int) and not name.startswith("latency_") and name != "continuations_pending":
            total[name] = sum(late[name] - early[name] for late, early in zip(after, before))
    return {name: count for name, count in total.items() if count}


def lamp_level(frame):
    return (frame >> 9, frame & 0xFF) if frame < 0x8000 and not frame & 0x100 else None


def watching_rules():
    crosses = lambda lamp, way: "lamp(%d).level crosses %s %d" % (lamp, way, CROSSED)
    return [rule("watch %02d" % lamp, [crosses(lamp, "above"), crosses(lamp, "below")], ["lamp(%d).level(1)" % lamp],
                 "lamp(%d).level > %d" % (lamp, NEVER_REACHED)) for lamp in range(RULES)]


def swing(level):
    return {"level": LOW_LEVEL + level % LOW_LEVELS + SWING * (level % 2)}


def lamps_after(nodes, pressed, level, only=None):
    traces, waves = each(nodes, trace), []
    for index, at_us in enumerate(pressed):
        until = pressed[index + 1] if index + 1 < len(pressed) else at_us + LOST_AFTER_US
        lit = [[at for frame, at in frames if at_us <= at < until and (lamp_level(frame) or (None, None))[1] == level and only in (None, frame >> 9)] for frames in traces]
        waves.append([(ats[0] - at_us, ats[-1] - at_us, len(ats)) if ats else (None, None, 0) for ats in lit])
    lines = [line for wave in waves for line in wave if line[2]]
    return {"presses": len(pressed), "first_lamp_ms": spread([line[0] / 1000 for line in lines]), "last_lamp_ms": spread([line[1] / 1000 for line in lines]),
            "lamps_commanded_per_line": spread([line[2] for wave in waves for line in wave])}


def pressed_rules(nodes, authors, rules_of, presses, rest_s, level=RULE_LEVEL, only=None):
    saved = each(authors, lambda node: save(node, rules_of(node)))
    time.sleep(SETTLE_S)
    before = each(authors, rules_stats)
    each(nodes, trace)
    pressed = [press(nodes[0], RULE_KEY, rest_s) for _ in range(presses)]
    time.sleep(SETTLE_S)
    return dict(lamps_after(authors, pressed, level, only), save_ms=spread(saved), rules_counters=grown(authors, before))


def load_watch(nodes, report, args):
    saved = each(nodes, lambda node: save(node, watching_rules()))
    before = each(nodes, rules_stats)
    row = judged(nodes, *one_by_one(nodes, HOUSE, WATCHED_COMMANDS, 0.3, swing))
    report["rules_that_only_watch"] = dict(row, rules=RULES * len(nodes), save_ms=spread(saved), rules_counters=grown(nodes, before))


def load_answer(nodes, report, args):
    answers = rule("z", [key()], ["lamp(0).level(%d)" % RULE_LEVEL])
    others = [rule("a%02d" % lamp, [key(SILENT_KEY)], ["lamp(%d).level(1)" % lamp]) for lamp in range(1, RULES)]
    own = lambda verb: lambda node: [rule("r%02d" % lamp, [verb], ["lamp(%d).level(%d)" % (lamp, RULE_LEVEL)]) for lamp in range(LAMPS)]
    first = nodes[:1]
    report["rules_that_answer_a_key"] = {
        "the_only_rule": pressed_rules(nodes, first, lambda node: [answers], PRESSES_OF_ONE_RULE, SETTLE_S / 3, only=0),
        "the_last_of_64_rules": pressed_rules(nodes, first, lambda node: [*others, answers], PRESSES_OF_ONE_RULE, SETTLE_S / 3, only=0),
        "64_rules_a_lamp_each": pressed_rules(nodes, first, own(key()), PRESSES_OF_MANY, WAVE_S),
        "512_rules_of_all_nodes": pressed_rules(nodes, nodes, own(key_of_the_first_node()), PRESSES_OF_MANY, WAVE_S)}


def zone_levels(node):
    levels = node.levels()
    return [levels.get(lamp) for lamp in range(ZONES * ZONE_LAMPS)]


def last_levels(traces, since, until, levels):
    mine = [[group_level(frame) for frame, at in frames if since <= at < until and group_level(frame) in levels] for frames in traces]
    return [seen[-1] if seen else None for seen in mine]


def two_answers(nodes):
    authors, levels = [nodes[1 % len(nodes)], nodes[2 % len(nodes)]], (LEVEL_BEFORE, RULE_LEVEL)
    for node, level in zip(authors, levels):
        save(node, [rule("answer", [key_of_the_first_node()], ["cluster.channel(%d).level(%d)" % (HOUSE, level)])])
    each(nodes, trace)
    pressed = [press(nodes[0], RULE_KEY, QUARREL_S) for _ in range(QUARRELS)]
    traces = each(nodes, trace)
    ends = [last_levels(traces, at_us, at_us + QUARREL_S * 1_000_000, levels) for at_us in pressed]
    whole = [lines for lines in ends if None not in lines]
    apart = [lines for lines in whole if len(set(lines)) > 1]
    return {"presses": len(pressed), "a_line_got_nothing": len(ends) - len(whole), "lines_ended_apart": len(apart), "examples": apart[:SLOWEST]}


def load_quarrel(nodes, report, args):
    pair = two_answers(nodes)

    def rules_of(node):
        do = lambda index: "cluster.channel(%d).level(%d)" % (zone_of(nodes[index % len(nodes)]), 20 + node.index * RULES // ZONES + index // ZONES)
        return [rule("q%02d" % index, [key_of_the_first_node()], [do(index)]) for index in range(RULES)]

    each(nodes, lambda node: save(node, rules_of(node)))
    before, stats = each(nodes, rules_stats), each(nodes, lambda node: node.cluster_stats())
    ended = []
    for _ in range(PRESSES_OF_MANY):
        press(nodes[0], RULE_KEY, WAVE_S)
        lines = each(nodes, zone_levels)
        ended.append(sum(len({line[lamp] for line in lines}) > 1 for lamp in range(LAMPS)))
    after = each(nodes, lambda node: node.cluster_stats())
    refused = {name: sum(late[name] - early[name] for late, early in zip(after, stats)) for name in after[0]
               if isinstance(after[0][name], int) and ("rejected" in name or "superseded" in name or "dropped" in name)}
    report["rules_that_quarrel"] = {"two_rules_of_two_nodes_answer_one_key": pair, "presses_of_512": PRESSES_OF_MANY,
                                    "lamps_that_differ_between_lines": ended, "rules_counters": grown(nodes, before),
                                    "cluster_counters": {name: count for name, count in refused.items() if count}}


def steps_of_a_press(frames, at_us):
    until = at_us + LOST_AFTER_US // 2
    return [next((at for frame, at in frames if at_us <= at < until and group_level(frame) == FIRST_STEP_LEVEL + zone), None) for zone in range(ZONES)]


def load_steps(nodes, report, args):
    step = lambda zone: "cluster.channel(%d).level(%d)" % (zone_of(nodes[zone % len(nodes)]), FIRST_STEP_LEVEL + zone)
    half = lambda name, zones: 'def "%s" {\n  %s\n}' % (name, "\n  ".join(line for zone in zones for line in (step(zone), "wait %dms" % PAUSE_MS)))
    master = rule("master", [key()], ['call("first")', 'call("second")'])
    save(nodes[0], [half("first", range(ZONES // 2)), half("second", range(ZONES // 2, ZONES)), master])
    each(nodes, trace)
    pressed = [press(nodes[0], RULE_KEY, ZONES * PAUSE_MS / 1000 + SETTLE_S / 2) for _ in range(SEQUENCES)]
    runs = [steps_of_a_press(frames, at_us) for frames in each(nodes, trace) for at_us in pressed]
    whole = [run for run in runs if None not in run]
    starts = [(run[0] - at_us) / 1000 for run, at_us in zip(runs, pressed * len(nodes)) if run[0] is not None]
    report["a_rule_that_goes_zone_by_zone"] = {
        "zones": ZONES, "pause_ms": PAUSE_MS, "runs": len(runs), "runs_with_a_missing_step": len(runs) - len(whole),
        "first_step_after_the_press_ms": spread(starts),
        "last_step_late_against_the_first_ms": spread([(run[-1] - run[0]) / 1000 - (ZONES - 1) * PAUSE_MS for run in whole]),
        "step_after_step_ms": spread([(after - before) / 1000 for run in whole for before, after in zip(run, run[1:])])}


def load_pauses(nodes, report, args):
    level = lambda lamp, value: "lamp(%d).level(%d)" % (lamp, value)
    paused = lambda node: [rule("p%02d" % lamp, [key()], [level(lamp, LEVEL_BEFORE), "wait %dms" % PAUSED_MS, level(lamp, RULE_LEVEL)]) for lamp in range(LAMPS)]
    row = pressed_rules(nodes, nodes[:1], paused, PRESSES_OF_MANY, WAVE_S + PAUSED_MS / 1000)
    report["64_rules_that_each_pause"] = dict(row, second_steps_lost_per_press=row["rules_counters"].get("continuations_dropped", 0) // PRESSES_OF_MANY)


def load_chain(nodes, report, args):
    node, path = nodes[0], "/api/v1/adapters/0/virtual-lamps/%d/target-state"
    save(node, [rule("c%d" % link, ["lamp(%d).level crosses above %d" % (link, LINK_CROSSES)], ["lamp(%d).level(%d)" % (link + 1, LINK_LEVEL)]) for link in range(LINKS)])
    before, links = each([node], rules_stats), [[] for _ in range(LINKS + 1)]
    for _ in range(CHAINS):
        for lamp in range(LINKS + 1):
            put(node, path % lamp, {"level": LEVEL_BEFORE})
        time.sleep(SETTLE_S / 2)
        trace(node)
        sent = put(node, path % 0, {"level": LINK_LEVEL})["sent"]
        time.sleep(SETTLE_S / 2)
        lit = {lamp_level(frame): at for frame, at in reversed(trace(node))}
        for link, took in enumerate(links):
            at = lit.get((link, LINK_LEVEL))
            took += [] if at is None else [(at - sent) / 1000]
    report["a_rule_that_wakes_the_next"] = {"chains": CHAINS, "lamp_after_the_command_ms": [spread(took) for took in links], "rules_counters": grown([node], before)}


def finished(node, answer):
    return node.operation(answer) if "operation_id" in answer else {"status": "nothing_to_do"}


def store_a_scene(node, scene):
    rows = [{"virtual_lamp_id": lamp, "desired": {"included": True, "power": "on", "level": FIRST_STEP_LEVEL + lamp, "color_mode": None,
                                                  "color_temperature_kelvin": None, "xy": None, "rgb": None}} for lamp in range(LAMPS)]
    path = "/api/v1/adapters/0/scenes/%d" % scene
    finished(node, node.must("PUT", path + "/matrix", {"rows": rows}))
    started = time.time()
    view = finished(node, node.must("POST", path + "/apply", {}))
    return {"node": node.index, "status": view["status"], "seconds": round(time.time() - started, 1), "ended": now_us()}


def bring_scenes(nodes):
    known = {scene: record_of(nodes[0], "scenes", scene) for scene in range(SCENES)}
    made = lambda scene: nodes[0].must("POST", "/api/v1/cluster/scenes", {"number": scene, "name": "scene %d" % scene})
    records = [record_ref(known[scene] or made(scene)) for scene in range(SCENES)]
    for record in records:
        everywhere(nodes, "the scene everywhere", lambda node: record_of(node, "scenes", record["number"]) is not None)
    part = lambda node, record: node.must("PUT", "/api/v1/cluster/scene-parts/0/%d" % record["number"], {"record": record, "send": True, "accept": True})
    each(nodes, lambda node: [part(node, record) for record in records])


def recall(node, scene):
    started = now_us()
    status, said = node.call("POST", "/api/v1/cluster/scenes/%d/recall" % scene, {})
    return {"origin": node.index, "scene": scene, "sent": started, "answered": now_us(), "status": status, "said": None if status == 200 else said}


def recalled(nodes, rows, traces):
    expected = [(node.index, row["sent"], GO_TO_SCENE_FOR_ALL + row["scene"]) for row in rows if row["status"] == 200 for node in nodes]
    took = [(next((at for seen, at in traces[index] if since <= at < since + LOST_AFTER_US and seen == frame), None), index, since) for index, since, frame in expected]
    came = [(at - since, index, since, at) for at, index, since in took if at is not None]
    return {"recalls": len(rows), "statuses": statuses(rows), "on_the_line_ms": spread([row[0] / 1000 for row in came]),
            "deliveries_missing": len(took) - len(came), "deliveries_expected": len(took), "slowest": latest(came, traces)}


def load_scenes(nodes, report, args):
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        stored = pool.submit(each, nodes, lambda node: store_a_scene(node, 0))
        time.sleep(SETTLE_S)
        sent, traces = one_by_one(nodes, HOUSE, BESIDE_PROGRAMMING, 1)
        stored = stored.result()
    beside = judged(nodes, [row for row in sent if row["sent"] < min(row["ended"] for row in stored)], traces)
    bring_scenes(nodes)
    each(nodes, trace)
    rows = []
    for index in range(RECALLS):
        rows.append(recall(nodes[index % len(nodes)], index % SCENES))
        time.sleep(0.3)
    calm = recalled(nodes, rows, each(nodes, trace))
    for node in nodes:
        node.open(SCENES // len(nodes) + 1)
    with concurrent.futures.ThreadPoolExecutor(SCENES) as pool:
        rows = list(pool.map(lambda scene: recall(nodes[scene % len(nodes)], scene), range(SCENES)))
    time.sleep(SETTLE_S)
    report["scenes"] = {"64_lamps_programmed": stored, "house_commands_meanwhile": beside, "one_recall_at_a_time": calm,
                        "16_scenes_recalled_at_once": recalled(nodes, rows, each(nodes, trace))}


def free_groups(node):
    used = set(groups_of(node).values())
    return [group for group in range(GROUPS) if group not in used]


def schedule(index, groups):
    ends = lambda pair, hour: pair[(hour + index) % 2]
    points = [{"time_ref": "absolute", "offset_minutes": hour * MINUTES, "level_mode": "absolute", "level": ends(CURVE_LEVELS, hour),
               "color_temperature_kelvin": ends(CURVE_KELVIN, hour)} for hour in range(HOURS)]
    return {"schedule_id": "curve-%d" % index, "enabled": True, "algorithm": "interpolated", "active_days": DAYS, "location": None,
            "targets": [{"adapter_id": 0, "scope": "group", "group_ids": groups}], "points": points}


def bring_schedules(node):
    node.must("PUT", "/api/v1/time", {"unix_ms": int(time.time() * 1000), "timezone": "UTC0"})
    groups, taken = free_groups(node), 0
    for index in range(SCHEDULES):
        view = node.operation(node.must("POST", "/api/v1/hcl-schedules", schedule(index, [groups[index]])))
        taken += view["status"] == "succeeded"
    return taken


def drop_schedules(node):
    for kept in node.get("/api/v1/hcl-schedules")["schedules"]:
        node.must("DELETE", "/api/v1/hcl-schedules/" + kept["schedule_id"])


@contextlib.contextmanager
def schedules_running(nodes):
    try:
        yield each(nodes, bring_schedules)
    finally:
        each(nodes, drop_schedules)


def moved_by_schedules(nodes, traces):
    groups = each(nodes, free_groups)
    return [[at for frame, at in traces[node.index] if group_level(frame) is not None and group_named(frame) in groups[node.index]] for node in nodes]


def beside_a_tick(nodes, sent, traces, moves):
    house, took = of_the_channel(nodes, traces, HOUSE), []
    for command in sent:
        for node in nodes:
            at = first_at(house[node.index], command)
            if at is not None and any(command["sent"] - JUST_BEFORE_US <= move <= at for move in moves[node.index]):
                took.append((at - command["sent"]) / 1000)
    return spread(took)


def load_schedules(nodes, report, args):
    with schedules_running(nodes) as taken:
        sent, traces = one_by_one(nodes, HOUSE, TWO_TICKS, 0.3)
    moves = moved_by_schedules(nodes, traces)
    report["schedules_that_all_move"] = dict(judged(nodes, sent, traces), schedules=taken, levels_sent_by_schedules_per_line=[len(ats) for ats in moves],
                                             beside_a_tick_ms=beside_a_tick(nodes, sent, traces, moves))


@contextlib.contextmanager
def scenes_recalled_by(node):
    stop, recalls = threading.Event(), []

    def go_on():
        while not stop.wait(1):
            recalls.append(recall(node, 0))

    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        going = pool.submit(go_on)
        try:
            yield recalls
        finally:
            stop.set()
        going.result()


def load_all_scenarios(nodes, report, args):
    programmed = each(nodes, lambda node: store_a_scene(node, 0))
    bring_scenes(nodes)
    each(nodes, lambda node: save(node, watching_rules()))
    with schedules_running(nodes) as taken, polling(nodes), scenes_recalled_by(nodes[0]) as recalls:
        before = each(nodes, rules_stats)
        sent, traces = one_by_one(nodes, HOUSE, OVER_A_TICK, 0.3, swing)
    moves = moved_by_schedules(nodes, traces)
    report["rules_schedules_scenes_and_poller"] = dict(
        judged(nodes, sent, traces), scenes_programmed=[row["status"] for row in programmed], recalls=statuses(recalls), schedules=taken,
        levels_sent_by_schedules_per_line=[len(ats) for ats in moves], rules_counters=grown(nodes, before))


def alone(load):
    def run(nodes, report, args):
        try:
            load(nodes, report, args)
        finally:
            each(nodes, lambda node: save(node, []))
    return run


LOADS = {"watch": load_watch, "answer": load_answer, "quarrel": load_quarrel, "steps": load_steps, "pauses": load_pauses, "chain": load_chain,
         "scenes": load_scenes, "schedules": load_schedules, "all-scenarios": load_all_scenarios}
AUTOMATION = {name: alone(load) for name, load in LOADS.items()}
