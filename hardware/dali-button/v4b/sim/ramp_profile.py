from itertools import product

import numpy as np
import current_budget
from inrush_screen import CONTACT
from run import BUDGET_MA, OPTS, R2
from transient import save, simulate, sweep

PROBES = "v(pa) v(pb) v(draw) i(vharvest) i(vc1) i(vit) i(vmovcap) v(gate2) v(kcl)".split()
PARTS = {"previous": "2.2n", "nominal_c1": "220p", "upper_c1": "231p"}


def duration(t, y):
    a, b = y[:-1] - BUDGET_MA, y[1:] - BUDGET_MA
    fraction = np.divide(-a, b - a, out=np.zeros_like(a), where=a != b).clip(0, 1)
    weights = np.where(a > 0, np.where(b > 0, 1, fraction), np.where(b > 0, 1 - fraction, 0))
    return float(np.dot(np.diff(t), weights))


def run_case(case):
    name, late, step_ns = case
    _, params, source = current_budget.terminal_case((R2, 85, 30, "cold", -1, 22.5))
    params["crect"] = PARTS[name]
    if name == "previous":
        params.update(rn="47k", rleg="330k", rdet="330k")
    net = source.split(".tran ")[0] + OPTS + ".temp 85\n"
    w = simulate(params, net, PROBES, 0.006 if late else 150e-6, step_ns * 1e-9)
    assert np.max(np.abs(w["v(kcl)"])) < 1e-6
    t = (w["time"] - CONTACT) * 1e6
    voltage = w["v(pb)"] - w["v(pa)"]
    current = w["v(draw)"] * 1000
    start = np.searchsorted(t, 1000 if late else 0)
    i = start + current[start:].argmax()
    rise = np.diff(np.interp([2.25, 20.25], voltage, t))[0]
    values = [1000 * abs(w[f"i(v{part})"][i]) for part in ("harvest", "c1", "it", "movcap")]
    row = dict(case=f"{name}_{'late' if late else 'early'}_{step_ns}ns", c1=PARTS[name], step_ns=step_ns,
               peak_ma=current[i], peak_us=t[i], over_3ma_us=duration(t[start:], current[start:]),
               rise_10_90_us=rise, gate_v=w["v(gate2)"][i], harvest_ma=values[0], c1_ma=values[1],
               tvs_ma=values[2], mov_ma=values[3])
    points = np.linspace(1000, 4000, 1501) if late else np.linspace(0, 50, 1001)
    return row, np.array([points, np.interp(points, t, current), np.interp(points, t, voltage)])


def main():
    cases = product(PARTS, [False], [10, 2])
    late = product(PARTS, [True], [250, 100])
    results = sweep(run_case, [*cases, *late], 2)
    save("ramp_profile", [r for r, _ in results])
    traces = {}
    for row, curve in results:
        key = row["case"].rsplit("_", 1)[0]
        if key in traces:
            assert abs(row["peak_ma"] - traces[key][0]["peak_ma"]) < 0.005
        traces[key] = row, curve
    rows = []
    for window in ("early", "late"):
        old, new = [traces[name + "_" + window][1] for name in ("previous", "upper_c1")]
        rows.extend(dict(window=window, us=t, previous_ma=a, revised_ma=b, revised_j1_v=v)
                    for t, a, b, v in zip(old[0], old[1], new[1], new[2], strict=True))
    save("ramp_trace", rows)


if __name__ == "__main__":
    main()
