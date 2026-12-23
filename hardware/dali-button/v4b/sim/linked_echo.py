import argparse
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np

from linked_tx import waveform, CORNERS, Trial, commands, TX, intervals
from plug import firmware, compile_decoder
from transient import save, sweep


def evaluate(case):
    binary, edges, x = case
    first = edges[0][0]
    w = waveform(x)
    expected = [(first + round((t - TX) * 1e6), q) for t, q in commands(x.word, w["offset"])]
    select = w["time"] >= TX - 10e-6
    times = intervals(x, w["time"][select], w["v(vbus)"][select], w["offset"])
    rx = np.interp(np.arange(120000) - first, w["time"] * 1e6 - TX * 1e6, w["v(rxo)"], left=3.3)
    rx[: first - 200] = 3.3
    samples = (48 + (rx >= 1.65).astype(np.uint8)).tobytes()
    tx = firmware(binary, samples, "tx")
    observer = firmware(binary, samples)
    valid = [(n, word) for _, n, word in observer.frames] == [(24, x.word)] and not observer.result[1]
    return dict(
        case=x.case,
        temp_c=x.temp,
        source_ma=x.source * 1000,
        bus_v=x.bus,
        corner=x.part.label,
        leakage_ua=x.leakage,
        margin_us=times["margin_us"],
        same_drive=int(tx.drive == expected),
        offset_us=w["offset"],
        sent=tx.result[2],
        collisions=tx.result[3],
        faults=tx.result[5],
        observed=int(valid),
    )


def trials():
    for p, t, v in product(CORNERS, [-20, 25, 85], [9.5, 10, 16, 22.5]):
        yield Trial(p, "adj", t, v, 6.10, step=0.5e-6)
    for t, v in product([-20, 85], [9.5, 10, 16, 22.5]):
        yield Trial(CORNERS[0], "adj", t, v, 6.5, step=0.25e-6, source=0.05)
    for v in [9.5, 10, 16]:
        yield Trial(CORNERS[0], "adj", 85, v, 6.5, step=0.5e-6, leakage=1, tag="leak")


def run(jobs):
    with TemporaryDirectory() as path:
        binary = Path(path) / "decoder"
        compile_decoder(binary)
        drive = firmware(binary, b"1" * 120000, "ideal").drive
        save("linked_echo", sweep(evaluate, [(binary, drive, x) for x in trials()], jobs))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--jobs", type=int, default=5)
    run(p.parse_args().jobs)
