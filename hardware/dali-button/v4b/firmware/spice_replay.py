import argparse
import bisect
import csv
import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
SIM = HERE.parent / "sim"
sys.path.insert(0, str(SIM))
sys.dont_write_bytecode = True
from run import BASE, OPTS
import host_tools

STEP = 8
START = 4096
HALF = 416.7
PEER_ON = 1
PEER_OFF = 0
BUS_EDGE_V = 8
PAD_EDGE_V = 1.65
TX_IDLE, TX_BITS, TX_BREAK = 0, 1, 3


@dataclass
class Wave:
    t: list
    bus: list
    pad: list

    def samples(self, phase=0, limit=None):
        result = bytearray()
        i = 0
        for t in range(phase, min(int(self.t[-1]) + 1, limit or 2**32), STEP):
            while i + 1 < len(self.t) and self.t[i + 1] <= t:
                i += 1
            result.append(49 if self.pad[i] >= PAD_EDGE_V else 48)
        return bytes(result)


@dataclass
class Replay:
    drive: list
    states: list
    frames: list
    result: tuple


def manchester(word, bits):
    old, lines = 0, []
    values = [1] + [word >> i & 1 for i in range(bits - 1, -1, -1)]
    for i, low in enumerate(v for bit in values for v in (bit, 1 - bit)):
        if old != low:
            lines.append((START + i * HALF, low))
            old = low
    if old:
        lines.append((START + 2 * len(values) * HALF, PEER_OFF))
    return lines


def add_noise(edges, level, pulse):
    after = next(t + 120 for t, old in edges if old != level)
    return sorted(edges + [(after, level), (after + pulse, 1 - level)])


def pwl(edges, amplitude):
    values, old = ["0 0"], 0
    for t, new in edges:
        values += [f"{t:.4f}u {old * amplitude}", f"{t + 0.020:.4f}u {new * amplitude}"]
        old = new
    return "PWL(" + " ".join(values) + ")"


def deck(peer, drive, end, reverse, low_bus):
    hi = 10 if low_bus else 16
    params = dict(BASE, vcb0=min(9.5, hi - 1.5), vst0=min(13, hi - 4))
    row = " ".join(f"{k}={v}" for k, v in params.items())
    p, n = ("pb", "pa") if reverse else ("pa", "pb")
    step = 2 if end > 40000 else 0.5
    return f"""DB4B digital replay
.param {row}
.include "{SIM / 'board_h100.inc'}"
Bfeed {n} {p} I=min(0.25,max(0,({hi}-v({p},{n}))/2))
Cline {p} {n} 100n ic={hi}
Vpeer ctl 0 {pwl(peer, 5)}
Sforeign pa pb ctl 0 foreign
.model foreign sw vt=2.5 vh=0.1 ron=10 roff=1g
Vdrv drv 0 {pwl(drive, 5)}
{OPTS}
.tran {step}u {end}u 0 {step}u uic
.control
set wr_singlescale
set numdgt=12
run
wrdata waveform.dat v({p},{n}) v(rxo)
quit
.endc
.end
"""


def spice(work, peer, drive, end, reverse=False, low_bus=False):
    (work / "replay.cir").write_text(deck(peer, drive, end, reverse, low_bus))
    res = subprocess.run(["ngspice", "-b", "replay.cir"], cwd=work, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, text=True, timeout=30, check=True)
    if "aborted" in res.stdout.lower():
        raise RuntimeError(res.stdout)
    rows = [tuple(map(float, line.split())) for line in (work / "waveform.dat").read_text().splitlines()]
    t, bus, pad = (list(x) for x in zip(*rows))
    if t[-1] * 1e6 < end - 1:
        raise RuntimeError("ngspice stopped before the requested end")
    return Wave([v * 1e6 for v in t], bus, pad)


def firmware(binary, samples, mode="rx", phase=0, step=1):
    lines = subprocess.run([binary, mode, str(phase), str(step)], input=samples,
                           stdout=subprocess.PIPE, check=True).stdout.decode().splitlines()
    groups = {}
    for record in csv.reader(lines):
        groups.setdefault(record[0], []).append(record[1:])
    drive = [tuple(map(int, row)) for row in groups.get("drive", [])]
    states = [tuple(map(int, row)) for row in groups.get("state", [])]
    frames = [(int(t), int(bits), int(word, 16)) for t, bits, word in groups.get("frame", [])]
    return Replay(drive, states, frames, tuple(map(int, groups["result"][0])))


def sampled(binary, samples, mode="rx", phase=0):
    return firmware(binary, samples, mode, phase, STEP)


def crossings(wave, channel, threshold):
    result = []
    for i, (a, b) in enumerate(zip(channel, channel[1:])):
        if (a < threshold) == (b < threshold):
            continue
        t1, t2 = wave.t[i:i + 2]
        result.append((t1 + (t2 - t1) * (threshold - a) / (b - a), int(b < threshold)))
    return result


def match_edges(expected, actual):
    for t, low in expected:
        near = [a - t for a, v in actual if v == low and abs(a - t) < 64]
        if not near:
            raise ValueError(f"missing edge near {t:.3f}us")
        yield min(near, key=abs)


def metrics(expected, wave):
    bus = crossings(wave, wave.bus, BUS_EDGE_V)
    pad = crossings(wave, wave.pad, PAD_EDGE_V)
    delays_bus = list(match_edges(expected, bus))
    delays_pad = list(match_edges(expected, pad))
    skew = [p - b for p, b in zip(delays_pad, delays_bus)]
    widths = [b - a for a, b in zip(delays_pad, delays_pad[1:])]
    return {"pad_minus_bus_min_us": round(min(skew), 3), "pad_minus_bus_max_us": round(max(skew), 3),
            "pa0_width_error_min_us": round(min(widths), 3), "pa0_width_error_max_us": round(max(widths), 3)}


def samples_table(binary, wave, bits, word, reject):
    rows = [sampled(binary, wave.samples(phase), phase=phase) for phase in range(0, STEP, 2)]
    for r in rows:
        if reject:
            assert not r.frames and r.result[1] > 0, r
        else:
            assert [(n, data) for _, n, data in r.frames] == [(bits, word)], r
            assert r.result[1] == 0, r
    return {"phase_runs": len(rows), "frames": sum(r.result[0] for r in rows),
            "rx_errors": sum(r.result[1] for r in rows)}


def rx_cases(work, binary):
    for bits, word in [(16, 0x01A0), (24, 0x008C02), (32, 0x0FFB0500)]:
        nominal = manchester(word, bits)
        for reverse in (False, True):
            for name, level, width in [("nominal", 0, 0), ("noise_low_12us", 1, 12),
                                       ("noise_high_12us", 0, 12), ("noise_low_64us", 1, 64)]:
                peer = add_noise(nominal, level, width) if width else nominal
                wave = spice(work, peer, [], nominal[-1][0] + 6000, reverse)
                row = {"kind": "rx", "case": name, "polarity": "reverse" if reverse else "direct",
                       "bits": bits, "word": f"0x{word:0{bits // 4}X}", "bus_voltage_v": 16,
                       "charge_current_setpoint": BASE["iset"], "return_shunt_ohm": BASE["rs"]}
                row.update(samples_table(binary, wave, bits, word, width == 64))
                row.update(metrics(nominal, wave))
                yield row, wave, peer


def project_retry(capture, template):
    starts = [t for t, state in capture.states if state == TX_BITS]
    if len(starts) != 2 or capture.result[2]:
        return capture.drive
    retry = starts[1]
    delta = retry - template[0][0]
    return [edge for edge in capture.drive if edge[0] < retry] + [(t + delta, v) for t, v in template]


def converge(work, binary, peer, template, end, reverse, low_bus):
    drive = template
    for i in range(1, 9):
        wave = spice(work, peer, drive, end, reverse, low_bus)
        capture = sampled(binary, wave.samples(), mode="tx")
        if os.environ.get("DB4B_REPLAY_DEBUG"):
            print(i, capture.result, capture.drive[:9], capture.states[:12], file=sys.stderr, flush=True)
        if capture.drive == drive:
            return i, wave, capture
        drive = project_retry(capture, template)
    raise RuntimeError("TX/RX feedback did not converge")


def collision_case(work, binary, name, peer, seed, end, *, foreign_word=None, reverse=False, low_bus=False):
    steps, wave, result = converge(work, binary, peer, seed, end, reverse, low_bus)
    _, _, sent, collisions, recovered, faults, yielded = result.result
    assert (sent, collisions, faults, yielded) == (1, 1, 0, int(foreign_word is not None)), (name, result.result)
    first, retry = (t for t, state in result.states if state == TX_BITS)
    decisions = [(t, state) for t, state in result.states if first < t < retry]
    decision, state = next((t, state) for t, state in decisions if state == (TX_IDLE if yielded else TX_BREAK))
    break_us = 0 if yielded else next(t for t, _ in decisions if t > decision) - decision
    pad = crossings(wave, wave.pad, PAD_EDGE_V)
    bus = crossings(wave, wave.bus, BUS_EDGE_V)
    recovery = retry - max(t for t, low in pad if t < retry and not low)
    if name == "peer_releases":
        assert recovered == 1 and 4000 <= recovery <= 4600
    else:
        assert recovered == 0 and 16300 <= recovery <= 17700
    observer = sampled(binary, wave.samples())
    expected = [(24, 0x8002)] if foreign_word is None else [(16, foreign_word), (24, 0x8002)]
    assert [(bits, word) for _, bits, word in observer.frames] == expected, observer.frames
    prior = [t for t, _ in pad if t < decision]
    bus_edges = [t for t, _ in bus if t < decision]
    row = {"kind": "collision", "case": name, "polarity": "reverse" if reverse else "direct",
           "bus_voltage_v": 10 if low_bus else 16, "charge_current_setpoint": BASE["iset"],
           "return_shunt_ohm": BASE["rs"], "feedback_iterations": steps,
           "tx_collisions": collisions, "tx_yielded": yielded, "tx_recovered": recovered, "tx_sent": sent,
           "observer_frames": observer.result[0], "break_us": break_us, "idle_before_retry_us": round(recovery, 3),
           "pad_interval_before_decision_us": round(prior[-1] - prior[-2], 3),
           "bus_interval_before_decision_us": round(bus_edges[-1] - bus_edges[-2], 3)}
    if yielded:
        assert 400 <= row["bus_interval_before_decision_us"] <= 433.3, row
    else:
        assert 1200 <= break_us <= 1400
    return row, wave, result.drive, (decision - 1000, retry + 850)


def collision_cases(work, binary):
    end = 138000
    ideal = sampled(binary, b"1" * (end // STEP), mode="ideal")
    assert ideal.result[2] == 1
    first = ideal.drive[0][0]
    start = first + 624
    for name, release in [("peer_releases", first + 1040), ("peer_holds", first + 3896)]:
        yield collision_case(work, binary, name, [(start, 1), (release, 0)], ideal.drive, end)
    word = 0xA1A0
    peer = [(t + first - START, low) for t, low in manchester(word, 16)]
    for reverse, low_bus in [(False, False), (True, True)]:
        independent = sampled(binary, spice(work, peer, [], first + 18000, reverse, low_bus).samples())
        assert [(bits, data) for _, bits, data in independent.frames] == [(16, word)]
        yield collision_case(work, binary, "same_start_different_frame", peer, ideal.drive, end,
                             foreign_word=word, reverse=reverse, low_bus=low_bus)


def polyline(wave, channel, a, b, y, amplitude):
    start = max(0, bisect.bisect_left(wave.t, a) - 1)
    end = bisect.bisect_right(wave.t, b)
    stride = max(1, (end - start) // 1700)
    coordinates = ((92 + (wave.t[i] - a) * 808 / (b - a), y - channel[i] * 20 / amplitude)
                   for i in range(start, end, stride))
    return " ".join(f"{x:.1f},{v:.1f}" for x, v in coordinates)


def graph_panel(title, wave, drive, a, b, index):
    y = 67 + index * 207
    x = lambda t: 92 + (t - a) * 808 / (b - a)
    commands = [0] * len(wave.t)
    index = 0
    level = 0
    for i, t in enumerate(wave.t):
        if index < len(drive) and t >= drive[index][0]:
            level = drive[index][1]
            index += 1
        commands[i] = level
    tags = [f'<text x="92" y="{y}" font-size="18" font-weight="700">{title}</text>']
    for name, channel, v, color, offset in [("Bus (V)", wave.bus, 16, "#2956a6", 49),
                                           ("PA0 (V)", wave.pad, 3.3, "#067253", 86),
                                           ("Control", commands, 1, "#a43e20", 123)]:
        tags.append(f'<text x="16" y="{y+offset-2}">{name}</text>')
        tags.append(f'<path d="M92 {y+offset}H900" stroke="#c6ced9"/>')
        points = polyline(wave, channel, a, b, y + offset, v)
        tags.append(f'<polyline points="{points}" stroke="{color}" stroke-width="2" fill="none"/>')
    for i in range(5):
        t = a + i * (b - a) / 4
        tags.append(f'<text x="{x(t)-18:.1f}" y="{y+153}">{t/1000:.2f}</text>')
    tags.append(f'<text x="470" y="{y+174}">Time (ms)</text>')
    return tags


def graph(path, panels):
    h = 92 + 207 * len(panels)
    parts = [f'<svg xmlns="http://www.w3.org/2000/svg" width="926" height="{h}" viewBox="0 0 926 {h}">',
             '<rect width="100%" height="100%" fill="white"/>',
             '<g font-family="system-ui,sans-serif" font-size="12" fill="#15233b">',
             '<text x="16" y="27" font-size="22" font-weight="700">DB4B firmware and analog replay</text>']
    for i, (title, wave, drive, view) in enumerate(panels):
        parts.extend(graph_panel(title, wave, drive, *view, i))
    path.write_text("\n".join(parts + ["</g>", "</svg>"]) + "\n")


def run(work, out):
    binary = work / "fw-replay"
    host_tools.place("decoder", binary)
    rows, panels = [], []
    for row, wave, peer in rx_cases(work, binary):
        rows.append(row)
        if row["polarity"] == "direct" and row["bits"] == 16 and row["case"] == "noise_low_12us":
            panels.append(("16-bit receive with 12 µs disturbance", wave, peer, (4000, 6200)))
    for row, wave, drive, view in collision_cases(work, binary):
        rows.append(row)
        label = {
            "peer_releases": "Peer releases during break",
            "peer_holds": "Peer holds the bus beyond break",
            "same_start_different_frame": "Same start preserves both frames",
        }[row["case"]]
        if row["polarity"] == "direct":
            panels.append((label, wave, drive, view))
    for item in rows:
        item["sample_step_us"] = STEP
    keys = list(dict.fromkeys(key for row in rows for key in row))
    with (out / "spice-replay.csv").open("w") as handle:
        writer = csv.DictWriter(handle, keys, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    graph(out / "spice-replay.svg", panels)
    print(f"PASS {len(rows)} ngspice scenarios and {sum(r.get('phase_runs', 0) for r in rows)} receive phase runs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--step-us", type=int, choices=(1,8), default=8)
    parser.add_argument("--out", type=Path, default=HERE)
    args = parser.parse_args()
    STEP = args.step_us
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp).resolve(), args.out.resolve())
