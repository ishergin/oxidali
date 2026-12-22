import collections
import json
import re
import subprocess
import time
from pathlib import Path

from hil import role, serialmon, write_log
from hil.config import PeerUnconfigured
from hil.lamp_guard import LampGuard, LampNotAllowed
from hil.sniffer import monitor_payload, monitor_stamped, ssh_argv

WS_PORT = 8080
FRAME_SETTLE_S = 8
SSH_SLACK_S = 15
INTERLEAVED = "interleaved by "
LUNATONE_REQUEST = "(from lunatone)"
OUTCOME_MARK = "- "
GATEWAY_REFUSALS = frozenset({
    "transmission error", "no response from gateway",
    "no transmission, internal gateway error", "no power on bus", "transmission cancelled",
    "gateway overheated", "unknown response status", "gateway unavailable",
})
PEER_SNIFF = re.compile(r"DALI sniff: foreign forward(16|24)=0x([0-9a-f]+)")
PEER_LOG_STALE_S = 30
FORWARD16_TOKEN = re.compile(r"^[0-9a-f]{4}$")
BACKWARD_MARK = "BF8"
DT8 = 8
DT8_SET_TEMPORARY_TC = 0xE7
DT8_ACTIVATE = 0xE2
DT8_SET_TEMPORARY_RGB = 0xEB
DT8_SET_TEMPORARY_WAF = 0xEC
DT8_SET_TEMPORARY_RGBWAF_CONTROL = 0xED
DT8_STORE_GEAR_FEATURES = 0xF3
RGBWAF_CONTROL_NORMALISED = 0x80
TEST_RULE_PREFIX = "hil-"
COMMAND_BIT = 0x01
POWER_NOTIFICATION = 0xFE
POWER_NOTIFICATION_TOP = 0xE0
ADDRESS_VALID = 0x40
SHORT_MASK = 0x3F
FIELD_MASK = 0x1F
DEVICE_SCHEMES = (0, 1)
GROUP_SCHEME_TOP = 3
INSTANCE_TRIGGERS = frozenset({"input_event", "input_occupancy", "input_light_cross",
                               "input_position_change"})
POWER_CYCLED = "input_device_power_cycled"
ENABLE_DEVICE_TYPE = 0xC1

_REMOTE_CLIENT = r"""
import asyncio, json, sys, time
import websockets

SETTLE_S = %d
SENT = 0

async def settle(ws, f):
    owed = {"daliFrame": 2 if f.get("send_twice") else 1,
            "daliAnswer": 1 if f.get("wait_answer") else 0}
    deadline = time.monotonic() + SETTLE_S
    while any(owed.values()):
        left = deadline - time.monotonic()
        if left <= 0:
            raise asyncio.TimeoutError
        msg = json.loads(await asyncio.wait_for(ws.recv(), left))
        print(json.dumps(msg))
        kind = msg.get("type")
        if kind == "daliFrame" and (msg.get("data") or {}).get("result", SENT) != SENT:
            return
        if owed.get(kind, 0) > 0:
            owed[kind] -= 1

async def main():
    frames = json.loads(sys.argv[1])
    async with websockets.connect("ws://127.0.0.1:%d") as ws:
        greet = json.loads(await asyncio.wait_for(ws.recv(), 5))
        if not frames:
            print(json.dumps(greet)); return
        for f in frames:
            msg = {"type": "daliFrame", "data": {
                "numberOfBits": f["bits"],
                "daliData": f["bytes"],
                "line": %d,
                "mode": {"sendTwice": False,
                         "priority": 0,
                         "waitForAnswer": bool(f.get("wait_answer"))}}}
            await ws.send(json.dumps(msg))
            if f.get("send_twice"):
                await ws.send(json.dumps(msg))
            try:
                await settle(ws, f)
            except asyncio.TimeoutError:
                sys.exit("no result for frame %%s within %%d s" %% (f["bytes"], SETTLE_S))

asyncio.run(main())
"""


PROBE_WINDOW_S = 75.0
PROBE_GAP_S = 3.0


def probe_until(master, window_s=PROBE_WINDOW_S, gap_s=PROBE_GAP_S, now=time.monotonic,
                sleep=time.sleep):
    deadline = now() + window_s
    while True:
        try:
            return master.probe()
        except Exception as exc:
            if now() >= deadline:
                raise ForeignMasterUnready(
                    "the gateway did not answer within %.0fs: %s" % (window_s, exc))
            sleep(gap_s)


def remote_client_script(line):
    return _REMOTE_CLIENT % (FRAME_SETTLE_S, WS_PORT, line)


def frame_hex(frame):
    return "".join("%02x" % b for b in frame["bytes"])


def _request_refusal(body):
    outcome = body.partition(LUNATONE_REQUEST)[2].strip()
    text = outcome[len(OUTCOME_MARK):].strip() if outcome.startswith(OUTCOME_MARK) else ""
    return text if text in GATEWAY_REFUSALS else None


def monitor_verdict(lines, frames):
    wanted = collections.Counter(frame_hex(f) for f in frames)
    requested = any(">>" in line and LUNATONE_REQUEST in line for line in lines)
    seen, errors, pending = 0, [], []
    for line in lines:
        payload = line.split("bus_monitor", 1)[-1]
        body = monitor_payload(payload)
        if body.startswith(">>") and LUNATONE_REQUEST in body:
            refusal = _request_refusal(body)
            if refusal:
                errors.append(refusal)
            else:
                pending.append(body[2:].split()[0] if body[2:].split() else "")
            continue
        if not body.startswith("<<") or monitor_stamped(payload):
            continue
        text = body[2:].strip()
        token = text.split()[0] if text.split() else ""
        if "gateway" in text:
            errors.append(text)
            if pending:
                pending.pop(0)
        elif requested and pending and token == pending[0]:
            pending.pop(0)
            if wanted[token] > 0:
                wanted[token] -= 1
                seen += 1
        elif not requested and wanted[token] > 0:
            wanted[token] -= 1
            seen += 1
    split = interleaving(lines) if len(frames) > 1 else []
    return seen, errors + split, len(pending)


def _forward16_of_another(body):
    text = body[2:].strip()
    token = text.split()[0] if text.split() else ""
    if not FORWARD16_TOKEN.match(token) or BACKWARD_MARK in text or LUNATONE_REQUEST in text:
        return None
    return token


def interleaving(lines):
    payloads = [line.split("bus_monitor", 1)[-1] for line in lines]
    bodies = [monitor_payload(p) for p in payloads if monitor_stamped(p)]
    ours = [i for i, body in enumerate(bodies)
            if body.startswith(">>") and LUNATONE_REQUEST in body]
    if len(ours) < 2:
        return []
    between = (_forward16_of_another(body) for body in bodies[ours[0] + 1:ours[-1]])
    return [INTERLEAVED + token for token in between if token]


def frames_on_wire(lines, frames):
    return monitor_verdict(lines, frames)[:2]


def sniffed(text, frames):
    wanted = collections.Counter((f["bits"], frame_hex(f)) for f in frames)
    for bits, token in PEER_SNIFF.findall(text):
        key = (int(bits), token)
        if wanted[key] > 0:
            wanted[key] -= 1
    return not +wanted


class PeerLog:
    def __init__(self, path, now=None):
        self.path = path
        self.offset = None
        if path is not None and path.exists():
            stat = path.stat()
            if (now or time.time()) - stat.st_mtime <= PEER_LOG_STALE_S:
                self.offset = stat.st_size

    def since(self):
        if self.offset is None:
            return ""
        with open(self.path, "rb") as fh:
            fh.seek(self.offset)
            return fh.read().decode(errors="replace")


def peer_note(peer):
    if peer.offset is None:
        return "no live peer serial log could witness them"
    if not PEER_SNIFF.search(peer.since()):
        return "the witness serial log shows no sniffed frame at all, so it is no witness"
    return "the peer's sniffer did not log them"


def _peer_log_path(cfg):
    if not cfg.has_peer:
        return None
    try:
        peer = cfg.peer()
    except PeerUnconfigured:
        return None
    return serialmon.log_path(cfg if role.is_gear_sim(peer) else peer)


def event_source24(raw):
    b0, b1, b2 = raw
    if b0 & COMMAND_BIT:
        return None
    if b0 == POWER_NOTIFICATION and b1 & POWER_NOTIFICATION_TOP == POWER_NOTIFICATION_TOP:
        return {"power": b2 & SHORT_MASK if b2 & ADDRESS_VALID else None}
    top, numbered = b0 >> 6, b1 >> 7
    if top in DEVICE_SCHEMES:
        return {"short": b0 >> 1 & SHORT_MASK,
                "instance": b1 >> 2 & FIELD_MASK if numbered else None}
    if top == GROUP_SCHEME_TOP and numbered:
        return None
    return {"group": b0 >> 1 & FIELD_MASK if top == GROUP_SCHEME_TOP else None}


def _fires(trigger, source, adapter):
    if trigger.get("adapter_id", adapter) != adapter:
        return False
    kind = trigger.get("kind")
    if "power" in source:
        return kind == POWER_CYCLED and source["power"] is not None and \
            trigger.get("device_short_address") == source["power"]
    if kind not in INSTANCE_TRIGGERS:
        return False
    if "instance_group" in trigger:
        return source.get("instance") is not None or \
            source.get("group") == trigger["instance_group"]
    return source.get("instance") is not None and \
        (trigger.get("device_short_address"), trigger.get("instance_number")) == \
        (source.get("short"), source["instance"])


def injection_refusal(raw, compiled, adapter):
    source = event_source24(raw)
    if source is None:
        return "it is a command to input devices or no event at all, which the guard cannot judge"
    fired = sorted({rule.get("name") for rule in (compiled or {}).get("rules") or []
                    if rule.get("enabled", True)
                    and not str(rule.get("name")).startswith(TEST_RULE_PREFIX)
                    and any(_fires(t, source, adapter) for t in rule.get("triggers") or [])})
    if fired:
        return "the owner's rule(s) %s could fire on the event it carries" % fired
    return None


class ForeignMasterUnready(RuntimeError):
    pass


class ForeignMasterError(RuntimeError):
    pass


class ForeignMasterSilent(ForeignMasterError):
    pass


class ForeignMaster:
    MAX_SENDS = 3
    WITNESS_TIMEOUT_S = 3.0
    QUIET_S = 0.7
    MONITOR_ARM_S = 1.5
    CLIENT_TIMEOUT_S = 30
    QUIESCE_TIMEOUT_S = 4.0
    POLL_S = 0.15

    def __init__(self, cfg, api=None):
        self.cfg = cfg
        self.line = cfg.wb_bus - 1
        self.api = api
        self.retries = collections.Counter()
        self.guard = LampGuard.for_config(
            cfg, segment=api.segment_shorts if api is not None else None)
        self.guard.fence = api.guard.fence if api is not None else None

    def _run_client(self, frames):
        remote = "python3 -c %s %s" % (_shq(remote_client_script(self.line)),
                                       _shq(json.dumps(frames)))
        proc = subprocess.run(ssh_argv(self.cfg, remote), capture_output=True, text=True,
                              timeout=FRAME_SETTLE_S * max(len(frames), 1) + SSH_SLACK_S)
        if proc.returncode != 0:
            raise ForeignMasterError(
                "lunatone ws client failed: %s" % proc.stderr.strip()[:300])
        return [json.loads(line) for line in proc.stdout.splitlines() if line]

    def probe(self):
        greet = self._run_client([])[0]
        doc = {"transport": "lunatone-ws", "host": self.cfg.wb_ssh,
               "port": WS_PORT, "greet": greet}
        (Path(self.cfg.state_dir) / "wb_master_controls.json").write_text(
            json.dumps(doc, indent=1, sort_keys=True))
        return greet

    def _forward_counts(self):
        try:
            phy = self.api.diagnostics()["phy_sniffer"]
            return {16: int(phy["forward16"]), 24: int(phy["forward24"]),
                    32: int(phy.get("forward32", 0))}
        except Exception:
            return None

    def _wait_quiet(self, timeout_s):
        deadline = time.monotonic() + timeout_s
        last, since = self._forward_counts(), time.monotonic()
        while time.monotonic() < deadline:
            time.sleep(self.POLL_S)
            now = self._forward_counts()
            if now != last:
                last, since = now, time.monotonic()
            elif time.monotonic() - since >= self.QUIET_S:
                break
        return last

    def _witness(self, before, width):
        deadline = time.monotonic() + self.WITNESS_TIMEOUT_S
        seen = 0
        while time.monotonic() < deadline:
            now = self._forward_counts()
            if now is not None and before is not None:
                seen = now[width] - before[width]
                if seen >= 1:
                    return seen
            time.sleep(self.POLL_S)
        return seen

    def _arm_monitor(self):
        topic = "/wb-dali/%s_bus_%d/bus_monitor" % (self.cfg.wb_device, self.cfg.wb_bus)
        window = int(self.MONITOR_ARM_S + self.CLIENT_TIMEOUT_S + self.WITNESS_TIMEOUT_S + 1)
        remote = "timeout %d mosquitto_sub -v -t %s" % (window, _shq(topic))
        try:
            proc = subprocess.Popen(ssh_argv(self.cfg, remote), stdout=subprocess.PIPE,
                                    stderr=subprocess.DEVNULL, text=True)
        except OSError:
            return None
        time.sleep(self.MONITOR_ARM_S)
        return proc

    def _monitor_verdict(self, monitor, frames):
        if monitor is None:
            return None
        time.sleep(self.WITNESS_TIMEOUT_S)
        out = _stop_monitor(monitor)
        if out is None:
            return None
        lines = out.splitlines()
        return monitor_verdict(lines, frames) if lines else None

    def _delivered(self, monitor, before, peer, frames, width):
        verdict = self._monitor_verdict(monitor, frames)
        if verdict is None:
            return before is None or self._witness(before, width) >= 1, []
        seen, errors, unechoed = verdict
        if seen >= len(frames):
            return True, errors
        if errors or unechoed < len(frames) - seen:
            return False, errors
        return self._peer_witnessed(peer, frames), errors

    def _peer_witnessed(self, peer, frames):
        if peer.offset is None:
            return False
        deadline = time.monotonic() + self.WITNESS_TIMEOUT_S
        while not sniffed(peer.since(), frames):
            if time.monotonic() >= deadline:
                return False
            time.sleep(self.POLL_S)
        return True

    def _send_once(self, frames):
        replies = self._run_client(frames)
        for reply in replies:
            data = reply.get("data") or {}
            if reply.get("type") == "daliMonitor" and data.get("framingError"):
                raise ForeignMasterError("framing error on %s" % data)
        return replies

    @staticmethod
    def _normalize(frames):
        out = []
        for f in frames:
            wide = "bytes" in f
            out.append({
                "bits": f.get("bits", 24 if wide else 16),
                "bytes": list(f["bytes"]) if wide else [f["addr"], f["data"]],
                "send_twice": bool(f.get("send_twice")),
                "wait_answer": bool(f.get("wait_answer")),
            })
        return out

    def _check(self, frames):
        for frame in frames:
            if frame["bits"] == 16:
                write_log.note(None, self.guard.check_frame(*frame["bytes"]))
            else:
                self._check_injection(frame["bytes"])

    def _check_injection(self, raw):
        what = "24-bit frame %s" % "".join("%02X" % b for b in raw)
        if self.guard.read_only:
            raise LampNotAllowed("%s refused: HIL_LAMPS_READ_ONLY=1 forbids a forged input "
                                 "event, which reaches automations the toolkit cannot see "
                                 "(Home Assistant, Node-RED, wb-rules) through the bridge and "
                                 "the WB master" % what)
        if self.api is None:
            raise LampNotAllowed("%s refused: no controller lists the rules it could fire" % what)
        compiled = self.api._req("GET", "rules?format=json").get("rules")
        refusal = injection_refusal(raw, compiled, self.api.adapter)
        if refusal:
            raise LampNotAllowed("%s refused: %s" % (what, refusal))
        write_log.note(None, [write_log.ANY_LAMP])

    def send_frames(self, frames):
        frames = self._normalize(frames)
        self._check(frames)
        if self.api is None or not frames:
            return self._send_once(frames)

        widths = {f["bits"] for f in frames}
        if len(widths) != 1:
            raise ForeignMasterError(
                "a batch mixes frame widths %r; send them separately so each "
                "is witnessed by its own counter" % sorted(widths))
        width = widths.pop()

        expected = len(frames)
        gateway_errors = []
        for attempt in range(self.MAX_SENDS):
            before = self._wait_quiet(self.QUIESCE_TIMEOUT_S)
            monitor = self._arm_monitor()
            peer = PeerLog(_peer_log_path(self.cfg))
            try:
                replies = self._send_once(frames)
            except BaseException:
                if monitor is not None:
                    _stop_monitor(monitor)
                raise
            delivered, gateway_errors = self._delivered(monitor, before, peer, frames, width)
            if delivered:
                return replies
            split = bool(gateway_errors) and all(e.startswith(INTERLEAVED)
                                                 for e in gateway_errors)
            if attempt + 1 >= self.MAX_SENDS:
                raise ForeignMasterSilent(self._undelivered(expected, gateway_errors, peer, split))
            self._count_resend(expected, attempt, split)

    def _undelivered(self, expected, gateway_errors, peer, split):
        if split:
            return ("another master's frames split the %d-frame batch on all %d attempts "
                    "(%s): the bench bus is busy, not the firmware"
                    % (expected, self.MAX_SENDS, "; ".join(gateway_errors[:3])))
        return ("wb-mqtt-dali accepted %d frame(s) over WS and they did not "
                "all reach the wire within %.1fs, over %d attempts%s; %s. "
                "The bench foreign master is jammed, not the firmware — "
                "`systemctl restart wb-mqtt-dali` on %s (STRATEGY.md §2)."
                % (expected, self.WITNESS_TIMEOUT_S, self.MAX_SENDS,
                   "; the WB's own monitor said: %s" % "; ".join(gateway_errors[:3])
                   if gateway_errors else "",
                   peer_note(peer), self.cfg.wb_ssh))

    def _count_resend(self, expected, attempt, split):
        if split:
            self.retries["foreign_unit_interleaved"] += 1
            print("foreign master: another master's frame split a %d-frame batch, "
                  "re-sending (attempt %d/%d)" % (expected, attempt + 2, self.MAX_SENDS))
            return
        self.retries["foreign_master_silent"] += 1
        print("foreign master silent: not all of a %d-frame batch reached the wire, "
              "re-sending (attempt %d/%d)" % (expected, attempt + 2, self.MAX_SENDS))

    def dapc(self, short, level):
        return self.send_frames([{"addr": short << 1, "data": level}])

    def group_dapc(self, group_id, level):
        return self.send_frames([{"addr": 0x80 | (group_id << 1),
                                  "data": level}])

    def broadcast_dapc(self, level):
        return self.send_frames([{"addr": 0xFE, "data": level}])

    def cmd(self, short, opcode, send_twice=False, wait_answer=False):
        return self.send_frames([{"addr": (short << 1) | 1, "data": opcode,
                                  "send_twice": send_twice,
                                  "wait_answer": wait_answer}])

    def raw16(self, addr_byte, data_byte, send_twice=False):
        return self.send_frames([{"addr": addr_byte, "data": data_byte,
                                  "send_twice": send_twice}])

    def raw24(self, byte0, byte1, byte2, send_twice=False):
        return self.send_frames([{"bits": 24,
                                  "bytes": [byte0, byte1, byte2],
                                  "send_twice": send_twice}])

    def event24(self, short, instance, info):
        if not 0 <= short <= 63:
            raise ValueError("short address out of the 103 space: %r" % short)
        if not 0 <= instance <= 31:
            raise ValueError("instance number out of range: %r" % instance)
        if not 0 <= info <= 0x3FF:
            raise ValueError("event info is 10 bits: %r" % info)
        return self.raw24(short << 1,
                          0x80 | (instance << 2) | ((info >> 8) & 0x03),
                          info & 0xFF)

    BUTTON_EVENTS = {
        "release": 0x000,
        "press": 0x001,
        "short_press": 0x002,
        "double_press": 0x005,
        "long_press_start": 0x009,
        "long_press_repeat": 0x00B,
        "long_press_stop": 0x00C,
        "button_free": 0x00E,
        "button_stuck": 0x00F,
    }

    def button24(self, short, instance, event):
        try:
            info = self.BUTTON_EVENTS[event]
        except KeyError:
            raise ValueError(
                "unknown button event %r; Table 2 defines %s"
                % (event, ", ".join(sorted(self.BUTTON_EVENTS)))) from None
        return self.event24(short, instance, info)

    def goto_scene(self, scene_id, addr_byte=0xFF):
        return self.send_frames([{"addr": addr_byte, "data": 0x10 + scene_id}])

    def set_cct(self, short, kelvin):
        mirek = (1_000_000 + kelvin // 2) // kelvin
        target = (short << 1) | 1
        return self.send_units([
            [_dtr(0, mirek & 0xFF), _dtr(1, (mirek >> 8) & 0xFF), _ENABLE_DT8,
             {"addr": target, "data": DT8_SET_TEMPORARY_TC}],
            [_ENABLE_DT8, {"addr": target, "data": DT8_ACTIVATE}],
        ])

    def store_gear_features(self, short, features):
        return self.send_units([
            [_dtr(0, features & 0xFF), _ENABLE_DT8,
             {"addr": (short << 1) | 1, "data": DT8_STORE_GEAR_FEATURES, "send_twice": True}],
        ])

    def send_units(self, units):
        self._check(self._normalize([frame for unit in units for frame in unit]))
        out = []
        for unit in units:
            echo = self.send_frames(unit)
            if isinstance(echo, list):
                out.extend(echo)
        return out

    def set_rgb(self, short, r, g, b):
        target = (short << 1) | 1
        return self.send_units([
            [_dtr(0, RGBWAF_CONTROL_NORMALISED), _ENABLE_DT8,
             {"addr": target, "data": DT8_SET_TEMPORARY_RGBWAF_CONTROL}],
            [_dtr(0, r & 0xFF), _dtr(1, g & 0xFF), _dtr(2, b & 0xFF), _ENABLE_DT8,
             {"addr": target, "data": DT8_SET_TEMPORARY_RGB}],
            [_dtr(0, 0), _dtr(1, 0), _dtr(2, 0), _ENABLE_DT8,
             {"addr": target, "data": DT8_SET_TEMPORARY_WAF}],
            [_ENABLE_DT8, {"addr": target, "data": DT8_ACTIVATE}],
        ])

DTR_ADDRESSES = (0xA3, 0xC3, 0xC5)
_ENABLE_DT8 = {"addr": ENABLE_DEVICE_TYPE, "data": DT8}


def _dtr(index, value):
    return {"addr": DTR_ADDRESSES[index], "data": value}


def _stop_monitor(monitor):
    monitor.terminate()
    try:
        out, _ = monitor.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        monitor.kill()
        out, _ = monitor.communicate()
    return out


def _shq(s):
    return "'" + s.replace("'", "'\\''") + "'"
