from itertools import product

import numpy as np

import devices
import mains
import pulse_review as pr
from tbu_study import Part, transient_core


def events(ns):
    ticks = ["Vbreak markers 0 PWL(0 0"]
    for i in range(0, 6001, ns):
        ticks.append(f"+ {4999900+i}n {1-(i//ns)%2}")
    return "\n".join(ticks)+")\n"


def entry(args):
    vac, warm, phase, ns, relaxed = args
    trial = mains.Trial("adj_120r", warm, vac, phase, .1, 16, load=".60m")
    src = transient_core(Part("ak"), trial, relaxed)
    nodes = ["v(vbus)", "v(offb)", "v(detect)", "v(chg)", "v(uin)", "i(vif)", "i(vup)", "v(src)"]
    w = devices.traces(src, {"screen": 1}, events(ns)+".temp 25\n", nodes, .005040, 2e-6)
    sel = w["time"]>=.005
    t = (w["time"][sel]-.005)*1e9
    high = max(np.diff(t[t<5000]))
    if high > ns*1.02:
        raise ValueError((args, high))
    trip = t[w["v(offb)"][sel]>.5]
    return dict(vac=vac,warm=warm,phase=phase,ns=ns,relaxed=relaxed,max_step_ns=high,
                trip_ns=trip[0] if len(trip) else "", tbu_v=max(w["v(detect)"][sel]),
                u1_v=max(abs(w["v(uin)"][sel]-w["v(chg)"][sel])), q2_v=max(-w["v(src)"][sel]),
                path_a=max(abs(w["i(vif)"][sel])), input_a=max(abs(w["i(vup)"][sel])))


def cases():
    for vac,warm,phase in ((230,False,180),(253,True,0)):
        for ns, relaxed in product((1,5), (True,False)):
            yield vac, warm, phase, ns, relaxed
    for vac, warm, phase in product((230,253), (False,True), (0,180)):
        yield vac,warm,phase,2,False


if __name__ == "__main__":
    pr.report(entry, cases(), 2)
