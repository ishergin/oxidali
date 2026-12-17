"""Re-run the selected corners with real timer quantization or a frequency error."""

import csv

from multiprocessing import Pool
from pathlib import Path
import sys
import tempfile

from edges import inspect, capture, circuit


def run_case(arg):
    line, row, label, lo, high = arg
    hi = float(row["bus_V"])
    drive = float(row["drive_V"])
    p = dict(
        hi=hi,
        drive=drive,
        vth=row["vth_V"],
        cgd=row["cgd_pF"] + "p",
        rg=row["r8_ohms"],
        ext=row["c14_pF"] + "p",
        cgs=str(int(row["c33_pF"]) + 510) + "p",
    )
    if hi == 12:
        p.update(ilim=0.05, cline="40n")
    if drive < 5:
        p.update(vgtest=4, ron=0.069)
    new = f"{lo - 0.02:.6f}u {lo + high:.6f}u"
    sim = circuit(False, p).replace("416.647u 833.334u", new)
    assert new in sim
    with tempfile.TemporaryDirectory() as work:
        m = inspect(capture(sim, work), hi, False)
    return [line, label, round(lo, 5), round(high, 5), m[8], m[9], m[-1]]


def inputs():
    with Path(__file__).with_name("corners.csv").open() as src:
        for line, row in enumerate(csv.DictReader(src), 2):
            for label, low, high in [
                ("symmetric", 417, 417),
                ("fixture", 416, 417),
                ("fast1pct", 416 / 1.01, 417 / 1.01),
                ("slow1pct", 416 / 0.99, 417 / 0.99),
            ]:
                yield line, row, label, low, high


if __name__ == "__main__":
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        (
            "corners_csv_line timer command_low_us command_high_us "
            "bus_low_us bus_high_us screening_pass"
        ).split()
    )
    with Pool(3) as pool:
        out.writerows(pool.imap(run_case, inputs()))
