import sys
from itertools import product
from pathlib import Path

import numpy as np

import devices
import fault_screen as fs
import pulse_review as pr
from netlist import swap
import run

PTC = (.6, 1.9, 2.)
SERIES = (3.3, *PTC)
TBU = (7., 8., 10.7, 12.2)
TEMPS = (-20, 25, 85)


def duration(t, mask):
    edges = np.diff(np.r_[0, mask, 0])
    start = np.flatnonzero(edges == 1)
    end = np.flatnonzero(edges == -1) - 1
    return max(t[end] - t[start], default=0.) * 1e6


def tx(case, variant="H100"):
    rf, temp, hi, *opts = case
    ns = opts[0] if opts else 50
    params = run.BASE | dict(rf=rf, vcb0=min(9.5, hi - 1.5), vst0=min(13, hi - 4))
    src = run.bus(hi, "100n") + run.drv([80e-6, 497e-6]) + run.OPTS + f".temp {temp}\n"
    data = devices.traces(pr.modify(devices.BOARD, variant), params, src,
                          ["v(vbus)", "i(vif)"], 620e-6, ns * 1e-9)
    t = data["time"]
    i = data["i(vif)"]
    low = (t > 300e-6) & (t < 490e-6)
    bus = data["v(vbus)"]
    if opts:
        return dict(rf=rf, temp=temp, hi=hi, ns=ns, low_max_v=max(bus[low]), low_min_v=min(bus[low]),
                    peak_a=max(abs(i)), over_500ma_us=duration(t, abs(i) > .5))
    return dict(rf=rf, temp=temp, hi=hi, low_v=max(bus[low]), low_a=max(abs(i[low])),
                peak_a=max(abs(i)), above_500ma_us=duration(t, abs(i) > .5),
                above_750ma_us=duration(t, abs(i) > .75), above_1a_us=duration(t, abs(i) > 1),
                swing_mv=np.ptp(bus[low]) * 1000, low_ok=max(bus[low]) <= 4.5, restored=bus[-1])


def mains_edge(case):
    rf, polarity, level, failed = case
    test = pr.Stress("H100", "line", 85, polarity * level, .5, "cold", rf)
    net, params = pr.circuit(test)
    src = pr.stimulus(test)[0]
    src = swap(src, str(fs.PEAK_MAINS * polarity), str(level * np.sqrt(2) * polarity))
    if failed:
        net = fs.fault_path(net, "short", "SMAJ28CA")
    w = devices.traces(net, params, src + run.OPTS + ".temp 85\n",
                       ["i(vif)", "v(rect)", "v(uin)", "v(chg)"], 10e-6, 1e-9)
    current = abs(w["i(vif)"])
    return dict(rf=rf, sign=polarity, vac=level, short_q2=failed, peak_a=max(current), rect_v=max(w["v(rect)"]),
                u1_v=max(w["v(uin)"] - w["v(chg)"]), over_500ma_us=duration(w["time"], current > .5),
                over_7a_us=np.trapezoid(1. * (current > 7), w["time"]) * 1e6,
                energy_mj=np.trapezoid(current ** 2 * rf, w["time"]) * 1e3)


def short(case):
    data = mains_edge((*case, 253, True))
    return {k: data[k] for k in ("rf", "sign", "peak_a", "rect_v", "over_7a_us", "energy_mj")}


def stress(case):
    row = pr.stress(case)
    if case.rf != 3.3:
        for key in ["f1_curve_w", "f1_ratio", "f1_above_680_us"]:
            row[key] = ""
    return row


def surges():
    for rf, t, sign, z, mov in product(SERIES, TEMPS, [-1, 1], [2, 42], [387, 473]):
        yield pr.Stress("H100", "combo", t, sign * 1000, z, rf=rf, mov=mov, step_ns=10)


def line():
    for rf, sign, mode in product(SERIES, [-1, 1], ["cold", "idle", "tx"]):
        yield pr.Stress("H100", "line", 85, sign * 253, .5, mode, rf, step_ns=25)


def blocking(case):
    rf, polarity, rs, delay, cap, threshold = case
    test = pr.Stress("H100", "combo", 25, polarity * 1000, rs, rf=rf)
    net, params = pr.circuit(test)
    src = pr.stimulus(test)[0] + run.OPTS + ".temp 25\n"
    w = devices.traces(net, params, src, ["i(vif)"], 12e-6, 2e-9)
    trip = w["time"][abs(w["i(vif)"]) > threshold][0] + delay * 1e-6
    switch = (f"Vblock bl 0 PWL(0 0 {trip} 0 {trip + 100e-9} 1)\n"
              "Bswitch pl pfr I=v(pl,pfr)*((1-v(bl))/{rf}+v(bl)/100k)\nCf pl pfr " + str(cap) + "p")
    model = swap(net, "Rf pl pfr {rf}", switch)
    data = devices.traces(model, params, src, ["v(pl)", "v(pfr)", "i(vif)"], 20e-6, 1e-9)
    volts = abs(data["v(pl)"] - data["v(pfr)"])
    settled = data["time"] > trip + 1e-6
    return dict(rf=rf, polarity=polarity, source_ohm=rs, delay_us=delay, cap_pf=cap,
                trigger_a=threshold, trip_us=trip * 1e6,
                max_v=max(volts), after_1us_v=max(volts[settled]), peak_a=max(abs(data["i(vif)"])))


def main(task):
    if task == "deck":
        Path(__file__).with_name("board_h100.inc").write_text(pr.modify(devices.BOARD, "H100"))
        return
    trials = {"mains_edge": (mains_edge, product(SERIES + TBU, [-1, 1], [230, 253], [False, True])),
              "step": (tx, product((.6, 1.9, 3.3, 7.), [85], [22.5], [10, 25, 50])),
              "blocking": (blocking, product((7., 10.7), [-1, 1], [2, 42], [.2, 1.], [5], [.75])),
              "sensitivity": (blocking, product((7., 10.7), [1], [2], [.2, 1.], [1, 20, 50], [.5, 1.])),
              "tx": (tx, product(SERIES + TBU, TEMPS, [9.5, 16, 22.5])),
              "short": (short, product(SERIES, [-1, 1])), "line": (stress, line()),
              "surge": (stress, surges())}
    pr.report(*trials[task], 5)


if __name__ == "__main__":
    main(sys.argv[1])
