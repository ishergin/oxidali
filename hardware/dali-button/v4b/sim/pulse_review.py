import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from dataclasses import dataclass
from itertools import product
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import numpy as np

import current_budget
import devices
import fault_screen as fs
import low_bus
import mains
from netlist import swap
import protection_study
import run
import transient


@dataclass(frozen=True)
class Clamp:
    ohms: float
    knee: float = 25.2
    dynamic: float = 15
    cap_pf: float = 50
    tvs: bool = False


PARTS = {
    "PCB": None,
    "D24": None,
    "H100": Clamp(100, 24.5, 30, 55),
    "Hlow": Clamp(99, 23.5, 12, 55),
    "Hsoft": Clamp(99, 24.5, 60, 55),
    "Z47": Clamp(47),
    "Z100": Clamp(100),
    "T100": Clamp(100, 29.5, 1.85, 350, True),
    "Z47soft": Clamp(44.65, 25.2, 60, 100),
    "Z100soft": Clamp(95, 25.2, 60, 100),
    "T100soft": Clamp(95, 29.5, 5, 700, True),
    "Z100low": Clamp(95, 22.8, 15, 100),
    "T100low": Clamp(95, 26.7, 1.85, 700, True),
}
LIGHT = {"Tlight": "T100", "TlightSoft": "T100soft", "TlightLow": "T100low"}
PARTS.update({key: PARTS[value] for key, value in LIGHT.items()})
MAIN = ("PCB", "Z47", "Z100", "T100")
SOFT = ("Z47soft", "Z100soft", "T100soft")


def modify(board, name):
    if name in LIGHT:
        if "C1 cp 0 {crect}" in board:
            cap = "105p" if name == "TlightLow" else "100p"
            board = swap(board, "C1 cp 0 {crect}", "C1 cp 0 " + cap)
        else:
            board = swap(board, "C1 rect 0 220p", "C1 rect 0 100p")
    if name == "D24":
        net = swap(board, "Dt1 tx tm tvs\n", "Dt1 tx tm tvs24\n")
        return swap(net, "Dt2 0 tm tvs\n", "Dt2 0 tm tvs24\n")
    part = PARTS[name]
    if not part:
        return board
    test = 0.001 if part.tvs else 0.005
    knee = part.knee - part.dynamic * test
    net = protection_study.local_clamp(board, part.ohms, "chg", knee, part.dynamic,
                                       part.cap_pf * 1e-12, 2 if part.tvs else 8.757, not part.tvs)
    if name.startswith("H"):
        net = swap(net, f"tbv1={-6e-4*knee} cjo=", "tbv1=-0.022 cjo=")
    if part.tvs:
        net = swap(net, "ibv=5m nbv=2 ", "ibv=1m nbv=2 ")
    return net


def recovery(case):
    name, warm, volts, phase, bus, duration = case
    trial = mains.Trial(f"adj_{run.R2}r", warm, volts, phase, duration, bus, load=".60m")
    deck, tail = mains.netlist(trial).rsplit(".end", 1)
    body = swap(modify(deck, name), "abs(v(rect,chg))", "abs(v(uin,chg))")
    with TemporaryDirectory() as directory:
        path = Path(directory) / "pulse.cir"
        path.write_text(body + ".end" + tail)
        result = subprocess.run(["ngspice", "-n", "-b", str(path)], capture_output=True, text=True, timeout=14400)
    if result.returncode or "aborted" in result.stderr or "failed!" in result.stderr.lower():
        raise RuntimeError(result.stderr[-700:] + result.stdout[-500:])
    return dict(variant=name, load_ma=.60, **mains.postprocess(trial, result))


def recoveries(seconds):
    for name in ("T100", "Z100"):
        yield name, False, 230, 180, 16, seconds
        yield name, True, 253, 0, 10, seconds


def report(fn, cases, jobs):
    with ThreadPoolExecutor(jobs) as pool:
        for index, row in enumerate(pool.map(fn, cases)):
            if not index:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
            sys.stdout.flush()


F1_TOP = ((1e-6, 680), (2e-6, 500), (5.6e-6, 360), (1e-5, 305), (1.7e-5, 275),
          (5e-5, 225), (1e-4, 200), (1e-3, 110), (1e-2, 36))
RTH = np.array([.10981, .15610, .58989, .82320, .72101])
CTH = np.array([26.07e-6, 266.802e-6, 237.567e-6, 1.265e-3, 1.789e-3])


def thermal(t, power):
    ladder = np.eye(5) - np.eye(5, k=1)
    conductance = (ladder.T / RTH) @ ladder
    scale = 1 / np.sqrt(CTH)
    rates, modes = np.linalg.eigh(conductance * scale[:, None] * scale)
    rise = np.zeros_like(power, dtype=float)
    dt = np.diff(t)
    for rate, factor in zip(rates, modes[0] ** 2 / CTH[0]):
        decay = np.exp(-rate * dt)
        heat = -np.expm1(-rate * dt) * (power[1:] + power[:-1]) * (.5 * factor / rate)
        value = 0.
        for i, (loss, add) in enumerate(zip(decay, heat), 1):
            value = value * loss + add
            rise[i] += value
    return float(rise.max())


def fuse(t, current, resistance):
    power = current ** 2 * resistance
    pk = float(power.max())
    e = np.trapezoid(power, t)
    width = e / pk if pk > 0 else 0.
    covered = F1_TOP[0][0] <= width <= F1_TOP[-1][0]
    limit = devices.loglog(F1_TOP, width) if covered else ""
    return dict(f1_peak_a=max(abs(current)), f1_peak_w=pk, f1_energy_mj=e * 1e3,
                f1_i2t=e / resistance, f1_equiv_us=width * 1e6, f1_curve_w=limit,
                f1_ratio=pk / limit if covered else "", f1_above_680_us=np.trapezoid(1. * (power > 680), t) * 1e6)


def soa(vds, channel, width, temp):
    chart = devices.SOA_25 if temp <= 25 else devices.SOA_80
    v, i = zip(*chart[width][1:])
    limit = np.exp(np.interp(np.log(np.maximum(vds, 1)), np.log(v), np.log(i)))
    return max(np.where(vds >= 1, channel / np.minimum(limit, 16), 0))


def mosfet(t, vds, channel, temp):
    power = np.maximum(vds * channel, 0.)
    pk = power.max()
    e = np.trapezoid(power, t)
    k = power.argmax()
    rise = thermal(t, power)
    return dict(q2_vds_v=max(vds), q2_channel_a=max(channel), q2_peak_w=pk,
                q2_v_at_peak=vds[k], q2_a_at_peak=channel[k], q2_energy_mj=1e3 * e,
                q2_equiv_us=1e6 * e / pk if pk else 0., q2_rise_k=rise, q2_tj_c=temp + rise,
                q2_chart_covers_tc=temp <= 80, q2_ratio_1us=soa(vds, channel, 1e-6, temp),
                q2_ratio_10us=soa(vds, channel, 1e-5, temp), q2_ratio_100us=soa(vds, channel, 1e-4, temp))


def combo(level, impedance):
    extra = "pa" if impedance == 2 else "cwg"
    branch = "" if impedance == 2 else f"Rcwg cwg pa {impedance - 2}\n"
    return (f"Csrc cap pb 6.4921234u ic={1.069926724 * level}\nRtail cap pb 18.232664\n"
            f"Rlim cap ind 0.9431785\nLfr ind {extra} 10.302127u\nRfront {extra} pb 23.846334\n"
            + branch + "Vdrv drv 0 0\n")


def calibration(kind):
    measure = "v(pa)" if kind == "open" else "i(vshort)"
    end = "Ropen pa 0 1g\n" if kind == "open" else "Vshort pa 0 0\n"
    body = combo(1000, 2) + "Vref pb 0 0\n" + end + run.OPTS
    data = transient.simulate({}, body, [measure], 120e-6, 2e-9)
    wave = data[measure]
    t = data["time"] * 1e6
    low, front, scale = (.3, 1.67, 1.) if kind == "open" else (.1, 1.25, 1.18)
    t0 = transient.cross(t, wave, low * max(wave))[0][0]
    t1 = transient.cross(t, wave, .90 * max(wave))[0][0]
    a, b = transient.cross(t, wave, .5 * max(wave))[0][:2]
    return dict(load=kind, peak=max(wave), front_us=front * (t1 - t0), duration_us=scale * (b - a),
                undershoot_pct=-100 * min(wave) / max(wave))


@dataclass(frozen=True)
class Stress:
    variant: str = "PCB"
    source: str = "combo"
    temp: int = 85
    volts: int = 1000
    ohms: float = 2
    mode: str = "inert"
    rf: float = 3.3
    mov: float = 473
    step_ns: float = 5
    model: str = "fitted"


def stimulus(test):
    vp, rs = test.volts, test.ohms
    if test.source == "edge":
        burst = run.eft_cases()[0]["body"].split(run.OPTS)[0]
        setup = "Binit src hvg I=(9-v(hvg,src))/25*max(0,min(1,3.5-time/200n))\n"
        return burst + setup, 1.8e-6, .999e-6
    if test.source == "eft":
        body = run.eft_cases()[0]["body"].split(run.OPTS)[0]
        return body.replace(" 1000 ", f" {vp} ").replace(" 500\n", f" {vp / 2}\n"), 310e-6, 0
    if test.source == "line":
        if test.mode == "cold":
            return fs.drive_mains(np.pi / 2, rs, np.sign(vp)) + "Cline pa pb 100n\n", 120e-6, 0
        phase = 0 if vp > 0 else 180
        return devices.warm_source(phase, test.mode), devices.PREROLL + 120e-6, devices.PREROLL
    if test.source == "prebias":
        return prebias(vp, rs), 222e-6, 1.99e-6
    if test.source == "combo":
        return combo(vp, rs), 220e-6, 0
    return run.surge(vp, rs), 220e-6, 0


def circuit(test):
    board = fs.diode_sensors(devices.cutoff_board(test.model, "SMAJ28CA"))
    if test.mode == "inert":
        board = fs.disable_q1(board)
    board = modify(swap(board, "Dd2 chg store pmeg", "Vd2 chg d2out 0\nDd2 d2out store pmeg"), test.variant)
    params = run.BASE | devices.WORST | dict(rf=test.rf, vmov=test.mov)
    if test.variant == "D24":
        params["bvt24"] = 29.5
    if test.source == "line":
        warm = test.mode != "cold"
        params |= devices.CUTOFF_PARAMS | dict(vcb0=9.5 * warm, vst0=13 * warm, vg0=0)
    if test.source in ("eft", "edge"):
        params["vst0"] = 12
    return board, params


def local_metrics(data, test):
    t = data["time"]
    part = PARTS[test.variant]
    rect = data["v(rect)"]
    uin = data.get("v(uin)", rect)
    diff = uin - data["v(chg)"]
    current = data.get("i(vl)", t * 0)
    power = abs(current * diff)
    rp = (rect - uin) ** 2 / part.ohms if part else t * 0
    return dict(rect_v=max(rect), u1_max_v=max(diff), u1_min_v=min(diff),
                u1_above_40_ns=1e9 * np.trapezoid(1. * (abs(diff) > 40), t), store_v=max(data["v(store)"]),
                clamp_a=max(abs(current)), clamp_w=max(power), clamp_uj=1e6 * np.trapezoid(power, t),
                ru_w=max(rp), ru_uj=1e6 * np.trapezoid(rp, t), d2_a=max(data["i(vd2)"]),
                d2_reverse_v=max(data["v(store)"] - data["v(chg)"]))


def metrics(data, test, channel):
    t = data["time"]
    vds = -data["v(src)"]
    vgs = data["v(hvg)"] - data["v(src)"]
    tr = -data["v(src)"]
    edge = np.abs(np.diff(tr) / np.maximum(np.diff(t), 1e-18)) * 1e-9
    bridge = max(max(data[f"i(vb{i})"]) for i in range(1, 5))
    return dict(**vars(test), **local_metrics(data, test),
                **fuse(t, data["i(vif)"], test.rf), **mosfet(t, vds, abs(data[channel]), test.temp),
                q2_vgs_min_v=min(vgs), q2_vgs_max_v=max(vgs), q2_port_a=max(abs(data["i(vih)"])),
                q2_dvdt_v_ns=max(edge), d1_a=max(abs(data["i(vit)"])), br1_a=bridge,
                rv1_a=max(abs(data["i(vimov)"])), q1_vgs_abs_v=max(abs(data["v(g)"])))


def edge_solver(body):
    return swap(body, "method=gear", "method=trap itl4=300")


def stress(test, export=None):
    net, params = circuit(test)
    source, stop, start = stimulus(test)
    body = source + run.OPTS + f".temp {test.temp}\n"
    vendor = test.model == "vendor"
    if vendor and test.source == "edge":
        body = edge_solver(body)
    channel = "i(v.xq2.x1.v_ichannel)" if vendor else "i(v.xq2.vch)"
    nodes = "v(rect) v(chg) v(store) v(hvg) v(src) v(g) i(vif) i(vit) i(vd2) i(vih) i(vimov)".split()
    nodes += [channel] + [f"i(vb{i})" for i in range(1, 5)]
    if PARTS[test.variant]:
        nodes += ["v(uin)", "i(vl)"]
    try:
        data = devices.traces(net, params, body, nodes, stop, test.step_ns * 1e-9, ps=vendor)
    except RuntimeError as error:
        raise RuntimeError(str(test)) from error
    mask = data["time"] >= start
    wave = {k: v[mask] for k, v in data.items()}
    if export:
        export(test, wave, channel)
    return metrics(wave, test, channel)


def impulses():
    for name, src, rs, temp, sign in product(MAIN, ("combo", "legacy"), (2, 42), (85, -20, 25), (1, -1)):
        yield Stress(name, src, temp, sign * 1000, rs)
    for name, src, rs in product(SOFT, ("combo", "legacy"), (2, 42)):
        yield Stress(name, src, 85, 1000, rs)
    for name, src, sign in product(MAIN + SOFT, ("combo", "legacy"), (1, -1)):
        yield Stress(name, src, 85, sign * 4000, 42)
    for src, rs, temp in product(("combo", "legacy"), (2, 42), (85, -20, 25)):
        yield Stress("PCB", src, temp, 1000, rs, "active")


def corners():
    for src, rs, rf, mov in product(("combo", "legacy"), (2, 42), (3.135, 3.465), (387, 473)):
        yield Stress("PCB", src, 85, 1000, rs, rf=rf, mov=mov)
    for src, name, step in product(("combo", "legacy"), ("PCB", "T100"), (1, 2)):
        yield Stress(name, src, step_ns=step)
    for name, sign in product(MAIN + SOFT, (1, -1)):
        yield Stress(name, "eft", 85, sign * 1000, 50, step_ns=1)


def lines():
    for name, mode, temp, sign in product(MAIN, ("cold", "idle", "tx"), (85, -20, 25), (1, -1)):
        yield Stress(name, "line", temp, sign * 253, .5, mode, step_ns=20)


def startup(case):
    name, temp, ramp, state, sign, volts = case
    label, params, net = current_budget.terminal_case((run.R2, temp, ramp, state, sign, volts))
    trial = label, params, modify(net, name)
    data = {k: float(v) for _, k, v in current_budget.port.execute(trial)}
    assert data["kcl_error"] < 1e-6
    return dict(variant=name, temp_c=temp, us=ramp, state=state, sign=sign, volts=volts,
                peak_ma=1e3 * data["j1_peak"], late_ma=1e3 * data["late"], charging_ma=1e3 * data["charging"])


def startups():
    names = MAIN + ("Z100low", "T100low")
    yield from product(names, (85, -20, 25), (30, 50), ("cold", "warm5ms"), (-1, 1), (22.5,))
    yield from product(names, (85,), (10, 100), ("cold",), (-1, 1), (22.5,))


def traffic(case):
    name, load = case
    power = current_budget.power
    event = power.Scenario("mixed", 9.5, load, .5, 64, .1, False, True, tx_every=28)
    label, params, body = power.energy_case(power.storage_model(), "adj", run.R2, event, 2200, 88)
    part = PARTS[name]
    params["loss"] += params["iset"] * (part.ohms if part else 0)
    interval = f"from={power.START} to={power.START + event.frames * event.period}"
    body += f".meas tran rail_rx min v(rail) {interval}\n.meas tran store_rx min v(store) {interval}\n"
    data = {k: float(v) for _, k, v in power.execute((label, params, body))}
    return dict(variant=name, ma=load, drop_v=params["loss"], rail_v=data["rail_rx"],
                store_v=data["store_rx"], store_outage_v=data["store_min"], run_outage=data["run_min"])


def controller(name, jobs, folder):
    import loopback
    import pulse_check
    base = loopback.protection_model
    loopback.protection_model = lambda net, profile: modify(base(net, profile), name)
    try:
        loopback.batch(folder, jobs)
        pulse_check.comparison(name, folder)
    finally:
        loopback.protection_model = base


def vendor_pulses():
    for name, src, rs, temp in product(("PCB", "T100"), ("combo", "legacy"), (2, 42), (-20, 25, 85)):
        yield Stress(name, src, temp, 1000, rs, model="vendor")


def prebias(level, impedance):
    net = swap(combo(level, impedance), "Rlim cap ind", "Rlim iso ind")
    return net + """Vedge edge 0 PWL(0 0 1.999u 0 2u 1)
Scap cap iso edge 0 pulse
.model pulse sw(ron=1m roff=1e10 vt=.5 vh=.01)
Bsetup src hvg I=(9-v(hvg,src))/25*max(0,min(1,1.5-time/1u))
"""


def extra():
    for temp, rs, model in product((85, -20, 25), (2, 42), ("fitted", "vendor")):
        yield Stress("PCB", "prebias", temp, 1000, rs, model=model)
    for temp, src, rs in product((85, -20, 25), ("legacy", "combo"), (2, 42)):
        yield Stress("D24", src, temp, 1000, rs)
    for sign in (-1, 1):
        yield Stress("D24", "eft", 85, sign * 1000, 50, step_ns=1)
    for name in (*MAIN, "D24"):
        if name != "D24":
            yield Stress(name, "legacy", 25, 1000, 2)
        yield Stress(name, "eft", 25, 1000, 50, step_ns=1)


def precise(case):
    import ramp_profile as ramp
    name, us, temp, late = case
    _, params, source = current_budget.terminal_case((run.R2, temp, us, "cold", -1, 22.5))
    net = modify(source.split(".tran ")[0], name) + run.OPTS + f".temp {temp}\n"
    w = transient.simulate(params, net, ramp.PROBES, .006 if late else 150e-6, 100e-9 if late else 2e-9)
    assert np.max(np.abs(w["v(kcl)"])) < 1e-6
    t = (w["time"] - ramp.CONTACT) * 1e6
    current = w["v(draw)"] * 1e3
    window = np.searchsorted(t, 1000 if late else 0)
    i = window + current[window:].argmax()
    return dict(variant=name, us=us, temp_c=temp, late=late, peak_ma=current[i], peak_us=t[i],
                above_3_us=ramp.duration(t[window:], current[window:]))


def refined():
    for name in (*MAIN, "D24", "T100low", "Z100low"):
        yield from product((name,), (10, 30, 50), (85,), (False,))
        yield from product((name,), (30,), (-20,), (False,))
        yield name, 30, 85, True


def lighter():
    for name, temp, rs, src in product(("Tlight", "TlightSoft"), (85, -20), (2, 42), ("combo", "legacy")):
        yield Stress(name, src, temp, 1000, rs)
    for name, sign in product(("Tlight", "TlightSoft"), (1, -1)):
        yield Stress(name, "combo", 85, sign * 4000, 42)
        yield Stress(name, "eft", 85, sign * 1000, 50, step_ns=1)


def light_edges():
    yield from product(("Tlight", "TlightLow"), (10, 30, 50), (-20, 25, 85), (False,))
    yield from product(("Tlight", "TlightLow"), (30,), (-20, 85), (True,))


def narrow():
    for name, src, rs, sign, temp in product(("H100",), ("combo", "legacy"), (2, 42), (1, -1), (-20, 25, 85)):
        yield Stress(name, src, temp, sign * 1000, rs)
    for name, src in product(("Hsoft", "H100"), ("combo", "legacy")):
        yield Stress(name, src, 85, 1000, 2, step_ns=2)
        yield Stress(name, src, 85, 4000, 42)
    for name, sign in product(("H100", "Hsoft"), (1, -1)):
        yield Stress(name, "eft", 85, sign * 1000, 50, step_ns=1)


def narrow_start():
    yield from product(("H100", "Hlow"), (-20, 25, 85), (30, 50), ("cold", "warm5ms"), (-1, 1), (22.5,))
    yield from product(("H100",), (-20, 25, 85), (30,), ("cold", "warm5ms"), (-1, 1), (9.5, 16))


def narrow_edges():
    yield from product(("H100", "Hlow"), (10, 30, 50), (-20, 25, 85), (False,))
    yield from product(("H100", "Hlow"), (30,), (-20, 85), (True,))


def edges():
    for name, model, temp, step in product(("PCB", "H100", "D24"), ("fitted", "vendor"), (85, 25), (1, .2, .05)):
        if name == "D24" and model == "vendor" and step == 1:
            step = .5
        yield Stress(name, "edge", temp, 1000, 50, step_ns=step, model=model)


def slope(case, trap=False):
    name, temp, step = case
    test = Stress(name, "edge", temp, 1000, 50, step_ns=step, model="vendor")
    net, params = circuit(test)
    source, stop, start = stimulus(test)
    body = source + run.OPTS + f".temp {temp}\n"
    if trap:
        body = edge_solver(body)
    data = devices.traces(net, params, body, ["v(src)", "v(xq2.dd)", "v(xq2.s)"], stop, step * 1e-9, ps=True)
    keep = data["time"] >= start
    t = data["time"][keep] * 1e9
    die = data["v(xq2.dd)"] - data["v(xq2.s)"]
    return dict(variant=name, temp=temp, step_ps=step * 1000,
                **rates(t, -data["v(src)"][keep], "package"), **rates(t, die[keep], "die"))


def rates(t, v, node):
    dv, dt = np.diff(v), np.diff(t)
    slopes = np.divide(dv, dt, where=dt > 0, out=np.zeros_like(dt))
    k = abs(slopes).argmax()
    up = (v[1:] <= 400) & (v[:-1] >= 0) & (dt > 0) & (dv > 0)
    peak = np.where(up, slopes, 0).argmax()
    row = dict(raw_abs_v_ns=abs(slopes[k]), raw_time_ns=t[k], raw_v=v[k], raw_step_ps=dt[k] * 1000,
               up_400=slopes[peak], at_v=v[peak], step_ps=dt[peak] * 1000)
    for ps in (100, 200, 500, 1000):
        later = np.interp(t + ps / 1000, t, v)
        row[f"rise_{ps}ps"] = np.max(np.where((v >= 0) & (later <= 400), (later - v) * 1000 / ps, 0))
    return {node + "_" + k: value for k, value in row.items()}


def avalanche(test):
    extra = {}

    def probe(case, data, channel):
        vds = -data["v(src)"]
        bv = 951 * (1 + 9.976e-4 * (case.temp - 25))
        soft = .001 * 40 / np.log(2)
        current = soft / 40 * np.logaddexp(0, (vds - bv) / soft)
        power = np.maximum(0, current * vds)
        extra.update(model_bv_v=bv, av_peak_a=max(current), av_mj=np.trapezoid(power, data["time"]) * 1000,
                     av_rise_k=thermal(data["time"], power))

    return stress(test, probe) | extra


def extremes():
    for name, src, temp, state, sign in product(("PCB", "H100"), ("combo", "legacy"),
                                                (-20, 27, 85), ("active", "inert"), (1, -1)):
        yield Stress(name, src, temp, sign * 4000, 42, state)


def main():
    parser = argparse.ArgumentParser()
    tasks = {"extremes": (avalanche, extremes()),
             "slopet": (lambda case: slope(case, True), product(("H100", "PCB"), (25, 85), (.2, .05, .025))),
             "slope": (slope, product(("H100", "PCB"), (25, 85), (.2, .05, .025))),
             "edges": (stress, edges()), "narrow_start": (startup, narrow_start()), "narrow": (stress, narrow()), "narrow_edges": (precise, narrow_edges()),
             "light": (stress, lighter()), "light_edges": (precise, light_edges()),
             "light_mains": (recovery, [("Tlight", *r[1:]) for r in list(recoveries(1))[:2]]),
             "extra": (stress, extra()), "precise": (precise, refined()),
             "calibration": (calibration, ("open", "short")), "line": (stress, lines()),
             "impulses": (stress, impulses()), "corners": (stress, corners()), "vendor": (stress, vendor_pulses()),
             "start": (startup, startups()), "traffic": (traffic, product(MAIN, (.6, .8, 1.)))}
    parser.add_argument("task", choices=[*tasks, "loop", "recovery"])
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--seconds", type=int, choices=(1, 60), default=1)
    parser.add_argument("--variant", choices=(*MAIN, "Tlight", "H100"), default="T100")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if args.task == "loop":
        if not args.out:
            parser.error("loop needs an output folder")
        controller(args.variant, args.jobs, args.out)
    elif args.task == "recovery":
        cases = recoveries(args.seconds)
        if args.variant == "H100":
            cases = [("H100", *r[1:]) for r in list(cases)[:2]]
        report(recovery, cases, args.jobs)
    else:
        report(*tasks[args.task], args.jobs)


if __name__ == "__main__":
    main()
