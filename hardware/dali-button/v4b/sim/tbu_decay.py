from itertools import product

import numpy as np

import devices
import mains
import pulse_review as pr
from netlist import swap
from tbu_study import Part, transient_core


def tail(w):
    d = w["time"]-.1050002
    use = d >= 0
    return d[use]*1000, abs(w["v(vbus)"][use])


def last(t, u, m):
    ok = t[u > m]
    if not len(ok):
        return 0.
    if ok[-1] == t[-1]:
        return ""
    return t[np.searchsorted(t, ok[-1])+1]


def decay(args):
    rms, phase, cap = args
    trial = mains.Trial("adj_120r", rms == 253, rms, phase, .1, 16, load=".60m")
    src = transient_core(Part("ak"), trial)
    src = swap(src, "Cterm pa pb 100n", f"Cterm pa pb {cap}n")
    src = swap(src, "I=v(dali)*", "I=(time<.105 ? v(dali) : 0)*")
    w = devices.traces(src, {"screen": 1}, ".temp 25\n", ["v(vbus)", "v(offb)", "v(store)"], .305, 30e-6)
    t, u = tail(w)
    return dict(vac=rms, phase=phase, cable_nf=cap, after_10ms_v=np.interp(10, t, u),
                below50_ms=last(t, u, 50), below22v5_ms=last(t, u, 22.5), below12_ms=last(t, u, 12),
                end_v=u[-1], off_end=w["v(offb)"][-1]>.5, store_end=w["v(store)"][-1])


if __name__ == "__main__":
    pr.report(decay, product((230, 253), (0, 180), (.1, 100)), 2)
