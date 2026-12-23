import sys
from itertools import product

import numpy as np

import current_budget
import devices
import pulse_review as pr
import ramp_profile as ramp
import run
from netlist import swap
from tbu_study import Part, insert

NODES = "v(rect) v(chg) v(uin) v(src) i(v.xq2.vch) v(offb) v(detect) v(vmv) v(vbus) i(vif) i(vup) i(vimov) v(pri) v(tb) v(pb)".split()


def impulse(args):
    p, level, z, step, kind = args
    mode = "cold" if kind == "line" else "inert"
    test = pr.Stress("H100", kind, p.temp, level, z, mode, rf=p.fuse)
    net, params = pr.circuit(test)
    stim, stop, _ = pr.stimulus(test)
    body = stim + run.OPTS + f".temp {p.temp}\n"
    net = insert(net, p)
    if kind == "prebias":
        net = swap(net, "Lin pa pl 1u", "Lin pa pl 50n")
    try:
        w = devices.traces(net, params, body, NODES, stop, step * 1e-9)
    except Exception as exc:
        raise RuntimeError(str(args)) from exc
    return w


def pulse(args):
    p, level, z, step, kind = args
    w = impulse(args)
    t = w["time"]
    drop = abs(w["v(pri)"] - w["v(tb)"])
    load = w["i(vif)"]
    inflow = w["i(vup)"]
    clamp = w["i(vimov)"]
    chan = w["i(v.xq2.vch)"]
    q2 = -w["v(src)"]
    on = t[w["v(offb)"] > .5]
    return vars(p) | dict(source=kind, volts=level, ohm=z, step_ns=step, trip_us=on[0]*1e6 if len(on) else "",
        v_tbu=max(drop), v_pin=max(abs(w["v(pri)"]-w["v(pb)"])), clamp_v=max(abs(w["v(vmv)"])),
        ratio=max(drop)/650, e_path_mj=1e3*np.trapezoid((w["v(pri)"]-w["v(tb)"])*load, t),
        ovp_a=max(abs(clamp)), ovp_j=np.trapezoid(clamp*w["v(vmv)"], t),
        input_a=max(abs(inflow)), fuse_i2t=np.trapezoid(inflow**2, t), load_a=max(abs(load)),
        q2_v=max(q2), q2_a=max(chan), q2_mj=np.trapezoid(np.maximum(q2*chan, 0), t)*1e3,
        u1_v=max(abs(w["v(uin)"]-w["v(chg)"])), rect_v=max(w["v(rect)"]))


def start(args):
    p, rise, sign = args
    _, params, src = current_budget.terminal_case((120, p.temp, rise, "cold", sign, 22.5))
    net = pr.modify(src.split(".tran ")[0], "H100")
    net = swap(net, "Vmovcap daf movcap 0\nCmov movcap", "Cmov daf")
    net = swap(net, "i(Vsjack)-i(Vif)", "i(Vsjack)-i(Vup)")
    body = run.OPTS + f".temp {p.temp}\n"
    w = devices.traces(insert(net, p), params | dict(rf=p.fuse), body, ["v(kcl)", "v(draw)"], 150e-6, 3e-9)
    assert max(abs(w["v(kcl)"])) < 1e-6
    t = (w["time"] - ramp.CONTACT)*1e6
    amps = w["v(draw)"][t >= 0]*1e3
    return vars(p) | dict(ramp_us=rise, sign=sign, peak_ma=max(amps), over_us=ramp.duration(t[t>=0], amps))


def standard():
    for top, temp, sign in product(("down", "mov", "ak"), (-20, 25, 85), (-1, 1)):
        for v, z in ((1000, 2), (1000, 42), (4000, 42)):
            yield Part(top, temp), sign*v, z, 10, "combo"


def spread():
    for temp, lead, cap, delay, snub in product((-20, 85), (5, 50), (2, 20), (10, 200), (0, 220)):
        p = Part("ak", temp, 8, 1, delay, lead_nh=lead, cap_pf=cap, shunt_pf=500, snub_pf=snub)
        yield p, 1000, 2, 10, "combo"
    for speed, lim, step in product((2, 10), (2, 100), (1, 5)):
        yield Part("ak", 85, speed_ns=speed, ceiling=lim), 1000, 2, step, "combo"


def powered():
    for temp, sign, z, delay in product((-20, 85), (-1, 1), (2, 42), (30, 800)):
        part = Part("ak", temp, 8, 1, delay, lead_nh=50, cap_pf=5, shunt_pf=200)
        yield part, sign*1000, z, 5, "prebias"
    for sign, step in product((-1, 1), (1, 5)):
        yield Part("ak", 85, 8, 1, 800, ceiling=100), sign*1000, 2, step, "prebias"


def extra():
    for temp, sign in product((-20, 85), (-1, 1)):
        for lead, cap in ((15, 2000), (50, 200)):
            yield Part("ak", temp, lead_nh=lead, shunt_pf=cap), sign*1000, 50, 10, "eft"
        yield Part("ak", temp, fuse=3.3), sign*1000, 2, 10, "combo"
        yield Part("ak", temp, knee=401), sign*1000, 2, 10, "combo"


def startup():
    for temp, rise, sign in product((-20, 25, 85), (30, 50), (-1, 1)):
        yield Part("mov", temp), rise, sign
        for cap in (200, 500, 1000, 2000):
            yield Part("ak", temp, shunt_pf=cap), rise, sign


if __name__ == "__main__":
    task = sys.argv[1]
    cases = {"powered": powered, "pulse": standard, "spread": spread, "extra": extra, "start": startup}
    pr.report(start if task == "start" else pulse, cases[task](), 2)
