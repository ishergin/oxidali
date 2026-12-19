import argparse
from dataclasses import replace
from itertools import product
import numpy as np

import run
from linked_tx import Trial, CORNERS, device_values, analog, power_params, END, TX, commands, intervals, release_offset
from transient import save, simulate, sweep, cross

START = 1.2
WORD = 0x008002
STOP = START + END - TX + 0.00248


def deck(x, offset):
    params = run.BASE | power_params(x.buck + f"_{run.R2}r") | device_values(x)
    params.update(vcb0=0, vst0=0, vbuf0=0)
    ctrl = run.drv([t + START - TX for t, _ in commands(WORD, offset)], 1).replace("Vdrv drv", "Vcmd cmd")
    load = "Vload load 0 PWL(0 .30m 1.199999 .3m 1.2 1.5m 1.22333 1.5m 1.22334 .30m)\n"
    model = analog(False) + run.bus(9.5 + 2e-3 * run.BUDGET_MA, "100n").replace("min(0.25,", f"min({x.source},")
    return params, model + ctrl + load + f".temp {x.temp}\n" + run.OPTS


def capture(x, offset):
    params, model = deck(x, offset)
    points = " ".join(f"{START + k * 1e-6:.9f} 0" for k in range(-4, 80))
    model += f"Vbreak dummy 0 PWL(0 0 {points})\n"
    nodes = "v(store) v(rail) v(vbus) v(run) v(vdrive) v(rxo)".split()
    return simulate(params, model, nodes, STOP + 0.25, 20e-6)


def episode(x, offset):
    w = capture(x, offset)
    t = w["time"]
    sel = (t >= START - 1e-6) & (t < STOP)
    times = intervals(x, t[sel] - START + TX, w["v(vbus)"][sel], offset)
    first = cross(t[sel], w["v(rxo)"][sel], 1.65)[0][0]
    start = np.interp(START, t, w["v(store)"])
    observed = 0.96 * start - 0.03
    low = min(w["v(store)"][sel])
    return dict(
        case=x.case,
        buck=x.buck,
        corner=x.part.label,
        temp_c=x.temp,
        source_ma=x.source * 1000,
        effective_uf=x.part.store,
        store_v=start,
        adc_low_v=observed,
        admitted=int(observed >= 6.0),
        store_min_v=low,
        hold_low_v=0.96 * low - 0.03,
        rail_min_v=min(w["v(rail)"][sel]),
        run_min_v=min(w["v(run)"][sel]),
        vdrv_min_v=min(w["v(vdrive)"][sel]),
        ready_after_ms=ready(t, w["v(store)"]),
        offset_us=offset,
        echo_delay_us=(first - START) * 1e6,
        **times,
    )


def ready(t, v):
    indices = np.flatnonzero((t >= STOP) & (0.96 * v - 0.03 >= 6.0))
    return (t[indices[0]] - STOP) * 1e3 if len(indices) else ""


def evaluate(x):
    row = episode(x, 0)
    offset = release_offset(24 + int(np.ceil(row["echo_delay_us"])))
    return episode(x, offset) if offset else row


def scenarios():
    for b, p, t, f in product(["fixed", "adj"], [0, 1, 3], [-20, 25, 85], [0.05, 0.25]):
        yield Trial(replace(CORNERS[p], store=[88, 80, 88, 72][p]), b, t, 9.5, 0, source=f, step=20e-6, tag="cold")


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--jobs", type=int, default=3)
    save("low_bus", sweep(evaluate, list(scenarios()), cli.parse_args().jobs))
