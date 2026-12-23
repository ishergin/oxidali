import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import numpy as np
import linked_tx as tx
from transient import cross, sweep, save

HZ = 4194304
FW = Path(__file__).resolve().parents[1] / "firmware"


def compile_plan(path):
    sources = [FW / f"{name}.c" for name in ("plan_replay", "wire", "app_clock")]
    subprocess.run([os.getenv("CC", "cc"), "-std=c11", "-DDB4B_EMULATION=1", "-O2", "-Wall",
                    "-Wextra", "-Werror", *sources, "-o", path], check=True)


def schedule(path, delays):
    echo = np.broadcast_to(delays, (46,))
    text = " ".join(str(int(v)) for v in echo)
    out = subprocess.check_output([path], input=text, text=True)
    return np.array(list(map(int, out.split())))


def echoes(wave, phase):
    sel = wave["time"] >= tx.TX - 10e-6
    times, up = cross(wave["time"][sel], wave["v(rxo)"][sel], 1.65)
    assert len(up) and np.array_equal(up, np.arange(len(up)) % 2 == 1)
    raw = (times - tx.TX) * HZ
    return 16 * np.ceil((raw - phase) / 16).astype(int) + phase + 5 * 16


def execute(case):
    path, x, phase = case
    probe = tx.simulate_drive(x, 0, tx.TX + 80e-6)
    first = echoes(probe, phase)[0]
    ticks = schedule(path, first)
    wave = tx.simulate_drive(x, 0, tx.END + 0.0026, tx.TX + ticks / HZ)
    delays = echoes(wave, phase) - ticks
    assert min(delays) >= 0 and np.array_equal(ticks, schedule(path, delays))
    sel = wave["time"] >= tx.TX - 10e-6
    timing = tx.intervals(x, wave["time"][sel], wave["v(vbus)"][sel], 0)
    return dict(case=x.case + f"_p{phase}", phase=phase, initial_v=x.initial, first_capture=int(first),
                last_tick=int(ticks[-1]), max_echo_us=max(delays) * 1e6 / HZ, **timing)


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        plan = Path(folder) / "scheduler"
        compile_plan(plan)
        cases = [(plan, tx.Trial(tx.CORNERS[3], "adj", -20, 22.5, volts, step=0.5e-6), phase)
                 for volts in (6, 6.1) for phase in range(16)]
        rows = sweep(execute, cases, 2)
        save("tx_timer", rows)
        assert all(r["edges_ok"] and r["margin_us"] > 0 for r in rows)
