import sys
from itertools import product

import devices
import pulse_review as pr
import run
import tbu_study as ts
from netlist import swap


def finite():
    for part, powered, vac, phase, bus, _ in ts.long_cases():
        yield part, powered, vac, phase, bus, .1
    for phase, bus in [(0, 22.5), (90, 16)]:
        yield ts.Part("ak"), False, 230, phase, bus, .1
    for iq, hold in [(.25, 1000), (1, 100)]:
        yield ts.Part("ak", iq_ma=iq, reset_us=hold), False, 230, 180, 16, .1


def locked(args):
    p, bus, initial = args
    net = ts.insert(pr.modify(devices.BOARD, "H100"), p)
    for node in ("mem", "offb"):
        net = swap(net, f" {node} 0 1n ic=0", f" {node} 0 1n ic=1")
    net = swap(net, "Btimer 0 mem I=1n*", "Btimer 0 mem I=(time<1u ? 0 : 1n)*")
    body = run.bus(bus, "100n") + "Vdrv drv 0 0\n" + run.OPTS + ".temp 25\n"
    params = run.BASE | dict(rf=p.fuse, vst0=initial, vcb0=9 if initial else 0)
    w = devices.traces(net, params, body, ["v(offb)", "v(detect)", "v(store)", "i(vif)"], .020, 5e-6)
    assert min(w["v(offb)"][w["time"] < 1e-6]) > .99
    on = w["time"][w["v(offb)"] < .5]
    return vars(p) | dict(bus=bus, initial_v=initial, first_on_us=on[0]*1e6 if len(on) else "",
                          off_end=w["v(offb)"][-1]>.5, drop_end=w["v(detect)"][-1],
                          store_end=w["v(store)"][-1], steady_ma=w["i(vif)"][-1]*1e3)


def restart():
    for bus, iq, initial in product((9.5, 16, 22.5), (.25, 1), (0, 10)):
        yield ts.Part("ak", iq_ma=iq), bus, initial


def convergence(args):
    return ts.restore(args, stabilized=True)


if __name__ == "__main__":
    options = {"short": (ts.restore, finite()), "controls": (convergence, list(finite())[:2]), "locked": (locked, restart())}
    pr.report(*options[sys.argv[1]], 2)
