from itertools import product
from pathlib import Path
import sys

import power_sweep as power
from h100_traffic import HALF_US, signal
from release_h100 import as_table
from transient import sweep


def cold(case):
    profile, voltage, cap, load = case
    iset = power.lt_current(120, "minimum")
    params = power.power_params("adj_120r")
    params.update(iset=iset, loss=3+100*iset, eff=.5, leak="45u", cstore=f"{cap}u")
    bus = signal(profile, 43, HALF_US, .002, voltage)[0] if profile != "idle" else "Vsignal signal 0 0\n"
    deck = power.storage_model() + bus + f"Vservice service 0 PWL(0 0 1m {voltage})\nVload load 0 {load}m\n"
    deck += "Voutage outage 0 0\nVcommand cmd 0 0\n.tran 20u 1.45 0 20u uic\n"
    deck += ".meas tran power_up when v(rail)=3 rise=1\n.meas tran tx_gate when v(store)=6 rise=1\n"
    deck += ".meas tran high min v(rail) from=1.2 to=1.45\n.meas tran store min v(store) from=1.2 to=1.45\n"
    return profile, params, deck


def evaluate(case):
    profile, volts, cap, load = case
    data = {key:float(val) for _,key,val in power.execute(cold(case))}
    if not {"power_up", "high", "store"}.issubset(data):
        raise ValueError(data)
    return dict(profile=profile, bus_v=volts, uf=cap, load_ma=load, rail_3v_ms=1000*data["power_up"],
                store_6v_ms=round(1000*data["tx_gate"],3) if "tx_gate" in data else "",
                late_rail_min_v=data["high"], late_store_min_v=data["store"])


if __name__ == "__main__":
    cases=product(("idle","p2","query24"), (9.5,10), (88,128), (.6,.8))
    as_table(Path(sys.argv[1]), sweep(evaluate,cases,2))
