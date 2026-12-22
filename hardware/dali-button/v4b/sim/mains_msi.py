import argparse
from concurrent.futures import ThreadPoolExecutor
from itertools import product

import mains
import run
from transient import save


def evaluate(case):
    warm, rms, phase, bus, seconds, clamp = case
    trial = mains.Trial(f"adj_{run.R2}r", warm, rms, phase, seconds, bus, load=".60m")
    if clamp:
        from protection_study import evaluate_recovery
        return dict(load_ma=0.60, **evaluate_recovery(trial, True, 3600))
    return dict(load_ma=0.60, **mains.evaluate(trial))


def simulate(seconds, clamp):
    cases = [(False, 230, 180, 16, seconds, clamp), (True, 253, 0, 10, seconds, clamp)]
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(evaluate, cases))
    stem = "clamp_msi" if clamp else "mains_msi"
    save(stem if seconds == 1 else stem + "_60s", results)
    for row in results:
        assert row["rx_errors"] == 0 and row["rail_recovered"] >= 3
        assert row["tx_low"] <= 4.5 and row["tx_high"] >= 9.5


def residual():
    trials = [mains.Trial(f"adj_{run.R2}r", True, 253, 0, 0.1, volts, residual=True, capacitance=cap, load=".60m")
              for cap, volts in product(("88u", "114.6u"), (10, 16))]
    with ThreadPoolExecutor(2) as pool:
        rows = [dict(load_ma=0.6, **x) for x in pool.map(mains.evaluate, trials)]
    save("residual_msi", rows)
    for row in rows:
        assert 0 < row["allow_early"] < row["store_ready"] < row["allow_late"] < 9
        assert row["rx_errors"] == 0 and row["rail_recovered"] >= 3


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--seconds", type=int, choices=(1, 60), default=1)
    cli.add_argument("--clamp", action="store_true")
    cli.add_argument("--residual", action="store_true")
    args = cli.parse_args()
    if args.residual:
        if args.clamp or args.seconds != 1:
            cli.error("residual is a separate test")
        residual()
    else:
        simulate(args.seconds, args.clamp)
