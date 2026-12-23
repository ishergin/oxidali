import argparse
from dataclasses import replace
from itertools import product


import run
from linked_tx import analog, device_values, CORNERS, Trial, power_params
from plug import Line, feeder, contact, PROFILES, protection_model, parameters
from transient import cross, simulate, save, sweep


def cold(x):
    profile = PROFILES["current"]
    line = Line(v=x.bus)
    net = protection_model(analog(False), profile)
    model = net + feeder(line) + contact(line, 1, "once")
    params = parameters(profile) | power_params(x.buck + f"_{run.R2}r") | device_values(x)
    params.update(vcb0=0, vst0=0, vbuf0=0)
    model += f"Vcmd cmd 0 0\nVload load 0 {x.load}m\n.temp {x.temp}\n" + run.OPTS
    probes = "v(store) v(run) v(rail) v(vdrive) v(vbus) v(draw) v(rect) v(gate2)".split()
    return simulate(params, model, probes, 1.3, x.step)


def evaluate(x):
    w = cold(x)
    t = w["time"]
    active = t >= 1e-3

    def first(node, threshold):
        values = cross(t, w["v(" + node + ")"], threshold)[0]
        return round((values[0] - 1e-6) * 1e3, 5) if len(values) else ""

    return dict(
        case=f"{x.case}_{x.part.store}u",
        buck=x.buck,
        bus_v=x.bus,
        temp_c=x.temp,
        cstore_uf=x.part.store,
        corner=x.part.label,
        step_us=x.step * 1e6,
        gate2_4_ms=first("gate2", 4),
        vdrv_4v5_ms=first("vdrive", 4.5),
        run_ms=first("run", 1.23),
        rail_3_ms=first("rail", 3),
        store_6v5_ms=first("store", 6.5),
        store_6v0_ms=first("store", 6.0),
        store_6v0_low_ms=first("store", 6.03 / 0.96),
        store_adc_low=0.96 * w["v(store)"][-1] - 0.03,
        peak_after_1ms_ma=max(w["v(draw)"][active]) * 1e3,
        rail_end_v=w["v(rail)"][-1],
        store_end_v=w["v(store)"][-1],
        run_edges=len(cross(t, w["v(run)"], 1.23)[0]),
    )


def cases():
    for b, v, t, c in product(["adj", "fixed"], [9.5, 10, 16, 22.5], [-20, 25, 85], [88, 176]):
        yield Trial(replace(CORNERS[0], store=c), b, t, v, 0, 0.3, step=40e-6)
    for b in ["adj", "fixed"]:
        yield Trial(replace(CORNERS[0], store=88), b, 25, 16, 0, 0.3, step=10e-6)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--jobs", type=int, default=5)
    save("plug_start", sweep(evaluate, list(cases()), p.parse_args().jobs))
