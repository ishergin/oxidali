import csv
from itertools import product
from pathlib import Path
import sys

import numpy as np

import power_sweep as power
from h100_traffic import edges
from transient import sweep
from release_h100 import SHORT_PRESS_EDGES, as_table

DATA = Path(__file__).parent / "load_h100"
CYCLES_MS = 4194.304
RECORDED_EDGES = 46
HANDLERS = ("foreground", "timer_irq", "reference_irq", "wire_service", "service_irq")
PEERS = ((995,24,0), (1018,24,0x010000), (1076,16,0xff))


def read(folder=None):
    data = folder or DATA
    filename = "pa1_edges.csv" if folder else "pa1_nominal.csv"
    with (data/"load_bins.csv").open() as stream:
        bins = list(csv.DictReader(stream))
    with (data/filename).open() as stream:
        drive = [(float(r["bus_us"])*1e-6,int(r["pa1"])) for r in csv.DictReader(stream)]
    if len(drive) != (SHORT_PRESS_EDGES if folder else RECORDED_EDGES) or sum(int(r["i2c_data"]) for r in bins) != (0 if folder else 161):
        raise ValueError("missing controller activity")
    return bins, drive


def series(bins, tag, clock=CYCLES_MS):
    values = []
    for row in bins:
        cycles = sum(float(row.get(k, 0)) for k in HANDLERS)
        cpu = .24 + .53 * min(1,cycles/clock)
        adc = .05 if int(row["adc_data"]) else 0.
        i2c = min(1.,int(row["i2c_data"]) * 9 / 52)
        local = tag + i2c * 3.3/4.7 if tag and 1000 <= int(row["timer_ms"]) < 1140 else 0.
        values.append(cpu + adc + local + .08)
    return values


def port(loads,drive,tag):
    wave = [(ms*.001+i*333.4e-6,q) for ms,bits,word in PEERS for i,q in edges(bits,word)]
    wave = sorted(wave + drive)
    supply = power.pwl("signal","signal",wave) + power.pwl("command","cmd",drive)
    supply += power.pwl("current","load",[(i*.001+.00001,q*.001) for i,q in enumerate(loads)])
    supply += "Voutage outage 0 0\nVservice service 0 9.5\n"
    if tag:
        supply += "S31 rail nfc enable 0 gpio\nC31 nfc 0 100n ic=0\n"
        supply += ".model gpio sw(vt=.5 vh=.01 ron=40 roff=1g)\nVenable enable 0 pulse(0 1 1 1u 1u .140 2)\n"
    return supply


def measurements(model,drive):
    start,stop=drive[0][0],drive[-1][0]
    body = model + ".tran 30u 1.260 0 30u uic\n"
    for k in ("rail","store","run"):
        body += f".meas tran {k}_min min v({k}) from=.995 to=1.20\n"
    body += f".meas tran store_tx find v(store) at={start:.8f}\n"
    body += f".meas tran store_tx_min min v(store) from={start:.8f} to={stop:.8f}\n"
    return body


def experiment(case):
    tag,eff,extra,folder,clock = case
    bins,drive = read(folder)
    loads = np.array(series(bins,tag,clock/1e3)) + extra
    model = power.storage_model() + port(loads,drive,tag)
    params = power.power_params("adj_120r")
    iset = power.lt_current(120,"minimum")
    params.update(iset=iset,loss=3+100*iset,eff=eff,leak="45u")
    values = {k:float(v) for _,k,v in power.execute(("replay",params,measurements(model,drive)))}
    if not {"store_min","store_tx_min","store_tx","run_min","rail_min"}.issubset(values):
        raise ValueError("incomplete replay")
    return dict(tag_ma=tag,efficiency=eff,extra_ma=extra,mean_ma=round(float(loads[995:1140].mean()),5),
                peak_bin_ma=round(float(loads.max()),5),**values)


if __name__=="__main__":
    folder = Path(sys.argv[2]) if len(sys.argv) > 2 else None
    clock = int(sys.argv[3]) if folder else 4194304
    cases=product((0,) if folder else (0,.24,.4),(.5,.65),(0,.2),[folder],[clock])
    as_table(Path(sys.argv[1]), sweep(experiment,cases,2))
