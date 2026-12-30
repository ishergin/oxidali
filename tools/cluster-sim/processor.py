import collections
import contextlib
import json
import os
import pathlib
import threading
import time

from automation import RULE_KEY, key, rule, save, swing, watching_rules
from driver import LAMPS, each
from measure import FIRST_LEVEL, HOUSE, LEVELS, PAGE_READS, SETTLE_S, channel_path, pid_of, polling, press, put, ws_connect, zone_of

CPUCLOCK_SCHED = 2
KERNEL_TICKS = 12
IDLE_S, IDLE_WITH_PAGES_S, POLLED_S = 60, 20, 40
COMMANDS = 40
APART_S = 0.6
SLIDER_STEPS = 60
SLIDER_S = 0.1
READS = 40
PRESSES = 10
WAVE_S = 2.5
PAGES = 4
PAGE_CHANNELS = ["virtual_lamps", "physical_devices", "stats", "diagnostics", "cluster", "operations"]
BARE_READ = "/api/v1/health"
BUSIEST = 8
RULE_LEVEL = 99


def whole_us(node):
    clock = (~pid_of(node) << 3) | CPUCLOCK_SCHED
    return time.clock_gettime_ns(clock) / 1000


def kernel_us(node):
    fields = pathlib.Path("/proc/%d/stat" % pid_of(node)).read_text().rpartition(")")[2].split()
    return int(fields[KERNEL_TICKS]) * 1_000_000 / os.sysconf("SC_CLK_TCK")


def spent(node):
    clocks = collections.Counter({"whole": whole_us(node), "kernel": kernel_us(node)})
    for task in pathlib.Path("/proc/%d/task" % pid_of(node)).iterdir():
        with contextlib.suppress(FileNotFoundError, ProcessLookupError):
            clocks["thread " + (task / "comm").read_text().strip()] += int((task / "schedstat").read_text().split()[0]) / 1000
    return clocks


def during(nodes, work):
    started, before = time.time(), each(nodes, spent)
    work()
    time.sleep(SETTLE_S)
    return time.time() - started, [{name: late[name] - early[name] for name in late} for late, early in zip(each(nodes, spent), before)]


def mean(rows):
    return {name: sum(row.get(name, 0) for row in rows) / len(rows) for name in set().union(*rows)}


def shown(row):
    threads = {name.removeprefix("thread "): us for name, us in row.items() if name.startswith("thread ")}
    busiest = sorted(threads, key=threads.get, reverse=True)[:BUSIEST]
    return {"us": round(row["whole"]), "of_it_in_the_kernel_us": round(row["kernel"]), "busiest_threads_us": {name: round(threads[name]) for name in busiest}}


class Meter:
    def __init__(self, nodes):
        self.nodes = nodes
        self.rest(IDLE_S)

    def rest(self, seconds):
        time.sleep(SETTLE_S)
        took_s, rows = during(self.nodes, lambda: time.sleep(seconds))
        self.idle = [{name: us / took_s for name, us in row.items()} for row in rows]
        return self.sides(self.idle)

    def sides(self, rows):
        return {"the_asked_node": shown(rows[0]), "a_neighbour": shown(mean(rows[1:] or rows))}

    def cost(self, times, work):
        took_s, rows = during(self.nodes, work)
        return self.sides([{name: (us - idle.get(name, 0) * took_s) / times for name, us in row.items()} for row, idle in zip(rows, self.idle)])


def commands(origin, number, count=COMMANDS, gap_s=APART_S, body_of=lambda level: {"level": level}):
    def work():
        for index in range(count):
            row = put(origin, channel_path(number), body_of(FIRST_LEVEL + index % LEVELS))
            if row["status"] != 200:
                raise RuntimeError("a command was refused: %s" % row)
            time.sleep(gap_s)
    return work


@contextlib.contextmanager
def pages_open(node, count):
    stop, clients = threading.Event(), [ws_connect(node, PAGE_CHANNELS) for _ in range(count)]

    def listen(client):
        while not stop.is_set():
            with contextlib.suppress(TimeoutError):
                client.recv(timeout=0.2)
        client.close()

    listeners = [threading.Thread(target=listen, args=(client,), daemon=True) for client in clients]
    for listener in listeners:
        listener.start()
    try:
        yield
        if not all(listener.is_alive() for listener in listeners):
            raise RuntimeError("an open page was closed by the node")
    finally:
        stop.set()
        for listener in listeners:
            listener.join()


def beside_pages(meter, origin, count):
    with pages_open(origin, count):
        alone = meter.rest(IDLE_WITH_PAGES_S)
        return {"idle_us_per_s": alone["the_asked_node"], "a_command": meter.cost(COMMANDS, commands(origin, HOUSE))}


def one_read(meter, node, path):
    size = len(json.dumps(node.get(path), separators=(",", ":")))
    row = meter.cost(READS, lambda: [node.get(path) for _ in range(READS)])
    return dict(row["the_asked_node"], bytes=size)


def pressed(meter, node, rules):
    save(node, rules)
    time.sleep(SETTLE_S)
    return meter.cost(PRESSES, lambda: [press(node, RULE_KEY, WAVE_S) for _ in range(PRESSES)])


def polled(meter, nodes):
    published = lambda: sum(node.get("/api/v1/diagnostics")["poller"]["reads_published"] for node in nodes)
    before = published()
    with polling(nodes):
        row = meter.cost(POLLED_S + SETTLE_S, lambda: time.sleep(POLLED_S))
    return dict(row, reads_per_s_and_node=round((published() - before) / len(nodes) / (POLLED_S + SETTLE_S), 2))


def measured(nodes, origin):
    toggles = [rule("r%02d" % lamp, [key()], ["lamp(%d).toggle(%d)" % (lamp, RULE_LEVEL)]) for lamp in range(LAMPS)]
    meter = Meter(nodes)
    out = {"idle_us_per_s": meter.sides(meter.idle)}
    out["a_command_to_8_lamps_of_each_line"] = meter.cost(COMMANDS, commands(origin, zone_of(origin)))
    out["a_command_to_all_64_lamps_of_each_line"] = meter.cost(COMMANDS, commands(origin, HOUSE))
    out["a_step_of_a_slider_over_all_64_lamps"] = meter.cost(SLIDER_STEPS, commands(origin, HOUSE, SLIDER_STEPS, SLIDER_S))
    out["a_page_reads"] = {path: one_read(meter, origin, path) for path in [BARE_READ, *PAGE_READS]}
    out["a_key_with_one_rule"] = pressed(meter, origin, toggles[:1])
    out["a_key_with_64_rules"] = pressed(meter, origin, toggles)
    save(origin, watching_rules())
    out["a_command_to_64_lamps_watched_by_64_rules"] = meter.cost(COMMANDS, commands(origin, HOUSE, body_of=swing))
    save(origin, [])
    out["a_second_of_polling"] = polled(meter, nodes)
    for count in (1, PAGES):
        out["with_%d_open_pages" % count] = beside_pages(meter, origin, count)
    return out


def load_processor(nodes, report, args):
    try:
        report["processor"] = measured(nodes, nodes[0])
    finally:
        save(nodes[0], [])
