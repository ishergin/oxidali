from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np

from plug import Line, SENSE, WORDS, compile_decoder, firmware, times, trace
from transient import save, sweep


def filter_samples(raw):
    changes = np.flatnonzero(np.diff(raw)) + 1
    run = np.r_[0, changes, len(raw)]
    valid = run[:-1][np.diff(run) >= 6] + 5
    indices = np.searchsorted(valid, np.arange(len(raw)), side="right")
    return np.r_[True, raw[valid]][indices]


def replay(binary, bits, wave, span, phase, threshold):
    ticks = span * 512 / 1e6
    t = wave["time"] * 1e6
    shots = np.arange(phase / ticks, t[-1], 16 / ticks)
    levels = filter_samples(np.interp(shots, t, wave[SENSE]) >= threshold)
    grid = np.arange(int(t[-1]))
    pos = np.searchsorted(shots, grid, side="right")
    samples = (48 + np.r_[True, levels][pos].astype(np.uint8)).tobytes()
    result = firmware(binary, samples)
    return [(n, w) for _, n, w in result.frames] == [(bits, WORDS[bits])] and not result.result[1]


def simulate(args):
    binary, bits, powered, kind = args
    at = times(bits)[5]
    wave = trace(Line(powered=powered), kind, at, bits, 0.25e-6)
    rows = []
    for span, threshold in product((7400, 8192, 8800), (6.5, 8, 9.5)):
        good = sum(int(replay(binary, bits, wave, span, phase, threshold)) for phase in range(16))
        rows.append(dict(case=f"{bits}_{int(powered)}_{kind}_{span}_{threshold}", bits=bits,
                         charged=int(powered), contact=kind, at_us=at, span=span, threshold=threshold, decoded=good))
    return rows


if __name__ == "__main__":
    with TemporaryDirectory() as root:
        binary = Path(root) / "rx"
        compile_decoder(binary, prefiltered=True)
        cases = product([binary], WORDS, (False, True), ("once", "bounce"))
        rows = [r for group in sweep(simulate, cases, 3) for r in group]
        save("contact_phase", rows)
        print("Decoded", sum(r["decoded"] for r in rows), "of", 16*len(rows))
        assert all(r["decoded"] == 16 for r in rows)
