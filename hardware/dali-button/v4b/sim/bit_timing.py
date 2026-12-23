import csv
import math
import sys
from concurrent.futures import ThreadPoolExecutor

import run


def transitions(half, trim):
    edges = []
    previous = 0
    values = [x for bit in "11011001" for x in (int(bit), 1 - int(bit))]
    for index, level in enumerate(values):
        if level != previous:
            edges.append((index, level, run.T0 + (half * index + trim * (1 - level)) * 1e-6))
            previous = level
    return edges


def deck(case, half, trim):
    edges = transitions(half, trim)
    head = case["body"].split("Vdrv")[0]
    body = head + run.drv([t for _, _, t in edges], case.get("driver", 5)) + run.OPTS + ".tran .2u 7.6m uic\n"
    for i, (_, low, _) in enumerate(edges):
        direction = "fall" if low else "rise"
        body += f".meas tran edge{i} when v(vbus)=8 {direction}={i // 2 + 1} td=300u\n"
    return dict(case, name=f"pulse_{half}_{trim}_" + case["name"], body=body), edges


def check(inputs):
    case, half, trim = inputs
    circuit, edges = deck(case, half, trim)
    data = run.run_deck(run.write_deck(circuit))
    if data["_aborted"]:
        raise RuntimeError(circuit["name"])
    durations = {key: [] for key in ("low1", "high1", "low2", "high2")}
    margin = math.inf
    for i, ((a, low, _), (b, _, _)) in enumerate(zip(edges, edges[1:])):
        width = (data[f"edge{i + 1}"] - data[f"edge{i}"]) * 1e6
        durations[("low" if low else "high") + str(b - a)].append(width)
        lo, hi = (400, 433.3) if b - a == 1 else (800, 866.7)
        margin = min(margin, width - lo, hi - width)
    bounds = {f"{k}_{op.__name__}": round(op(ws), 3) for k, ws in durations.items() for op in (min, max)}
    return dict(case=case["name"], half_us=half, release_delay_us=trim, **bounds, margin_us=round(margin, 3))


def corners():
    for case in run.signal_cases():
        if case["name"].startswith("tx_"):
            yield case
    for volts in (12, 20.5, 22.5):
        for drive in (4.25, 4.75, 4.8, 5):
            case = run.tx_case(f"weak_{volts}V_{drive}V", volts, "100n", vth=2.7, rdrv=120, cc="100n", rf=3.465)
            yield dict(case, driver=drive)


if __name__ == "__main__":
    run.OUT.mkdir(exist_ok=True)
    cases = [
        (case, h, t)
        for case in corners()
        for h, t in ((416, 0), (417, 0), (417, 4), (417, 5), (417, 6), (417, 8), (417, 9))
    ]
    with ThreadPoolExecutor(4) as pool:
        output = None
        for row in pool.map(check, cases):
            if not output:
                output = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                output.writeheader()
            output.writerow(row)
