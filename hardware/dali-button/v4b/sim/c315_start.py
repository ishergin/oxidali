from itertools import product
from pathlib import Path
import sys

import numpy as np

import loopback as loop
from netlist import swap
from pulse_review import modify
from release_h100 import as_table
from transient import simulate, sweep
from tx95 import C2_LEAK_UA, traffic

PROBES = "v(store) v(uvok) v(delay) v(run) v(rail) v(line) v(uvs)".split()


def deck(voltage, temp, profile, sign):
    x = loop.Example("cold", volts=voltage, temp=temp, weak=True, sign=sign, background=.8)
    params, model = loop.inputs(x, powered=False)
    model = modify(model, "H100")
    model = swap(model, next(s for s in model.splitlines() if s.startswith("Vbutton ")), "Vbutton button 0 0")
    model += f"Bcapleak store 0 I={C2_LEAK_UA}u*ramp(v(store)/2)\n"
    peer = loop.source("peer",traffic(profile)) if profile == "p3" else "Vpeer peer 0 0\n"
    port = swap(loop.port(x,None,[],[]),loop.source("peer",loop.peer_edges(x,None)),peer)
    if "tdelay=60m" not in model or "Cdelay delay 0 {tdelay*250n} ic=" in model:
        raise ValueError("Expected an uncharged 15 nF C3")
    return params, model + port


def traces(folder):
    time = np.arange(0, .60001, .0001)
    samples = {"ms": time * 1e3}
    for profile in ("idle", "p3"):
        w = simulate(*deck(9.5, 25, profile, -1), PROBES, .84, 12e-6)
        for net in ("store", "delay", "run", "rail"):
            samples[profile + "_" + net + "_v"] = np.interp(time, w["time"], w[f"v({net})"])
    np.savetxt(folder / "wave.csv", np.column_stack(list(samples.values())), fmt="%.7g",
               header=",".join(samples), comments="", delimiter=",")


def run(case):
    voltage,temp,profile,sign = case
    w = simulate(*deck(*case),PROBES,.84,12e-6)
    t = w["time"]
    def first(signal,limit):
        i = np.flatnonzero(w[signal] >= limit)
        if not i.size:
            raise ValueError((case,signal,"threshold never reached",float(w[signal].max())))
        return i[0]
    uv = first("v(uvok)",.5)
    active = first("v(run)",1.5)
    ok = first("v(rail)",3.)
    rail = w["v(rail)"]
    return dict(volts=voltage,temp_c=temp,profile=profile,polarity=sign,
                trip_ms=round(t[uv]*1e3,4),delay_ms=round((t[active]-t[uv])*1e3,4),
                run_ms=round(t[active]*1e3,4),rail_3v_ms=round(t[ok]*1e3,4),
                enable_v=w["v(store)"][active],min_store_v=min(w["v(store)"][active:]),
                rail_end_v=rail[-1],rail_peak_v=max(rail),
                run_drops=int(sum(np.diff((w["v(run)"]>1.5).astype(int))<0)),
                brownouts=int(sum(np.diff((rail[ok:]>2.9).astype(int))<0)))


if __name__ == "__main__":
    cases = list(product((9.5,16.),(-20,25,85),("idle","p3"),(-1,)))
    cases += [(9.5,-20,"p3",1),(22.5,85,"idle",1)]
    as_table(Path(sys.argv[1]),sweep(run,cases,2))
    traces(Path(sys.argv[1]).parent)
