import csv
from pathlib import Path

import numpy as np

import devices
import pulse_review as pr
import run
import tbu_pulse as surge
import tbu_tx as tx
from tbu_study import Part

OUT = Path(__file__).with_name("tbu")


def reference():
    body = run.bus(22.5, "100n") + run.drv([80e-6, 497e-6]) + run.OPTS + ".temp 25\n"
    params = run.BASE | dict(rf=7., vcb0=9.5, vst0=13)
    data = devices.traces(pr.modify(devices.BOARD, "H100"), params, body, ["v(vbus)", "i(vif)"], 620e-6, 50e-9)
    i = abs(data["i(vif)"])
    t = data["time"]*1e6
    yield dict(window="setup", time_us=t[i.argmax()], peak_a=max(i))
    for name, a, b in (("on", 80, 497), ("off", 497, 620)):
        sel = (t>=a) & (t<b)
        yield dict(window=name, time_us=t[sel][i[sel].argmax()], peak_a=max(i[sel]))


def scope():
    result = {}
    for name, line, corner in [("normal", 100, 0), ("fast", 100, 2), ("short", 47, 2)]:
        x = tx.Tx(Part("ak", 85), 16, line, corner)
        w = tx.wave(x, [tx.tx.TX], tx.tx.TX+55e-6, 25e-9)
        result[name] = w
    for name in ("down", "mov", "ak"):
        result[name] = surge.impulse((Part(name, 25), 1000, 2, 5, "combo"))
    return result


def export(waves):
    contents = []
    for name, w in waves.items():
        bus = "v(rxo)" in w
        t0 = 1000 if bus else 0
        grid = np.linspace(0, 50 if bus else 80, 1001)
        columns = [w["v(vbus)"], w["i(vif)"], w["v(offb)"], abs(w["v(pri)"]-w["v(tb)"])]
        last = w["v(rxo)"] if bus else w["i(vup)"]
        series = [np.interp(grid, w["time"]*1e6-t0, y) for y in [*columns, last]]
        for row in zip(grid, *series):
            contents.append([name, *[f"{v:.7g}" for v in row]])
    with (OUT/"traces.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["case","us","bus_v","path_a","blocked","drop_v","rx_v_or_upstream_a"])
        writer.writerows(contents)


if __name__ == "__main__":
    with (OUT/"reference.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, ["window", "time_us", "peak_a"], lineterminator="\n")
        writer.writeheader()
        writer.writerows(reference())
    export(scope())
