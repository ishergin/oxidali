from itertools import product

import numpy as np

import devices
import inrush_screen as port
import pulse_review as pr
import run
from netlist import swap
from tbu_study import Part, insert


def contact(args):
    p, line, volt = args
    match = f"contact_current_{line}n_cold"
    _, params, source = next(row for row in port.contact_cases(devices.BOARD) if row[0] == match)
    net = pr.modify(source.split(".tran ")[0], "H100")
    net = swap(net, "Vmovcap daf movcap 0\nCmov movcap", "Cmov daf")
    net = swap(net, "i(Vsjack)-i(Vif)", "i(Vsjack)-i(Vup)")
    net = swap(net, "Llead feed", "Lcord feed")
    net = swap(net, "Vservice source pb 22.5", f"Vservice source pb {volt}")
    net = swap(net, "ic=22.5", f"ic={volt}")
    body = run.OPTS + f".temp {p.temp}\n"
    nodes = ["v(kcl)", "v(feed)", "v(pb)", "i(vif)", "v(offb)", "i(vup)"]
    w = devices.traces(insert(net, p), params | dict(rf=p.fuse), body, nodes, .002, .5e-6)
    if max(abs(w["v(kcl)"])) > 1e-6:
        raise ValueError("terminal current imbalance")
    return values(args, w)


def values(args, w):
    p, line, volt = args
    t = w["time"]
    off = w["v(offb)"]>.5
    feed = w["v(feed)"]-w["v(pb)"]
    return vars(p) | dict(line_nf=line, bus=volt, line_min=min(feed), terminal_a=max(abs(w["i(vup)"])),
        path_a=max(abs(w["i(vif)"])), trip=any(off), final_off=off[-1],
        off_us=1e6*np.trapezoid(off.astype(float),t), final_path_ma=w["i(vif)"][-1]*1000)


def cases():
    for temp, line, volts, cap in product((25,85), (1,100), (9.5,16,22.5), (200,2000)):
        yield Part("ak",temp,shunt_pf=cap), line, volts


if __name__ == "__main__":
    pr.report(contact, cases(), 2)
