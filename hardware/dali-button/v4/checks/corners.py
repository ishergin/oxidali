"""Deliberately combine component tolerances and different effective Cgd."""

import csv
from itertools import product
from multiprocessing import Pool
import sys
import tempfile

from edges import inspect, capture, circuit
from tx import test


def check(case):
    hi, drive, vt, cgd, rs, cd, cs = case
    limit, cable = (0.05, 40) if hi == 12 else (0.25, 10)
    p = dict(
        hi=hi,
        drive=drive,
        vth=vt,
        cgd=f"{cgd}p",
        cline=f"{cable}n",
        ilim=limit,
        rg=rs,
        cgs=f"{510 + cs}p",
        ext=f"{cd}p",
    )
    if drive < 5:
        p.update(vgtest=4, ron=0.069)
    with tempfile.TemporaryDirectory() as work:
        m = inspect(capture(circuit(False, p), work), hi, False)
    bump = test(dict(p, hi=22.5))[3]
    return [*case, *m[2:6], *m[8:10], bump, m[-1], bump < 1.5]


def run():
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        (
            "bus_V drive_V vth_V cgd_pF r8_ohms c14_pF c33_pF "
            "fall_90_10_us rise_10_90_us fall_window_us rise_window_us low_us high_us "
            "kick_at22V5_V timing_screen kick_below_min_threshold"
        ).split()
    )
    cases = product(
        (12, 20.5),
        (4.6, 5),
        (1.5, 2.5),
        (35, 130),
        (2970, 3030),
        (198, 242),
        (4230, 5170),
    )
    with Pool(3) as pool:
        out.writerows(pool.imap(check, cases))


if __name__ == "__main__":
    run()
