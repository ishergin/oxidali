"""Compare a repeating DALI half-bit against the project's 2018 screen."""

import csv
from pathlib import Path
import re
import sys
import tempfile

from tx import deck, spice


def circuit(old, params):
    sim = deck(params).split("* Independent")[0]
    sim = sim.replace("416u 1200u", "416.647u 833.334u")
    if old:
        for a, b in [
            ("33k", "1meg"),
            ("3.9k", "180k"),
            ("protected 3.3", "protected 4.7"),
            ("22p", "100p"),
            ("4m*", "1.736m*"),
        ]:
            sim = sim.replace(a, b)
    return (
        sim
        + """.options method=gear reltol=.0002
.control
tran .12u 1420u
set wr_singlescale
wrdata wave.txt v(bus) v(rx) v(g)
quit
.endc
.end
"""
    )


def cross(data, level, direction, index=1, start=0):
    prev = data[0]
    for item in data[1:]:
        a = direction * (prev[index] - level)
        b = direction * (item[index] - level)
        if a < 0 <= b and item[0] >= start:
            return 1e6 * (prev[0] - a / (b - a) * (item[0] - prev[0]))
        prev = item
    raise ValueError((level, direction, index))


def duration(data, lower, upper):
    f = cross(data, lower, -1) - cross(data, upper, -1)
    r = cross(data, upper, 1) - cross(data, lower, 1)
    return round(f, 3), round(r, 3)


def inspect(data, supply, legacy):
    hi = data[0][1]
    sample = min(data, key=lambda x: abs(x[0] - 0.00044))
    low = sample[1]
    metrics = [round(low, 4), round(sample[3], 4)]
    if low > 4.5:
        return metrics + [""] * 10 + [False]
    swing = hi - low
    minimum = duration(data, low + 0.1 * swing, low + 0.9 * swing)
    maximum = duration(data, 4.5, 11.5 if supply >= 12 else supply - 0.5)
    a, b, c = cross(data, 8, -1), cross(data, 8, 1), cross(data, 8, -1, start=0.0008)
    trip = 3.3 * (5 / 16 if legacy else 91 / 421)
    rx = cross(data, trip, -1, 2), cross(data, trip, 1, 2)
    times = [a - 30, b - 446.667, b - a, c - b, rx[0] - a, rx[1] - b]
    ok = (supply != 20.5 or min(minimum) >= 3) and max(maximum) <= 15
    ok &= min(b - a, c - b) >= 400 and max(b - a, c - b) <= 433.3
    return metrics + list(minimum) + list(maximum) + [round(v, 3) for v in times] + [ok]


def cases():
    for vt in (1.2, 1.85, 2.5):
        for drive in (3.3, 3, 2.7):
            yield (
                "legacy",
                dict(
                    vgtest=4.5,
                    drive=drive,
                    cgs="10486p",
                    cds="13p",
                    cgd="25p",
                    ext=0,
                    rg=4700,
                    vth=vt,
                    ron=0.110,
                ),
            )
    for vt, gd in [(1.5, 35), (2, 40), (2.5, 130)]:
        for drive in (5, 4.6):
            extra = dict(vgtest=4, ron=0.069) if drive < 5 else {}
            yield "DB4", dict(drive=drive, cgd=f"{gd}p", vth=vt, **extra)
    for vt, gd in [(0.5, 45), (0.85, 45), (1.2, 133)]:
        for drive in (3.3, 2.7):
            yield (
                "SPN_6n8",
                dict(
                    vgtest=2.5,
                    drive=drive,
                    cgs="7255p",
                    cds="35p",
                    cgd=f"{gd}p",
                    ext=0,
                    rg=1800,
                    vth=vt,
                    ron=0.095,
                ),
            )


def capture(sim, work):
    path = Path(work) / "wave.txt"
    path.write_text("")
    spice(sim, work)
    wave = [list(map(float, line.split())) for line in path.read_text().splitlines()]
    assert wave[-1][0] > 0.0014199
    return wave


def run():
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        (
            "variant drive_V model_vth_V cgd bus_V current_A cable_nF low_V gate_V "
            "fall_90_10_us rise_10_90_us fall_window_us rise_window_us "
            "fall_8_delay_us rise_8_delay_us low_us high_us rx_fall_lag_us "
            "rx_rise_lag_us screening_pass"
        ).split()
    )
    with tempfile.TemporaryDirectory() as work:
        for name, params in cases():
            for hi, current, cap in [
                (20.5, 0.25, 10),
                (16, 0.25, 10),
                (12, 0.05, 40),
                (10, 0.25, 10),
            ]:
                p = dict(params, hi=hi, ilim=current, cline=f"{cap}n")
                old = name == "legacy"
                wave = capture(circuit(old, p), work)
                out.writerow(
                    [
                        name,
                        p["drive"],
                        p["vth"],
                        p["cgd"],
                        hi,
                        current,
                        cap,
                        *inspect(wave, hi, old),
                    ]
                )


if __name__ == "__main__":
    run()
