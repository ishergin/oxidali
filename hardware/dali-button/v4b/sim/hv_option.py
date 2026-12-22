from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import current_budget
import inrush_screen
import protection_study
import receiver_margin
import run
from transient import save, sweep

HV = dict(rleg="300k", rn="43k", rdet="300k")


def sense(case):
    return receiver_margin.divider(case, leg=300000, sense_r=43000)


def trip(case):
    params = run.BASE | case["params"] | HV
    body = case["body"].replace("{rf}", str(params["rf"]))
    with TemporaryDirectory() as temp:
        deck = Path(temp) / "slow.cir"
        values = " ".join(f"{k}={v}" for k, v in params.items())
        board = (run.HERE / "board.inc").read_text()
        deck.write_text(f"HV option\n.param {values}\n{board}\n{body}.end\n")
        m = run.run_deck(deck)
    return dict(case=case["name"], v_trip=m["v_trip"], i_tvs_run=m["i_tvs_run"])


def startup(case):
    ramp, sign, temp, local = case
    name, params, deck = current_budget.terminal_case((run.R2, temp, ramp, "cold", sign, 22.5))
    if local:
        deck = protection_study.local_clamp(deck)
    raw = inrush_screen.execute((name, params | HV, deck))
    m = {k:float(v) for _, k, v in raw}
    assert m["kcl_error"] < 1e-6
    return dict(case=f"{name}_{local}", local_clamp=int(local), ramp_us=ramp, temp_c=temp,
                sign=sign, peak_ma=m["j1_peak"] * 1000, late_ma=m["late"] * 1000)


if __name__ == "__main__":
    cases = product([-20, 25, 85], [-1, 1], [6.5, 9.5], [-1, 1], [-1, 1], [0, 160, 320])
    save("hv_sense", sweep(sense, cases, 2))
    save("hv_trip", sweep(trip, [c for c in run.cases() if c["name"].startswith("slow_overvoltage")], 2))
    ramps = product([30, 50], [-1, 1], [-20, 85], [False, True])
    save("hv_start", sweep(startup, ramps, 2))
