import argparse
from dataclasses import dataclass, replace
from itertools import product
import os
import subprocess
import sys
from importlib import import_module
from tempfile import TemporaryDirectory
from pathlib import Path

import numpy as np

from netlist import swap
import run
from inrush_screen import PROFILES, parameters, protection_model
from transient import cross, save, simulate, sweep

FW = run.HERE.parent / "firmware"
sys.path.insert(0, str(FW))
replay_code = import_module("spice_replay")
manchester, firmware, START = replay_code.manchester, replay_code.firmware, replay_code.START

WORDS = {8: 0x5A, 16: 0x01A0, 24: 0x008002}
TAP = "v(remote)"
J1 = "v(vbus)"
SENSE = "v(sense)"


@dataclass(frozen=True)
class Line:
    name: str = "typ"
    length: float = 10
    ma: float = 250
    nf: float = 10
    v: float = 16
    ns: float = 50
    profile: str = "current"
    sections: int = 6
    temp: int = 25
    powered: bool = False

    def label(self):
        return f"{self.name}_{self.length}m_{self.ma}mA_{self.nf}n_{self.v}V_{self.ns}ns_{self.profile}_{self.sections}_{self.temp}"


def feeder(line):
    count = line.sections
    dist = line.length / count
    nodes = [f"n_{i}" for i in range(count)] + ["tap"]
    lines = [
        f"Bfeed pb n_0 I=min({line.ma}m,max(0,({line.v}-v(n_0,pb))/2+2m))",
        "Bbias tap pb I=2m*min(1,max(v(tap,pb)/5,0))",
    ]
    for i, (p, n) in enumerate(zip(nodes, nodes[1:])):
        lines.extend([f"R{i}a {p} m_{i} {0.0256 * dist}", f"L{i}a m_{i} {n} {0.60 * dist}u", f"Rd{i} m_{i} {n} 500"])
    for i, n in enumerate(nodes):
        cap = 69 * dist * (0.5 if n in ("tap", "n_0") else 1)
        lines.append(f"C{i}a {n} pb {cap}p ic={line.v}")
    lines.extend(
        [
            f"Clump tap pb {line.nf}n ic={line.v}",
            "Eremote remote 0 tap pb 1",
            "Rrx remote sense 38k",
            f"Crx sense 0 22p ic={line.v}",
        ]
    )
    return "\n".join(lines) + "\n"


def contact(line, at, kind):
    changes = [(at, 1)]
    if kind == "open":
        changes = []
    if kind == "bounce":
        changes.extend((at + dt, s) for dt, s in [(16, 0), (50, 1), (220, 0), (760, 1)])
    previous = 0
    points = ["0 0"]
    for t, next_value in changes:
        points.append(f"{t:.9f}u {previous}")
        for frac in (0.02, 0.06, 0.12, 0.2, 0.35, 0.5, 0.75, 1):
            value = previous + frac * (next_value - previous)
            points.append(f"{t + frac * line.ns * 0.001:.9f}u {value}")
        previous = next_value
    return f"""Vclose ctrl 0 PWL({" ".join(points)})
Ltail tap tip 200n
Rdamp tap tip 200
Cgap tip jack 2p
Bplug tip jack I=v(tip,jack)*(1p+v(ctrl)^3/.35)
"""


def remote_tx(line, bits):
    if not bits:
        return ""
    points = ["0 30"]
    for t, low in manchester(WORDS[bits], bits):
        a, b = (line.v, 2) if low else (2, line.v)
        points.extend(
            [
                f"{t - 0.1:.6f}u {30 if low else a}",
                f"{t:.6f}u {a}",
                f"{t + line.v - 2:.6f}u {b}",
                f"{t + line.v - 1.9:.6f}u {2 if low else 30}",
            ]
        )
    return f"""Vtarget target 0 PWL({" ".join(points)})
Bpeer tap pb I=max(0,(v(tap,pb)-v(target))/2)
"""


def trace(line, kind="once", at=1, bits=0, step=None):
    profile = PROFILES[line.profile]
    net = protection_model((run.HERE / "board.inc").read_text(), profile)
    output = "Ractive 0 s1 9.6" if line.powered else "Coutput s1 0 6p"
    net = swap(net, "Rout drv s1 {rdrv}", output)
    deck = net + feeder(line) + contact(line, at, kind) + remote_tx(line, bits)
    deck += f".temp {line.temp}\n" + run.OPTS
    if kind == "short":
        deck += f"Verr err 0 PULSE(0 1 {at}u 1u 1u 80u 1)\nBerr tap pb I=v(err)*v(tap,pb)/8\n"
    end = (START + 2 * (bits + 1) * 416.7 + 3000) * 1e-6 if bits else 16e-6
    return simulate(
        parameters(profile, warm=line.powered),
        deck,
        [J1, TAP, SENSE, "v(draw)", "v(rect)"],
        end,
        step or (2e-6 if bits else 1e-9),
    )


def duration(t, v, limit):
    changes = cross(t, v, limit)[0]
    times = np.r_[t[0], changes, t[-1]]
    return max(np.diff(times)[int(v[0] >= limit) :: 2], default=0)


def idle(case):
    line, step = case
    w = trace(line, step=step)
    t = w["time"]
    selected = t >= 1e-6
    t, jack, tap, draw = [a[selected] for a in [t, w[J1], w[TAP], w["v(draw)"]]]
    t10, t90 = [cross(t, jack, level * line.v)[0][0] for level in [0.1, 0.9]]
    outside = np.flatnonzero(abs(jack - line.v) > 0.1 * line.v)
    return dict(
        case=f"{line.label()}_{step:g}",
        length_m=line.length,
        source_ma=line.ma,
        local_nf=line.nf,
        bus_v=line.v,
        contact_ns=line.ns,
        profile=line.profile,
        sections=line.sections,
        step_ns=step * 1e9,
        temp_c=line.temp,
        rise_ns=(t90 - t10) * 1e9,
        to90_ns=(t90 - 1e-6) * 1e9,
        settle_ns=(t[outside[-1] + 1] - 1e-6) * 1e9 if outside[-1] + 1 < len(t) else "",
        peak_v=max(jack),
        rect_peak_v=max(w["v(rect)"]),
        min_tap_v=min(tap),
        under8_us=duration(t, tap, 8) * 1e6,
        peak_ma=max(draw) * 1000,
        charge_nc=np.trapezoid(draw, t) * 1e9,
    )


def lines():
    for length, nf, ma, ns in product([1, 10, 100, 300], [0.1, 10, 100], [50, 250], [5, 50, 1000]):
        yield Line(length=length, nf=nf, ma=ma, ns=ns), 1e-9
    for v, profile, t in product([10, 16, 22.5], ["current", "upper"], [-20, 25, 85]):
        if (v, profile, t) != (16, "current", 25):
            yield Line(v=v, profile=profile, temp=t), 1e-9
    for length, nf, n, step in product([1, 10, 300], [0.1, 10], [6, 12, 24], [0.25e-9]):
        yield Line(length=length, nf=nf, sections=n), step


SOURCES = (
    Line(),
    Line("short_run", length=1, nf=100),
    Line("long", length=300, nf=10, ma=50, sections=12),
    Line("light", nf=0.1, ma=50, profile="upper"),
    Line("sparse", nf=0.1, ma=5, profile="upper"),
    Line("starved", nf=0.1, ma=2.25, profile="upper"),
    Line("low", v=10, nf=10, ma=50),
    Line("high", v=22.5, length=100, nf=10),
)


def times(bits):
    edges = manchester(WORDS[bits], bits)
    fall, rise = edges[0][0], edges[1][0]
    mid = edges[len(edges) // 2][0]
    last = edges[-1][0]
    return [
        fall - 200,
        fall,
        fall + 6,
        fall + 180,
        rise - 5,
        rise + 6,
        rise + 16,
        rise + 150,
        mid - 2,
        mid + 7,
        mid + 215,
        last + 5,
        last + 200,
    ]


def inspect(binary, w, bits):
    t = w["time"] * 1e6
    times = np.arange(0, int(t[-1]))
    sampled = np.interp(times, t, w[SENSE])
    result = []
    for threshold in (6.5, 8, 9.5):
        samples = (48 + (sampled >= threshold).astype(np.uint8)).tobytes()
        rx = firmware(binary, samples)
        ok = [(n, word) for _, n, word in rx.frames] == [(bits, WORDS[bits])] and rx.result[1] == 0
        result.append(int(ok))
    return result


def explain(w, bits):
    times = cross(w["time"], w[TAP], 8)[0] * 1e6
    targets = np.array([t for t, _ in manchester(WORDS[bits], bits)])
    if len(times) != len(targets):
        return len(times) - len(targets), ""
    mask = np.diff(targets) < 600
    durations = np.diff(times)
    margins = np.minimum(durations - np.where(mask, 400, 800), np.where(mask, 433.3, 866.7) - durations)
    return 0, min(margins)


def replay(case):
    binary, line, bits, kind, at, step = case
    w = trace(line, kind, at, bits, step)
    t = w["time"] * 1e6
    sel = (t >= at) & (t <= at + 150)
    extra, margin = explain(w, bits)
    ok = inspect(binary, w, bits)
    return dict(
        case=f"{line.name}_{bits}_{kind}_{at:.2f}_{step:g}",
        line=line.name,
        bits=bits,
        contact=kind,
        at_us=at,
        step_us=step * 1e6,
        baseline_ok=0,
        decoded_ok=ok[1],
        ok_6v5=ok[0],
        ok_9v5=ok[2],
        tap_min_v=w[TAP][sel].min(),
        tap_max_v=w[TAP][sel].max(),
        extra_crossings=extra,
        margin_us=margin,
    )


def experiments(binary):
    for line, bits in product(SOURCES, [16, 24]):
        yield binary, line, bits, "open", START, 2e-6
        for kind, at in product(["once", "bounce"], times(bits)):
            yield binary, line, bits, kind, at, 2e-6
    for bits in [16, 24]:
        yield binary, SOURCES[0], bits, "short", START - 200, 2e-6
    for line, bits, at in product([SOURCES[0], SOURCES[4], SOURCES[5]], [16, 24], [START + 416.7 + 16, START - 200]):
        yield binary, line, bits, "once", at, 0.25e-6


def reserves(binary):
    for ma, nf in product([2.25, 2.5, 3, 4, 5, 10], [0.1, 10, 100]):
        line = Line(f"reserve_{ma}_{nf}", ma=ma, nf=nf, profile="upper")
        yield binary, line, 24, "open", START, 2e-6
        for kind, at in product(["once", "bounce"], times(24)[::2]):
            yield binary, line, 24, kind, at, 2e-6
    for line in SOURCES:
        yield binary, line, 8, "open", START, 2e-6
        for kind, at in product(["once", "bounce"], times(8)):
            yield binary, line, 8, kind, at, 2e-6


def reconnects(binary):
    for source, bits in product(SOURCES, WORDS):
        line = replace(source, powered=True)
        yield binary, line, bits, "open", START, 2e-6
        for kind, at in product(["once", "bounce"], times(bits)[::2]):
            yield binary, line, bits, kind, at, 2e-6


def compile_decoder(binary, prefiltered=False):
    subprocess.run(
        [
            os.environ.get("CC", "cc"),
            "-std=c11",
            "-O2",
            "-DREPLAY_STEP_US=1",
            *(["-DREPLAY_FILTER_US=0"] if prefiltered else []),
            FW / "replay.c",
            FW / "wire.c",
            "-o",
            binary,
        ],
        check=True,
    )


def frames(jobs, scenarios=experiments, name="plug_frames"):
    with TemporaryDirectory() as path:
        binary = Path(path) / "decoder"
        compile_decoder(binary)
        rows = sweep(replay, list(scenarios(binary)), jobs)
    baseline = {(x["line"], x["bits"]): x for x in rows if x["contact"] == "open"}
    for row in rows:
        control = baseline[row["line"], row["bits"]]
        row["baseline_ok"] = control["decoded_ok"]
        for k in ("decoded_ok", "ok_6v5", "ok_9v5"):
            row["lost_" + k] = int(control[k] and not row[k])
    save(name, rows)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--idle", action="store_true")
    p.add_argument("--reserve", action="store_true")
    p.add_argument("--reconnect", action="store_true")
    args = p.parse_args()
    if args.idle:
        save("plug_edges", sweep(idle, list(lines()), args.jobs))
    elif args.reconnect:
        frames(args.jobs, reconnects, "plug_reconnect")
    elif args.reserve:
        frames(args.jobs, reserves, "plug_reserve")
    else:
        frames(args.jobs)
