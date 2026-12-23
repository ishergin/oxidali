import csv
import math
from pathlib import Path

import run

HERE = Path(__file__).parent
CUTOFF_ROWS = 156


def rows(name, count):
    with (HERE / name).open() as stream:
        data = list(csv.DictReader(stream))
    if len(data) != count:
        raise ValueError(f"{name} expected {count}, got {len(data)}")
    return data


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def check_recovery(file, r):
    name = r["case"]
    check(f"_{run.R2}r_" in name, "wrong recovery charge setting")
    x = {k: float(v) for k, v in r.items() if k not in ("case", "local")}
    check(all(map(math.isfinite, x.values())), name)
    check(x["vds2"] < 950 and x["u1"] < 40 and x["store_pk"] < 28, name)
    check(max(x["vgs1"], x["vgs2"]) < 20 and x["late_vgs"] < 2.5, name)
    check(x["rail_recovered"] >= 3 and x["gate_recovered"] >= 4.75, name)
    check(x["tx_low"] <= 4.5 and x["tx_high"] >= 9.5, name)
    check(x["rx_errors"] == 0 and x["released"] > 2.3, name)
    if file.startswith("clamp"):
        check(r["local"] == "True", name)
    if "_msi" in file:
        check(x["load_ma"] == 0.6 and name.startswith("adj_"), name)
    if file.startswith("residual"):
        check(6 <= x["store_pre"] < 21 and 0 < x["store_ready"] < 9, name)
        if "_msi" in file:
            check(0 < x["allow_early"] < x["store_ready"] < x["allow_late"] < 9, name)
    else:
        duration = 1 if file == "mains_msi.csv" else 60
        check(f"_{duration}s_" in name and name.endswith(f"_{run.BASE['rs']}ohm"), name)


def recovery():
    runs = [("mains.csv", 4), ("residual.csv", 8), ("mains_msi.csv", 2), ("mains_msi_60s.csv", 2)]
    runs.extend([("residual_msi.csv", 4), ("clamp_msi_60s.csv", 2)])
    for file, count in runs:
        trials = rows(file, count)
        check(len({r["case"] for r in trials}) == count, file)
        for r in trials:
            check_recovery(file, r)
        print(file, count, "intact-model and forced echo screens passed")


def pulse():
    cases = rows("cutoff.csv", CUTOFF_ROWS)
    values = []
    for r in (0.56, run.BASE["rs"]):
        subset = [x for x in cases if float(x["ohm"]) == r]
        check(len(subset) == CUTOFF_ROWS // 2, "cutoff source comparison")
        values.append([max(float(x[k]) for x in subset) for k in ("p_q2", "e_q2")])
    check(all(a > b for a, b in zip(*values)), "cutoff stress regression")
    print(f"cutoff.csv {CUTOFF_ROWS} comparisons, Q2 peak W and energy J", values)


def negative_controls(data):
    cases = {r["case"]: r for r in data}
    check(len(cases) == len(data), "duplicate timing control")
    for name in ("weak_20.5V_4.25V", "weak_22.5V_4.25V", "tx_22.5_100n_vth2.7"):
        check(float(cases[name]["old_margin_us"]) < 0, name)
    check(float(cases["tx_12_10n_vth1.2"]["old_margin_us"]) > 0, "nominal reference")
    check(all(math.isfinite(float(r[k])) for r in data for k in ("margin_us", "old_margin_us")), "invalid timing")
    print("Fixed-offset controls below zero", sum(float(x["old_margin_us"]) < 0 for x in data))


def timing():
    data = rows("bit_feedback.csv", 33)
    negative_controls(data)
    for prefix in ("tx_", "weak_"):
        group = [x for x in data if x["case"].startswith(prefix)]
        print(prefix, "adaptive release minimum margin, us", min(float(x["margin_us"]) for x in group))
    return any(float(x["margin_us"]) < 0 for x in data)


def budget():
    candidates = rows("current_budget.csv", 108)
    selected = [r for r in candidates if int(r["r2"]) == run.R2]
    check(len(selected) == 60, "R2 temperature coverage")
    check({int(r["polarity"]) for r in selected} == {-1, 1}, "both input polarities")
    check({float(r["bus_v"]) for r in selected} == {9.5, 16, 22.5}, "terminal voltage sweep")
    controlled = [r for r in selected if int(r["ramp_us"]) >= 30]
    for r in selected:
        peak = float(r["peak_ma"])
        check(peak >= max(float(r[k]) for k in ("late_ma", "edge_ma")) - 1e-5, r["case"])
        check(math.isclose(peak + float(r["headroom_ma"]), run.BUDGET_MA), r["case"])
    check(any(float(r["headroom_ma"]) < 0 for r in selected if int(r["ramp_us"]) == 10), "fast ramp controls")
    worst = max(controlled, key=lambda r: float(r["peak_ma"]))
    print("J1 controlled ramps, worst case", worst["case"], "mA", worst["peak_ma"])
    return float(worst["headroom_ma"]) < 0


def startup():
    data = rows("inrush_results.csv", 4850)
    peaks = {r["case"]: float(r["value"]) * 1000 for r in data if r["quantity"] == "j1_peak"}
    for key in ("controlled_upper_warm5ms_50us", "warm5ms_upper_30us"):
        check(peaks[key] <= run.BUDGET_MA, key)
    print("J1 upper cold 1 us, mA", round(peaks["cold_upper_1us"], 3))
    return peaks["cold_upper_1us"] > run.BUDGET_MA


if __name__ == "__main__":
    recovery()
    pulse()
    violations = (timing(), budget(), startup())
    if any(violations):
        print("HOLD. Open electrical limits. See service.md and inrush_review.md.")
        raise SystemExit(1)
