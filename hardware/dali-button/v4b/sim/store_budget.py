import argparse
from itertools import product

import numpy as np

from netlist import swap
from linked_tx import analog, device_values, commands, Trial, CORNERS, power_params, run, TX, END, WORD
from transient import simulate, save, sweep

START = 0.020
DURATION = END - TX
AFTER = START + DURATION + 0.00248
ERR = 0.030


def stimulus(history):
    transitions = [t + START - TX for t, _ in commands(WORD)]
    if history == "retry":
        prior = [t - TX + 0.0001 for t, _ in commands(WORD) if t - TX < 0.0135]
        if len(prior) % 2:
            prior.append(0.0136)
        transitions = prior + [0.014, 0.015296] + transitions
    ctrl = run.drv(transitions, 1).replace("Vdrv drv", "Vcmd cmd")
    if history == "idle":
        return ctrl + "Vload load 0 PWL(0 .3m 19.999m .3m 20m 1.5m)\n"
    return ctrl + "Vload load 0 1.5m\n"


def sample(case):
    p, b, t, bus, threshold, gain, history = case
    x = Trial(p, b, t, bus, (threshold - ERR) / gain)
    params = run.BASE | power_params(b + f"_{run.R2}r") | device_values(x)
    net = analog()
    if history == "idle":
        net = swap(net, "I={iset}*ltfrac", "I=v(charge)*{iset}*ltfrac")
        net += "Vcharge charge 0 PWL(0 0 19.999m 0 20m 1)\n"
    net += run.bus(bus, "100n") + stimulus(history) + f".temp {t}\n" + run.OPTS
    w = simulate(params, net, "v(store) v(vdrive) v(rail) v(run)".split(), AFTER, 1e-6)
    sel = w["time"] >= START
    lowest = min(w["v(store)"][sel])
    measured = lowest * gain - ERR
    return dict(
        case=f"{x.case}_{threshold}_{gain}_{history}",
        corner=p.label,
        buck=b,
        temp_c=t,
        bus_v=bus,
        history=history,
        threshold_v=threshold,
        gain=gain,
        initial_v=x.initial,
        at_tx_v=np.interp(START, w["time"], w["v(store)"]),
        store_min=lowest,
        adc_low_v=measured,
        hold_ok=int(measured >= 4.95),
        old_hold_ok=int(measured >= 5.5),
        vdrv_min=min(w["v(vdrive)"][sel]),
        rail_min=min(w["v(rail)"][sel]),
        run_min=min(w["v(run)"][sel]),
    )


def scenarios():
    for p, b, t, v, g in product([CORNERS[1], CORNERS[3]], ["fixed", "adj"], [-20, 85], [9.5, 10, 22.5], [0.96, 1.04]):
        for threshold, history in [(6.0, "idle"), (6.1, "idle"), (6.5, "idle"), (6.0, "retry"), (7.2, "retry")]:
            yield p, b, t, v, threshold, g, history


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--jobs", type=int, default=6)
    save("store_budget", sweep(sample, list(scenarios()), cli.parse_args().jobs))
