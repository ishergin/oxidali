from itertools import product
from pathlib import Path
import sys

from fault_screen import restore_model
from hvcheck import charge_path
from power_sweep import execute, power_params
from release_h100 import as_table
import run
from transient import sweep


def deck(case, *, r47=100, initial=None):
    temp, cap, step = case
    params = run.BASE | power_params("adj_120r")
    if initial is None:
        initial = 24.1041 if temp == 85 else 22.7345
    params.update(vst0=initial, vcb0=0, bvt=34.4, cstore=f"{cap}u")
    body = restore_model(charge_path(r47), True) + run.bus(10 if temp == 85 else 16, "10n")
    body += f"Vcommand cmd 0 0\nVload load 0 .60m\n.temp {temp}\n.tran {step}u 3 0 {step}u uic\n"
    for key, limit in (("early", 21.03/.96), ("nom", 21), ("late", 20.97/1.04)):
        body += f".meas tran {key} when v(store)={limit} fall=1\n"
    body += ".meas tran fast find v(store) at=.95\n.meas tran rail min v(rail) from=.001 to=3\n"
    return f"release_{temp}_{cap}_{step}", params, body


def measure(case, *, r47=100, initial=None):
    temp, cap, step = case
    trial = deck(case, r47=r47, initial=initial)
    v = {k:float(val) for _,k,val in execute(trial)}
    if not (0 < v["early"] < v["nom"] < v["late"] and v["rail"] > 3):
        raise ValueError(v)
    return dict(temp_c=temp, bus_v=10 if temp == 85 else 16, initial_v=trial[1]["vst0"],
                uf=cap, step_us=step, store_950ms_v=v["fast"], rail_min_v=v["rail"],
                early_s=v["early"], nominal_s=v["nom"], late_s=v["late"])


if __name__ == "__main__":
    cases = product((85,-20), (88,128), (100,250))
    as_table(Path(sys.argv[1]), sweep(measure, cases, 2))
