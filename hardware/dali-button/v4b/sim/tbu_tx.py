import subprocess
import sys
from dataclasses import dataclass
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import numpy as np

import devices
import f1_review as f1
import linked_tx as tx
import pulse_review as pr
import run
import tx_timer as clock
from netlist import swap
from tbu_study import Part, blocker, insert
from transient import cross


@dataclass(frozen=True)
class Tx:
    p: Part
    bus: float
    line: int
    corner: int = 0
    src: float = .25
    c14: int = 330
    sign: int = 1
    step_ns: float = 125

    def trial(self):
        return tx.Trial(tx.CORNERS[self.corner], "adj", self.p.temp, self.bus, min(13, self.bus-3.5),
                        .60, self.line, source=self.src)

    def row(self):
        return vars(self.p) | {k: v for k, v in vars(self).items() if k != "p"}


def source(x, edges):
    feed = run.bus(x.bus, f"{x.line}n").replace("min(0.25,", f"min({x.src},")
    if x.sign < 0:
        feed = feed.replace("pa", "tmp").replace("pb", "pa").replace("tmp", "pb")
    ctrl = run.drv(edges, 1).replace("Vdrv drv", "Vcmd cmd")
    return feed + ctrl + f"Vload load 0 .60m\n.temp {x.p.temp}\n" + run.OPTS


def wave(x, edges, stop, step, passive=False):
    part = x.p
    dev = tx.device_values(x.trial())
    params = run.BASE | tx.power_params("adj_120r") | dev | dict(rf=part.fuse, c14=dev["c14"]*x.c14/330)
    net = insert(pr.modify(tx.analog(), "H100"), part)
    if passive:
        direct = f"Vup pf pri 0\nVif tb daf 0\nRtbu pri tb {part.resistance}\nVzero offb 0 0\n"
        net = swap(net, blocker(part), direct)
    else:
        net = swap(net, "Btimer 0 mem I=1n*", "Btimer 0 mem I=(time>0.9m ? 1n : 0)*")
    w = devices.traces(net, params, source(x, edges), ["v(rail)", "v(vbus)", "i(vif)", "v(rxo)", "v(offb)",
                                                      "v(store)", "v(pri)", "v(tb)"], stop, step)
    w["v(vbus)"] = w["v(vbus)"] * x.sign
    return w


def edge(x):
    w = wave(x, [tx.TX], tx.TX+300e-6, x.step_ns*1e-9, True)
    sel = w["time"] >= tx.TX
    t = w["time"][sel]
    i = abs(w["i(vif)"][sel])
    v = w["v(vbus)"][sel]
    falls, _ = cross(t, v, 8.)
    extra = {f"over_{ma}_ns": f1.duration(t, i > x.p.trigger*ma/500)*1e3 for ma in [500, 750, 1000]}
    return x.row() | extra | dict(rt=x.p.resistance, trip_a=x.p.trigger, peak_a=max(i),
        low_v=v[-1], low_ok=v[-1] <= 4.5, at8_us=(falls[0]*1e6-1000 if len(falls) else ""),
        pd_mw=1000*x.p.resistance*i[-1]**2, margin_ma=1000*(x.p.trigger-max(i)))


def probe(x):
    w = wave(x, [tx.TX], tx.TX+300e-6, x.step_ns*1e-9)
    at = w["time"][w["v(offb)"]>.5]
    return x.row() | dict(tripped=bool(len(at)), trip_us=at[0]*1e6-1000 if len(at) else "",
        min_v=min(w["v(vbus)"][w["time"]>tx.TX]), end_v=w["v(vbus)"][-1],
        setup_included_max_drop_v=max(abs(w["v(pri)"]-w["v(tb)"])), rx_end_v=w["v(rxo)"][-1])


def plan_for(x, path):
    w = wave(x, [tx.TX], tx.TX+80e-6, x.step_ns*1e-9)
    first = clock.echoes(w, 0)[0]
    return clock.schedule(path, first)


def verify_plan(w, ticks, path):
    try:
        observed = clock.echoes(w, 0)
        return len(observed) == len(ticks) and np.array_equal(ticks, clock.schedule(path, observed-ticks))
    except (AssertionError, subprocess.CalledProcessError):
        return False


def frame(args):
    path, x = args
    ticks = plan_for(x, path)
    w = wave(x, tx.TX+ticks/clock.HZ, tx.END+.002, x.step_ns*1e-9)
    sel = w["time"] >= tx.TX-1e-5
    t = w["time"][sel]
    levels = [b for digit in "1"+f"{tx.WORD:024b}" for b in (int(digit),1-int(digit))]
    mid = tx.TX + (np.arange(len(levels))+.5)*tx.CYCLE
    line = np.interp(mid, t, w["v(vbus)"][sel])
    echo = np.interp(mid, t, w["v(rxo)"][sel])
    lo = np.array(levels, bool)
    blocked = w["v(offb)"][sel]>.5
    trip = t[blocked]
    timing = tx.intervals(x.trial(), t, w["v(vbus)"][sel], 0)
    return x.row() | dict(trip_count=np.count_nonzero(np.diff(blocked.astype(int))>0),
        trip_us=trip[0]*1e6-1000 if len(trip) else "", peak_a=max(abs(w["i(vif)"][sel])),
        low_v=max(line[lo]), high_v=min(line[~lo]), rx_errors=sum((echo<1.65)!=lo),
        low_errors=sum(line[lo]>4.5), high_errors=sum(line[~lo]<9.5), plan_agrees=verify_plan(w, ticks, path),
        min_rail=min(w["v(rail)"][sel]), stuck=blocked[-1]) | timing


def edges():
    for temp, bus, line, r in product((-20, 25, 85), (9.5, 16, 22.5), (1, 10, 47, 100), (7, 8)):
        yield Tx(Part("ak", temp, r), bus, line)
    for temp, bus, corner, sign in product((-20, 25, 85), (16, 22.5), (1, 2, 3), (1, -1)):
        yield Tx(Part("ak", temp), bus, 100, corner, sign=sign)
    for temp, fuse, src in product((-20, 25, 85), (.15, 3.3), (.05, .125, .25)):
        yield Tx(Part("ak", temp, fuse=fuse), 22.5, 100, src=src)


def fast():
    for bus, line, delay in product((16, 22.5), (47, 100), (30, 800)):
        yield Tx(Part("ak", 85, delay_ns=delay), bus, line, 2, step_ns=25)
    for cap in (330, 470, 680):
        yield Tx(Part("ak", 85), 22.5, 100, 2, c14=cap, sign=-1, step_ns=50)


def critical():
    for bus, delay, reset in product((16, 22.5), (30, 800), (12, 20)):
        yield Tx(Part("ak", 85, delay_ns=delay, reset_v=reset), bus, 100, 2, step_ns=250)


def probes():
    for temp, bus, line in product((25, 85), (16, 22.5), (10, 47, 100)):
        for threshold, delay in ((.5, 30), (.75, 30), (1., 30), (.5, 200), (.5, 800)):
            yield Tx(Part("ak", temp, threshold=threshold, delay_ns=delay), bus, line, step_ns=100)


def frames():
    for temp, bus, line in product((25, 85), (16, 22.5), (10, 100)):
        for threshold, delay in ((.5, 30), (.75, 30), (.5, 800)):
            yield Tx(Part("ak", temp, threshold=threshold, delay_ns=delay), bus, line, step_ns=500)
    yield Tx(Part("ak"), 9.5, 100, step_ns=500)
    yield Tx(Part("ak"), 9.506, 100, step_ns=500)
    yield Tx(Part("ak", -20), 22.5, 100, step_ns=500)


def alternative(args):
    _, x = args
    try:
        return frame(args) | dict(rejected_first_us="")
    except subprocess.CalledProcessError as error:
        if error.returncode != 1:
            raise
    w = wave(x, [tx.TX], tx.TX+80e-6, x.step_ns*1e-9)
    delay_us = 1e6*clock.echoes(w, 0)[0]/clock.HZ
    if delay_us <= 64:
        raise ValueError("unexplained rejection")
    return x.row() | dict(plan_agrees=False, rejected_first_us=delay_us)


def alternatives():
    for temp, corner in product((85, -20), (2, 3)):
        for c14 in (470, 680):
            yield Tx(Part("ak", temp), 22.5, 100, corner, c14=c14, step_ns=500)
    for line in (47, 100):
        yield Tx(Part("ak", 85), 22.5, line, 2, src=.125, step_ns=500)


def tuning():
    for c14, temp, corner in product((470, 680, 1000, 1500), (-20, 25, 85), (0, 2, 3)):
        yield Tx(Part("ak", temp), 22.5, 100, corner, c14=c14)
    for step in (10, 25, 50, 125):
        yield Tx(Part("ak"), 22.5, 100, step_ns=step)


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        path = Path(folder)/"replay"
        clock.compile_plan(path)
        choices = {"alternatives": (alternative, product([path], alternatives())), "fast": (probe, fast()), "critical": (frame, product([path], critical())), "frame": (frame, product([path], frames())), "edge": (edge, edges()),
                   "probe": (probe, probes()), "tuning": (edge, tuning())}
        pr.report(*choices[sys.argv[1]], 2)
