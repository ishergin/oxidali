from dataclasses import dataclass
from itertools import product

import numpy as np

import devices
import fault_screen
from netlist import swap
import pulse_review as pulse
import run


@dataclass(frozen=True)
class Fault:
    test: pulse.Stress
    fault: str = "intact"


def faults():
    for name, sign, vac, failed in product(("H100", "H68"), (-1, 1), (230, 253), (False, True)):
        test = pulse.Stress(name, "line", 85, sign * vac, .5, "cold", step_ns=1)
        yield Fault(test, "Q2_short" if failed else "intact")
    for name, fault in product(("H100", "H68"), ("intact", "D10_open", "D10_short", "R47_short", "R47_open")):
        yield Fault(pulse.Stress(name, "combo", 85, 1000, 2, step_ns=2), fault)
    for name, ohms in product(("H100", "H68"), (2, 42)):
        yield Fault(pulse.Stress(name, "combo", 85, 1000, ohms, rf=3.465, mov=387, step_ns=5))


def variant(case):
    test = case.test
    net, params = pulse.circuit(test)
    part = pulse.PARTS[test.variant]
    ru = part.ohms
    if case.fault == "Q2_short":
        net = fault_screen.fault_path(net, "short", "SMAJ28CA")
    elif case.fault in ("D10_open", "D10_short"):
        shunt = 1e9 if case.fault.endswith("open") else .02
        net = swap(net, "Dl chg lnode zcharge", f"Rfault chg lnode {shunt}")
    elif case.fault in ("R47_open", "R47_short"):
        ru = 1e9 if case.fault.endswith("open") else .02
        net = swap(net, f"Ru rect uin {part.ohms}\n", f"Ru rect uin {ru}\n")
    elif case.fault != "intact":
        raise ValueError(case.fault)
    return net, params, ru


def pin_probes(clamped=False):
    net = "Ein pin 0 uin chg 1\n"
    nodes = ["v(pin)"]
    for pf in (0, 1, 5):
        for name, fraction, resistance in (("set", "10u/iset", "24.9k"), ("out", "1-10u/iset", "120")):
            key = f"{name}{pf}"
            nodes.append(f"v({key})")
            net += f"B{key} 0 {key} I=i(Vreg)*({{{fraction}}})\nR{key} {key} 0 {resistance}\n"
            if pf:
                net += f"C{key} pin {key} {pf}p\n"
        if clamped:
            delta = f"v(set{pf},out{pf})"
            net += f"Bcross{pf} set{pf} out{pf} I=(max(0,{delta}-.65)+min(0,{delta}+.65))/1k\n"
    return net, nodes


def pin_metrics(wave, clamped=False):
    result = {}
    for pf in (0, 1, 5):
        uin, out, ref = (wave[f"v({k})"] for k in ("pin", f"out{pf}", f"set{pf}"))
        for key, delta in (("in_out", uin - out), ("in_set", uin - ref), ("set_out", ref - out)):
            result[f"{key}_{pf}pf_v"] = np.max(abs(delta))
        result[f"r1_{pf}pf_ma"] = np.max(abs(ref)) * 1000 / 24900
        if clamped:
            result[f"cross_{pf}pf_ma"] = max(0., np.max(abs(ref - out)) - .65)
    return result


def pin_cases():
    for name, sign, ns in product(("H100", "H68", "H68soft"), (-1, 1), (.2, .05)):
        yield Fault(pulse.Stress(name, "combo", 85, sign * 1000, 2, step_ns=ns))
        yield Fault(pulse.Stress(name, "edge", 85, sign * 1000, 50, step_ns=ns))
    for name in ("H100", "H68"):
        yield Fault(pulse.Stress(name, "combo", 85, 1000, 2, step_ns=.05), "D10_open")


def shorted():
    parts = ("H100", "H68", "Hsoft", "H68soft", "Hlow", "H68low")
    for name, temp, sign in product(parts, (-20, 25, 85), (-1, 1)):
        yield Fault(pulse.Stress(name, "line", temp, sign * 253, .5, "cold", step_ns=10), "Q2_short")
    for name in parts:
        yield Fault(pulse.Stress(name, "line", 85, 253, .5, "cold", step_ns=2), "Q2_short")


def waveform(case, clamped, line_us):
    test = case.test
    net, params, ru = variant(case)
    net = swap(net, "Bchg uin chg I=", "Vreg uin reg 0\nBchg reg chg I=")
    probes, nodes = pin_probes(clamped)
    source, stop, _ = pulse.stimulus(test)
    if test.source == "line":
        peak = fault_screen.PEAK_MAINS * np.sign(test.volts)
        source = swap(source, str(peak), str(test.volts * np.sqrt(2)))
        stop = line_us / 1e6
    elif clamped:
        stop = min(stop, 3e-6)
    body = source + run.OPTS + f".temp {test.temp}\n"
    nodes += "v(rect) v(uin) v(chg) v(store) i(vl) i(vd2) i(vif)".split()
    return devices.traces(net + probes, params, body, nodes, stop, test.step_ns * 1e-9), ru


def trial(case, clamped=False, line_us=10):
    test = case.test
    w, ru = waveform(case, clamped, line_us)
    t = w["time"]
    metrics = pulse.local_metrics(w, test)
    power = (w["v(rect)"] - w["v(uin)"]) ** 2 / ru
    metrics.update(ru_w=power.max(), ru_uj=np.trapezoid(power, t) * 1e6)
    return dict(**vars(test), fault=case.fault, window_us=round(t[-1] * 1e6, 6), **metrics,
                **pulse.fuse(t, w["i(vif)"], test.rf), **pin_metrics(w, clamped))
