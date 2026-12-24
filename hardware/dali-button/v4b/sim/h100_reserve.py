import argparse
from itertools import product
from pathlib import Path
import re

import h100_traffic as traffic
from release_h100 import as_table
from transient import sweep

STORE = Path(__file__).resolve().parents[4] / "crates/dali2rust-button-link/src/store.rs"
LOADS_MA = (.6, .8, 1., 1.1, 1.2, 1.4)
EFFICIENCIES = (.5, .65)
RAIL_MIN_V = 3
FRAMES = 256
STEP_US = 100


def start_volts():
    return int(re.search(r"STORE_TX_START_MV: u16 = ([\d_]+);", STORE.read_text()).group(1)) / 1000


def verdict(store, rail, start):
    if rail < RAIL_MIN_V:
        return "COLLAPSE"
    return "ok" if store >= start else "FAIL"


def evaluate(case):
    load, efficiency = case
    values, _, _ = traffic.measure("minimum", load, traffic.HALF_US, STEP_US, FRAMES, efficiency)
    store, rail, start = values["rx_store"], values["rx_rail"], start_volts()
    return dict(volts=9.5, efficiency=efficiency, load_ma=load, store_v=store, rail_v=rail, start_v=start,
                verdict=verdict(store, rail, start))


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("output", type=Path)
    cli.add_argument("--jobs", type=int, default=2)
    args = cli.parse_args()
    rows = sweep(evaluate, product(LOADS_MA, EFFICIENCIES), args.jobs)
    as_table(args.output, rows)
    print(sum(row["verdict"] == "FAIL" for row in rows), "dips below the TX start threshold with stable 3V3,",
          sum(row["verdict"] == "COLLAPSE" for row in rows), "rail collapses in", len(rows), "cases")
