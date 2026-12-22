from itertools import product
from pathlib import Path
import sys

import numpy as np

import power_sweep as model
from current_budget import stressed_current
from release_h100 import as_table
from transient import simulate, sweep

PERIOD = .008
UNIT = .00788
BASE_MA = 1.2
WRITE_MA = 2.5
CAP_UF = 72


def stimulus(words, cap, initial, harvest, age):
    start=age+.0001
    params = model.power_params("adj_120r")
    charge = stressed_current(120,85,-1)
    params.update(iset=charge,loss=3+100*charge,cstore=f"{cap}u",leak="45u",eff=.5)
    net = model.storage_model().replace("Cstore store 0 {cstore}",f"Cstore store 0 {{cstore}} ic={initial}")
    net = net.replace("Crail rail 0 {crail}","Crail rail 0 {crail} ic=3.31")
    net = net.replace("Cvdrive vdrive 0 {c_drive}","Cvdrive vdrive 0 {c_drive} ic=4.95")
    net = net.replace("Cdelay delay 0 {tdelay*250n}","Cdelay delay 0 {tdelay*250n} ic=1.01")
    net = net.replace("Cuv uvok 0 18n","Cuv uvok 0 18n ic=1")
    net = net.replace("Cslope ss 0 {tsoft}","Cslope ss 0 {tsoft} ic=1")
    net += "Vcommand cmd 0 0\nVoutage outage 0 0\nVsignal signal 0 0\n"
    net += f"Vservice service 0 PWL(0 9.5 {start-age} 9.5 {start-age+1e-6} {harvest})\n"
    net += f"Vload load 0 PULSE({BASE_MA}m {BASE_MA+WRITE_MA}m {start} 1u 1u {UNIT} {PERIOD} {words})\n"
    return params,net


def evaluate(case):
    words,cap,initial,bus,age = case
    start=age+.0001
    params,net = stimulus(*case)
    w=simulate(params,net,["v(rail)","v(store)","v(run)","v(load)"],start+PERIOD*words+.00005,10e-6)
    t=w["time"]
    k=t>=start-age
    before=np.interp(start-age,t,w["v(store)"])
    load=(w["v(load)"] > (BASE_MA+1)*.001).astype(int)
    if (np.diff(load)>0).sum() !=words:
        raise ValueError("burst length")
    return dict(words=words,age_ms=round(age*1e3,3),cap_uf=cap,initial_v=initial,bus=bus,sample_v=round(before,5),
                store_min=round(min(w["v(store)"][k]),5),rail_min=round(min(w["v(rail)"][k]),5),
                run_min=round(min(w["v(run)"][k]),5))


if __name__ == "__main__":
    cases=product((1,2,3,8,17),(CAP_UF,88),(5.60,6.1,6.5),(0,9.5),(.012,))
    singles=product((1,),(72,88),(5.10,5.20,5.321),(0,9.5),(.002,.004))
    as_table(Path(sys.argv[1]),sweep(evaluate,(*cases,*singles),2))
