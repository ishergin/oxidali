from itertools import product

from current_budget import terminal_case
from inrush_screen import execute
from protection_study import local_clamp
from transient import save, sweep


def evaluate(args):
    r2, cap, ramp, temp, sign = args
    label, params, deck = terminal_case((r2, temp, ramp, "cold", sign, 22.5))
    params["crect"] = cap
    raw = execute((label, params, local_clamp(deck)))
    v = {k: float(value) for _, k, value in raw}
    if v["kcl_error"] > 1e-6:
        raise ValueError(label)
    return dict(case=f"{label}_{cap}", r2=r2, c1=cap, temp_c=temp, sign=sign, ramp_us=ramp,
                peak_ma=1000*v["j1_peak"], edge_ma=1000*v["edge_peak"], late_ma=1000*v["late"],
                store_peak_v=v["store_peak"])


if __name__ == "__main__":
    variants = product([120, 130], ["1n", "2.2n"], [10, 30, 50], [-20, 85], [-1, 1])
    save("startup_options", sweep(evaluate, variants, 2))
