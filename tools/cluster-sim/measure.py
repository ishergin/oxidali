import collections
import contextlib
import http.client
import json
import pathlib
import queue
import random
import re
import socket
import sys
import threading
import time

from driver import BUTTON_DEVICE, NUMBERS_PER_NODE, PRESS_LINE, Node, each

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "hil"))

from hil import wsclient

TRACE_LINE = re.compile(r"^  trace \d+:(.*)")
LINE_ANSWER = re.compile(r"^  line (on|off)")
HOUSE = 1
ZONE = 2
FIRST_LEVEL = 10
LEVELS = 240
LOST_AFTER_US = 5_000_000
SETTLE_S = 1.5
HTTP_TIMEOUT_S = 15
SLOWEST = 3
JUST_BEFORE_US = 100_000
WS_CHANNELS = ["virtual_lamps", "physical_devices", "stats", "diagnostics", "cluster", "sniffer"]
PAGE_READS = ["/api/v1/adapters/0/virtual-lamps", "/api/v1/adapters/0/groups", "/api/v1/cluster/status",
              "/api/v1/cluster/lamps", "/api/v1/stats", "/api/v1/diagnostics"]


class Caller(Node):
    def __init__(self, *args):
        super().__init__(*args)
        self.host = self.base[len("http://"):]
        self.leave_connections()

    def leave_connections(self):
        self.idle = queue.LifoQueue()
        self.door = threading.Lock()

    def open(self, connections):
        lines = [self.connect() for _ in range(connections - self.idle.qsize())]
        for line in lines:
            self.idle.put(line)

    def call(self, method, path, body=None, timeout=30):
        kept = self.take_idle()
        line = kept
        try:
            line = kept or self.connect()
            answer = self.ask(line, method, path, body, timeout)
        except (OSError, http.client.HTTPException) as error:
            if line:
                line.close()
            again = kept is not None and not isinstance(error, TimeoutError)
            return self.call(method, path, body, timeout) if again else (0, repr(error))
        self.idle.put(line)
        return answer

    def take_idle(self):
        try:
            return self.idle.get_nowait()
        except queue.Empty:
            return None

    def connect(self):
        host, port = self.host.split(":")
        with self.door:
            line = socket.create_connection((host, int(port)))
            line.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.ask(line, "GET", "/api/v1/health", None, HTTP_TIMEOUT_S)
        return line

    def ask(self, line, method, path, body, timeout):
        data = b"" if body is None else json.dumps(body).encode()
        head = "%s %s HTTP/1.1\r\nHost: %s\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n"
        line.settimeout(timeout)
        line.sendall((head % (method, path, self.host, len(data))).encode() + data)
        answer = http.client.HTTPResponse(line, method=method)
        answer.begin()
        raw = answer.read()
        try:
            return answer.status, (json.loads(raw) if raw else None)
        except ValueError:
            return answer.status, raw.decode(errors="replace")


def now_us():
    return time.time_ns() // 1000


def trace(node):
    text = node.console("trace", TRACE_LINE).group(1)
    pairs = (word.split("@") for word in text.split())
    return [(int(frame, 16), int(at)) for frame, at in pairs]


def line_time(nodes, state):
    each(nodes, lambda node: node.console("line " + state, LINE_ANSWER))


def group_level(frame):
    high, low = frame >> 8, frame & 0xFF
    return low if 0x80 <= high <= 0x9E and not high & 1 else None


def group_named(frame):
    return (frame >> 9) & 0x0F


def groups_of(node):
    return {part["record"]["number"]: part["group"] for part in node.get("/api/v1/cluster/channel-parts")["channel_parts"]}


def spread(values, digits=1):
    if not values:
        return None
    ordered = sorted(values)
    at = lambda share: round(ordered[min(len(ordered) - 1, int(share * len(ordered)))], digits)
    return {"n": len(ordered), "min": at(0), "p50": at(0.5), "p95": at(0.95), "p99": at(0.99), "max": round(ordered[-1], digits)}


def channel_path(number):
    return "/api/v1/cluster/channels/%d/target-state" % number


def zone_of(node):
    return node.index * NUMBERS_PER_NODE + ZONE


def put(origin, path, body):
    started = now_us()
    status, answer = origin.call("PUT", path, body, timeout=HTTP_TIMEOUT_S)
    said = answer.get("message") or answer.get("error") if status != 200 and isinstance(answer, dict) else None
    return {"origin": origin.index, "sent": started, "answered": now_us(), "status": status, "said": said, "level": body.get("level")}


def press(node, instance, rest_s):
    started = now_us()
    node.console("press %d %d" % (BUTTON_DEVICE, instance), PRESS_LINE)
    time.sleep(random.uniform(0.2, 0.3))
    node.console("release %d %d" % (BUTTON_DEVICE, instance), PRESS_LINE)
    time.sleep(rest_s)
    return started


def statuses(rows):
    return dict(collections.Counter("%s %s" % (row["status"], row["said"] or "") for row in rows))


def one_by_one(nodes, number, count, gap_s, body_of=lambda level: {"level": level}, origins=None):
    origins = origins or nodes
    each(nodes, trace)
    sent = []
    for index in range(count):
        sent.append(put(origins[index % len(origins)], channel_path(number), body_of(FIRST_LEVEL + index % LEVELS)))
        time.sleep(gap_s * random.uniform(0.5, 1.5))
    time.sleep(SETTLE_S)
    return sent, each(nodes, trace)


def first_at(frames, command):
    return next((at for frame, at in frames if command["sent"] <= at < command["sent"] + LOST_AFTER_US and group_level(frame) == command["level"]), None)


def of_the_channel(nodes, traces, number):
    groups = [groups_of(node)[number] for node in nodes]
    return [[(frame, at) for frame, at in traces[node.index] if group_level(frame) is None or group_named(frame) == group] for node, group in zip(nodes, groups)]


def judged(nodes, sent, traces, number=HOUSE):
    whole, traces = traces, of_the_channel(nodes, traces, number)
    own, others, apart, behind, missing = [], [], [], [], collections.Counter()
    accepted = [row for row in sent if row["status"] == 200]
    for command in accepted:
        reached = {node.index: first_at(traces[node.index], command) for node in nodes}
        here = reached.pop(command["origin"])
        there = [at for at in reached.values() if at is not None]
        missing.update(index for index, at in reached.items() if at is None)
        if here is None:
            missing["origin"] += 1
            continue
        own.append((here - command["sent"]) / 1000)
        others += [(at - command["sent"]) / 1000 for at in there]
        behind += [(at - here) / 1000 for at in there]
        apart.append((max([here, *there]) - min([here, *there])) / 1000)
    refused = statuses([row for row in sent if row["status"] != 200])
    return {"commands": len(sent), "refused": refused, "http_ms": spread([(row["answered"] - row["sent"]) / 1000 for row in sent]),
            "own_line_ms": spread(own), "other_lines_ms": spread(others), "others_after_own_ms": spread(behind),
            "between_first_and_last_line_ms": spread(apart), "deliveries_missing": sum(missing.values()),
            "deliveries_expected": len(accepted) * len(nodes), "slowest": slowest(nodes, accepted, traces, whole)}


def slowest(nodes, accepted, traces, whole):
    return latest([(at - command["sent"], node.index, command["sent"], at) for command in accepted for node in nodes
                   for at in [first_at(traces[node.index], command)] if at is not None], whole)


def latest(late, whole):
    on_the_line = lambda index, since, until: " ".join("%04X@%d" % (frame, (at - since) // 1000) for frame, at in whole[index]
                                                       if since - JUST_BEFORE_US <= at <= until)
    return [{"ms": round(took / 1000, 1), "line": index, "sent_at": round(since / 1e6, 3), "frames_until_it": on_the_line(index, since, until)}
            for took, index, since, until in sorted(late, reverse=True)[:SLOWEST]]


def line_shares(nodes, traces, started, ended):
    busy = [sum(1 for _, at in frames if started <= at < ended) for frames in traces]
    return [round(count / ((ended - started) / 1e6), 1) for count in busy]


def poller(nodes, on):
    body = {"enabled": on, "interval_ms": 200 if on else 5000}
    each(nodes, lambda node: node.must("PATCH", "/api/v1/settings/poller", body))


@contextlib.contextmanager
def polling(nodes):
    poller(nodes, True)
    try:
        yield
    finally:
        poller(nodes, False)


def ws_connect(node, channels=WS_CHANNELS):
    host, port = node.host.split(":")
    client = wsclient.connect("ws://%s:%s/api/v1/ws" % (host, port), timeout=2.0)
    client.subscribe(channels)
    return client


def pid_of(node):
    return int((node.dir / "node.pid").read_text())
