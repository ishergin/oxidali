import csv
from dataclasses import dataclass
from itertools import product
import json
from pathlib import Path
import sys

import numpy as np

import power_sweep as power
from h100_traffic import edges
from transient import sweep
from release_h100 import SHORT_PRESS_EDGES, as_table

DATA = Path(__file__).parent / "load_h100"
CYCLES_MS = 4194.304
HANDLERS = ("foreground", "timer_irq", "reference_irq", "sampler_irq", "wire_service", "service_irq")
PEERS = ((24,0), (24,0x010000), (16,0xff))
TRAFFIC_MS, OBSERVED_MS = 145, 205


@dataclass(frozen=True)
class Recording:
    bins: list
    drive: list
    frames_ms: list

    @property
    def busy(self):
        return slice(int(self.frames_ms[0]), int(self.frames_ms[0]) + TRAFFIC_MS)


def verify(record, timer_ms):
    if not timer_ms or list(map(float, timer_ms)) != list(range(len(timer_ms))):
        raise ValueError("the load record has a gap in timer_ms")
    if len(record.bins) < record.frames_ms[0] + OBSERVED_MS:
        raise ValueError(f"the load record ends at {len(record.bins)} ms, inside the observed window")
    for name in ("timer_irq", "wire_service"):
        if not any(float(row[name]) for row in record.bins[record.busy]):
            raise ValueError(f"the load record has no {name} during the traffic")
    return record


def read(folder=None):
    data = folder or DATA
    filename = "pa1_edges.csv" if folder else "pa1_nominal.csv"
    with (data/"load_bins.csv").open() as stream:
        bins = list(csv.DictReader(stream))
    with (data/filename).open() as stream:
        drive = [(float(r["bus_us"])*1e-6,int(r["pa1"])) for r in csv.DictReader(stream)]
    if len(drive) != SHORT_PRESS_EDGES or sum(int(r["i2c_data"]) for r in bins) != (0 if folder else 161):
        raise ValueError("missing controller activity")
    summary = json.loads((data/"cycle_summary.json").read_text())
    start = round(summary["timer_start_ms"])
    placed = [dict.fromkeys(bins[0], "0") for _ in range(start)] + bins
    return verify(Recording(placed, drive, summary["frames_ms"]), [r["timer_ms"] for r in bins])


def cycles(row):
    missing = [name for name in HANDLERS if row.get(name) in (None, "")]
    if missing:
        raise ValueError(f"the load record has no column {', '.join(missing)}")
    return sum(float(row[name]) for name in HANDLERS)


def series(record, tag, clock=CYCLES_MS):
    values = []
    for ms, row in enumerate(record.bins):
        cpu = .24 + .53 * min(1,cycles(row)/clock)
        adc = .05 if int(row["adc_data"]) else 0.
        i2c = min(1.,int(row["i2c_data"]) * 9 / 52)
        local = tag + i2c * 3.3/4.7 if tag and record.busy.start <= ms < record.busy.stop else 0.
        values.append(cpu + adc + local + .08)
    return values


def port(loads,record,tag):
    wave = [(ms*.001+i*333.4e-6,q) for ms,(bits,word) in zip(record.frames_ms,PEERS,strict=True) for i,q in edges(bits,word)]
    wave = sorted(wave + record.drive)
    supply = power.pwl("signal","signal",wave) + power.pwl("command","cmd",record.drive)
    supply += power.pwl("current","load",[(i*.001+.00001,q*.001) for i,q in enumerate(loads)])
    supply += "Voutage outage 0 0\nVservice service 0 9.5\n"
    if tag:
        supply += "S31 rail nfc enable 0 gpio\nC31 nfc 0 100n ic=0\n"
        supply += ".model gpio sw(vt=.5 vh=.01 ron=40 roff=1g)\nVenable enable 0 pulse(0 1 1 1u 1u .140 2)\n"
    return supply


def measurements(model,record):
    start,stop = record.drive[0][0],record.drive[-1][0]
    traffic = record.busy.start/1000
    observed = traffic + OBSERVED_MS/1000
    body = model + f".tran 30u {observed+.06:.3f} 0 30u uic\n"
    for k in ("rail","store","run"):
        body += f".meas tran {k}_min min v({k}) from={traffic:.3f} to={observed:.3f}\n"
    body += f".meas tran store_tx find v(store) at={start:.8f}\n"
    body += f".meas tran store_tx_min min v(store) from={start:.8f} to={stop:.8f}\n"
    return body


def experiment(case):
    tag,eff,extra,folder,clock = case
    record = read(folder)
    loads = np.array(series(record,tag,clock/1e3)) + extra
    model = power.storage_model() + port(loads,record,tag)
    params = power.power_params("adj_120r")
    iset = power.lt_current(120,"minimum")
    params.update(iset=iset,loss=3+100*iset,eff=eff,leak="45u")
    values = {k:float(v) for _,k,v in power.execute(("replay",params,measurements(model,record)))}
    if not {"store_min","store_tx_min","store_tx","run_min","rail_min"}.issubset(values):
        raise ValueError("incomplete replay")
    return dict(tag_ma=tag,efficiency=eff,extra_ma=extra,mean_ma=round(float(loads[record.busy].mean()),5),
                peak_bin_ma=round(float(loads.max()),5),**values)


if __name__=="__main__":
    folder = Path(sys.argv[2]) if len(sys.argv) > 2 else None
    clock = int(sys.argv[3]) if folder else 4194304
    cases=product((0,) if folder else (0,.24,.4),(.5,.65),(0,.2),[folder],[clock])
    as_table(Path(sys.argv[1]), sweep(experiment,cases,2))
