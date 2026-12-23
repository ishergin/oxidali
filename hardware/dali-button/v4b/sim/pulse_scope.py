import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from functools import partial
from itertools import product
from pathlib import Path

import numpy as np

import pulse_review as pulse


def curve(w, test, channel):
    t = w["time"] * 1e6
    voltage = w.get("v(uin)", w["v(rect)"]) - w["v(chg)"]
    current = abs(w["i(vif)"])
    power = test.rf * current ** 2
    drain = -w["v(src)"]
    conduction = abs(w[channel])
    return dict(us=t, u1=voltage, f1=current, f1_w=power, vds=drain, id=conduction,
                q2_w=np.maximum(drain * conduction, 0), vgs=w["v(hvg)"] - w["v(src)"])


def write_curve(folder, test, w, channel):
    vectors = curve(w, test, channel)
    path = folder / f"{test.source}-{test.ohms}-{test.variant}.csv"
    points = np.column_stack(list(vectors.values()))
    np.savetxt(path, points, fmt="%.10g", delimiter=",", header=",".join(vectors), comments="")


def evaluate(folder, case):
    name, rs, src = case
    test = pulse.Stress(name, src, ohms=rs, step_ns=2)
    row = pulse.stress(test, partial(write_curve, folder))
    path = folder / f"{src}-{rs}-{name}.csv"
    data = np.loadtxt(path, delimiter=",", skiprows=1)
    t, p = data[:, 0], data[:, 3]
    pk = p.argmax()
    low, high = np.searchsorted(t, [t[pk] - .5, t[pk] + .5])
    return row | dict(f1_floor_1us_w=p[max(0, low - 1):high + 1].min())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("folder", type=Path)
    p.add_argument("--narrow-only", action="store_true")
    args = p.parse_args()
    args.folder.mkdir(parents=True, exist_ok=True)
    variants = ("H100",) if args.narrow_only else (*pulse.MAIN, "D24", "H100")
    cases = product(variants, (2, 42), ("combo", "legacy"))
    with ThreadPoolExecutor(2) as pool:
        rows = list(pool.map(partial(evaluate, args.folder), cases))
    if args.narrow_only:
        with (args.folder / "scope.csv").open() as stream:
            rows = [r for r in csv.DictReader(stream) if r["variant"] != "H100"] + rows
    with (args.folder / "scope.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    main()
