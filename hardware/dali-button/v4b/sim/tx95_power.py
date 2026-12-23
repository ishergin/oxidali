from itertools import product
from pathlib import Path
import json
import sys

import numpy as np

from h100_load import measurements, port, power, read
from release_h100 import as_table
from transient import sweep
from tx95 import C2_LEAK_UA

PROFILES = ("low","nominal","high","low-margin")
DATA = Path(__file__).resolve().parent/"clock_h100"
ACTIVE = 1.0
SLEEP = .28
BOARD = .08
ADC_MA = .07


def estimate(row,ticks):
    cycles = sum(float(row[k]) for k in ("foreground","timer_irq","reference_irq","wire_service"))
    cpu = SLEEP + (ACTIVE-SLEEP)*min(1,cycles/ticks)
    adc = ADC_MA*min(1,float(row["adc_powered_ticks"])/ticks)
    return cpu+adc+BOARD


def scenario(case):
    name, extra, efficiency = case
    data = DATA/name
    clock = json.loads((data/"run.json").read_text())["clock_hz"]
    bins, drive = read(data)
    loads = np.array([estimate(row,clock/1000) + extra for row in bins])
    model = power.storage_model() + port(loads,drive,0)
    params = power.power_params("adj_120r")
    iset = power.lt_current(120,"minimum")
    params.update(iset=iset,loss=3+100*iset,eff=efficiency,leak=f"{C2_LEAK_UA}u")
    result = {k:float(v) for _,k,v in power.execute(("replay",params,measurements(model,drive)))}
    if not {"store_min","store_tx_min","store_tx","run_min","rail_min"}.issubset(result):
        raise ValueError("incomplete replay")
    return dict(profile=name,extra_ma=extra,eff=efficiency,mean_ma=round(loads[995:1140].mean(),5),
                peak_ma=round(max(loads),5),**result)


if __name__=="__main__":
    as_table(Path(sys.argv[1]),sweep(scenario,product(PROFILES,(0,.2),(.50,.65)),2))
