from itertools import product
import os
from pathlib import Path
import sys
import subprocess
from tempfile import TemporaryDirectory
from tx_timer import HZ, FW, echoes

import numpy as np

import linked_tx as tx
from release_h100 import as_table, stage_guard, table
from transient import cross, sweep


def rustc(host, *arguments):
    subprocess.run(["rustc", "--edition", "2021", "-O", "--target", host, *arguments], check=True)


def button_library(folder):
    crates = Path(os.environ.get("DB4B_CRATES") or FW.parents[3]/"crates")
    host = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].split()[0]
    core = folder/"libdali2rust_button_core.rlib"
    library = folder/"libbutton.a"
    rustc(host, "--crate-type", "rlib", "--crate-name", "dali2rust_button_core", "-o", core,
          crates/"dali2rust-button-core/src/lib.rs")
    rustc(host, "--crate-type", "staticlib", "--crate-name", "dali2rust_button_ffi", "-o", library,
          "--extern", f"dali2rust_button_core={core}", crates/"dali2rust-button-ffi/src/lib.rs")
    return library


def build_reply(folder):
    program = folder/"reply"
    sources = [FW/f"{name}.c" for name in ("wire", "app_clock", "reply_replay")]
    subprocess.run(["cc","-O2","-DDB4B_DEVICE_PROFILE=1","-DDB4B_EMULATION=1",*sources,button_library(folder),
                    "-o",program],check=True)
    return program


def decode(times):
    lengths = np.diff(times)
    count = np.where(lengths < 600, 1, 2)
    low, high = np.where(count == 1, 366.7, 733.3), np.where(count == 1, 466.7, 933.3)
    margins = np.minimum(lengths - low, high - lengths)
    if not len(lengths) or len(times) % 2 or min(margins) < 0 or sum(count) not in (17, 18):
        raise ValueError("Backward transition count or interval out of range")
    bits = np.repeat(1 - np.arange(len(count)) % 2, count).tolist()
    bits += [0] * (18 - len(bits))
    if bits[:2] != [1, 0] or any(a == b for a, b in zip(bits[::2], bits[1::2])):
        raise ValueError("Manchester violation")
    return int("".join(map(str, bits[2::2])), 2), float(min(margins))


def plan_ticks(binary, delay):
    raw = subprocess.check_output([binary], input=str(int(delay)), text=True)
    ticks = np.fromstring(raw, dtype=int, sep=" ")
    if len(ticks) != 16:
        raise ValueError("Wrong plan")
    return ticks


def strict(times):
    intervals = np.diff(times)
    one = intervals < 600
    margin = np.minimum(intervals - np.where(one, 400, 800), np.where(one, 433.3, 866.7) - intervals)
    return round(float(min(margin)), 5)


def run_reply(case):
    part, temp, bus, phase, binary, raw = case
    x = tx.Trial(part, "adj", temp, bus, 6.2, step=.5e-6)
    if phase >= 0:
        probe = tx.simulate_drive(x, 0, tx.TX + 80e-6)
        first = echoes(probe, phase)[0]
        ticks = plan_ticks(binary, first)
        plan = tx.TX + ticks/HZ
    else:
        plan = raw
    w = tx.simulate_drive(x, 0, .012, plan)
    if phase >= 0 and not np.array_equal(plan_ticks(binary, echoes(w, phase)[0]), ticks):
        raise ValueError("Unstable capture")
    return analyze(x, w, phase, plan)


def analyze(x, w, phase, plan):
    times, up = cross(w["time"], w["v(vbus)"], 8)
    mask = times >= tx.TX-1e-6
    t = times[mask]*1e6
    if len(t) != len(plan) or up[mask][0] or w["time"][-1]*1e6 - t[-1] < 2450:
        raise ValueError(f"{x.case}: incorrect response edges")
    byte, margin = decode(t)
    if byte != 4:
        raise ValueError(f"{x.case}: incorrect byte {byte}")
    return dict(corner=x.part.label, temp_c=x.temp, bus_v=x.bus, phase=phase, byte=byte, transitions=len(t),
                first_delay_us=round(t[0]-1000, 4), margin_us=round(margin, 4), strict_us=strict(t),
                store_v=round(min(w["v(store)"]), 5), rail_v=round(min(w["v(rail)"]), 5))


if __name__ == "__main__":
    stage_guard(Path(__file__).parent)
    rows = table(Path(sys.argv[1]), 16)
    if [int(r["pa1"]) for r in rows] != [1, 0]*8:
        raise ValueError("invalid PA1 sequence")
    plan = [tx.TX + 1e-6*(float(r["bus_us"])-float(rows[0]["bus_us"])) for r in rows]
    with TemporaryDirectory() as folder:
        program = build_reply(Path(folder))
        phases = (-1,) if "--pa1" in sys.argv else (0, 8)
        replicas = product(tx.CORNERS, (-20, 25, 85), (9.5, 16, 22.5), phases, [program], [plan])
        if "--phases" in sys.argv:
            replicas = [(tx.CORNERS[3], -20, 22.5, phase, program, plan) for phase in range(16)]
        results = sweep(run_reply, replicas, 3)
        as_table(Path(sys.argv[2]), results)
        print("strict misses:", sum(r["strict_us"] < 0 for r in results), min(r["strict_us"] for r in results))
