from itertools import product
from pathlib import Path
import sys

import numpy as np

from arm_h100 import network
from h100_traffic import Frame, schedule
import loopback as loop
from netlist import swap
from release_h100 import as_table
from transient import simulate, sweep

HISTORY = .88
TAIL = .150
FRAME_COUNT = 24
DELAY_US = 20000
C2_LEAK_UA = 45
PROBES = "v(store) v(rail) v(adc) v(line) v(rxo) v(vdrive) v(run)".split()


def traffic(profile):
    if profile == "idle":
        return []
    if profile != "p3":
        raise ValueError(profile)
    frames = [Frame(24, 0xA55A80, 17000, 3)]*FRAME_COUNT
    return [(t+DELAY_US,level) for _,_,edges in schedule(frames) for t,level in edges]


def fixture(case,legacy=False):
    temp, profile, load, initial = case
    x = loop.Example("h100",volts=9.5,temp=temp,weak=True,sign=-1,background=load)
    params, body = network(x)
    params["vst0"] = initial
    if legacy:
        body = swap(body,"R14 store adc 470k","R14 store adc 1meg")
        body = swap(body,"R15 adc 0 47k","R15 adc 0 100k")
    body = swap(body, next(s for s in body.splitlines() if s.startswith("Vbutton ")), "Vbutton button 0 0")
    body += f"Bcapleak store 0 I={C2_LEAK_UA}u*ramp(v(store)/2)\n"
    peer = loop.source("peer",traffic(profile)) if profile != "idle" else "Vpeer peer 0 0\n"
    interface = swap(loop.port(x,None,[],[]),loop.source("peer",loop.peer_edges(x,None)),peer)
    return params,body+interface


def history(args):
    folder, case, legacy = args
    temp, profile, load, initial = case
    w = simulate(*fixture(case,legacy), PROBES, HISTORY, 12e-6)
    name = f"{profile}_{temp}_{load}_{initial}"
    np.savez_compressed(folder/(name+".npz"), **w)
    t = w["time"]
    store = w["v(store)"]
    tail = t > HISTORY-TAIL
    prior = (t > HISTORY-2*TAIL) & ~tail
    high = w["v(line)"][tail]
    return dict(case=name, temp_c=temp, profile=profile, load_ma=load, initial_v=initial,
                min_v=round(min(store[tail]),6), max_v=round(max(store[tail]),6),
                shift_mv=round((min(store[tail])-min(store[prior]))*1000,4),
                rail_min=round(min(w["v(rail)"]),6), high_v=round(np.median(high[high>8]),6))


if __name__ == "__main__":
    path = Path(sys.argv[1])
    path.mkdir(parents=True,exist_ok=True)
    cases = product((-20,25,85),("idle","p3"),(.6,.8,1.),(6.1,))
    controls = product((-20,85),("p3",),(.8,),(5.7,7.45))
    legacy = len(sys.argv)==3 and sys.argv[2]=="--legacy"
    selected = [(-20,"p3",load,6.1) for load in (.8,1.)] if legacy else (*cases,*controls)
    rows=sweep(history,[(path,c,legacy) for c in selected],2)
    as_table(path/"electrical.csv", rows)
