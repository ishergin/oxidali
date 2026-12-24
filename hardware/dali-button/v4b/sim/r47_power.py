import argparse
from itertools import product
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import h100_load
import h100_reserve as reserve
import h100_traffic as traffic
from release_h100 import as_table
import tx95_power as load

HERE = Path(__file__).resolve().parent
OHMS = (100, 68)
EFF = (*reserve.EFFICIENCIES, .70, .75, .80, .85)
CORNERS = {"nominal": (6.8, 40, .45, 1), "lossy": (5.44, 25, .35, 2), "light": (8.16, 53, .55, .5)}


def steady(case):
    ohms, current, eff, profile = case
    half = 433.3 if profile == "query32" else traffic.HALF_US
    v, seconds, frames = traffic.measure(profile, current, half, reserve.STEP_US, reserve.FRAMES, eff, r47=ohms)
    store, rail, start = v["rx_store"], v["rx_rail"], reserve.start_volts()
    return dict(r47=ohms, profile=profile, frames=frames, seconds=round(seconds, 6), load_ma=current, eff=eff,
                store_v=store, rail_v=rail, start_v=start, verdict=reserve.verdict(store, rail, start))


def wave(profile, extra):
    folder = load.DATA / profile
    clock = json.loads((folder / "run.json").read_text())["clock_hz"]
    record = load.read(folder)
    start = record.busy.start - 150
    stop = record.busy.start + h100_load.OBSERVED_MS
    events = [(ms / 1000, 0, load.estimate(record.bins[ms], clock / 1000) + extra) for ms in range(start, stop)]
    for ms, (bits, word) in zip(record.frames_ms, h100_load.PEERS, strict=True):
        events.extend((ms / 1000 + i * 333.4e-6, 1, q) for i, q in traffic.edges(bits, word))
    events.extend((t, 2, q) for t, q in record.drive)
    events.append((stop / 1000, 0, 0))
    origin = start / 1000
    previous = origin
    state = [0., 0, 0]
    for t, k, value in sorted(events):
        if t > previous:
            yield (t - origin, .4 if state[1] or state[2] else 9.5, state[2], state[0] / 1000)
        state[k] = value
        previous = t


def run(binary, mode, ns, corner, inputs, series=()):
    inductance, cap, threshold, factor = CORNERS[corner]
    header = (mode, ns * 1e-9, inductance * 1e-6, cap * 1e-6, threshold, factor, *inputs)
    data = "".join(" ".join(map(str, row)) + "\n" for row in (header, *series))
    result = subprocess.run([binary], input=data, capture_output=True, text=True, timeout=180, check=True)
    return {k: float(v) for k, v in (pair.split("=") for pair in result.stdout.strip().split(","))}


def fixed_cases():
    yield from product((6,), reserve.LOADS_MA, CORNERS, (5,))
    yield from product((5.8, 6.2), (.8, 1.4), ("nominal",), (5,))
    yield from product((6,), (.8, 1.4), ("nominal",), (20, 10, 2))
    yield from product((12,), (1., 1.5, 3., 6.), ("nominal",), (5, 20))


def fixed(binary):
    for vin, current, corner, step in fixed_cases():
        result = run(binary, "fixed", step, corner, (vin, current / 1000))
        yield dict(vin=vin, load_ma=current, corner=corner, ns=step, **result)


def replay(binary):
    cases = product(OHMS, load.PROFILES, (0., .2), ("nominal",))
    stress = product(OHMS, ("low",), (0., .2), ("lossy",))
    for ohms, profile, extra, corner in (*cases, *stress):
        events = list(wave(profile, extra))
        first = next(t for (t, *_), (_, _, drive, _) in zip(events, events[1:]) if drive)
        last = max(t for t, _, drive, _ in events if drive)
        charge = traffic.power.lt_current(120, "minimum")
        result = run(binary, "bus", 10, corner, (ohms, charge, .150, first, last), events)
        yield dict(r47=ohms, profile=profile, extra_ma=extra, corner=corner, **result)


def run_table(folder, task):
    folder.mkdir(exist_ok=True, parents=True)
    if task in ("minimum", "query32"):
        eff = EFF if task == "minimum" else (.5, .75, .85)
        cases = product(OHMS, reserve.LOADS_MA, eff, (task,))
        return as_table(folder / f"{task}.csv", list(map(steady, cases)))
    with TemporaryDirectory() as workspace:
        binary = Path(workspace) / "r47"
        subprocess.run(["clang++", "-O3", "-std=c++17", "-Wall", "-Wextra",
                        HERE / "r47_switch.cpp", "-o", binary], check=True)
        rows = fixed(binary) if task == "fixed" else replay(binary)
        as_table(folder / f"{task}.csv", list(rows))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("tasks", nargs="+", choices=("fixed", "replay", "minimum", "query32"))
    args = parser.parse_args()
    for job in args.tasks:
        print(job, flush=True)
        run_table(args.out, job)
