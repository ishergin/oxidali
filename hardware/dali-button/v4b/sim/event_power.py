import csv
import sys
from concurrent.futures import ThreadPoolExecutor
from itertools import product

from run import R2
from power_sweep import START, VARIANTS, Scenario, energy_case, execute, pwl, storage_model


def event_stimulus(case, active_ms, peak):
    edges = []
    events = range(case.tx_every // 2, case.frames, case.tx_every)
    for index in events:
        start = START + index * case.period - 0.001
        edges.extend([(start, 1), (start + active_ms / 1000, 0)])
    return (pwl("active", "active", edges) +
            f"Bapp load 0 V=0.2m+{case.load-.2:.3f}m*ramp((v(rail)-2.7)/0.2)+{peak-case.load:.3f}m*v(active)\n")


def cases():
    model = storage_model()
    profiles = [(0, 0), (5, 24), (5, 45), (5, 100), (1.5, 24), (1.5, 45), (3, 24), (3, 45)]
    for variant, cap, current, (peak, active) in product(VARIANTS, (88, 176), (.3, .6), profiles):
        name = f"rx{current:g}ma_tx{peak:g}ma_{active}ms"
        run = Scenario(name, 9.5, current, .50, 211, .1, False, True, tx_every=28)
        label, params, circuit = energy_case(model, variant, R2, run, 2200, cap)
        before, orig = circuit.split("Vload load 0 ")
        load = event_stimulus(run, active, peak) if active else f"Bapp load 0 V=0.2m+{current-.2:.3f}m*ramp((v(rail)-2.7)/0.2)\n"
        body = before + load + orig.split("\n", 1)[1]
        end = START + run.frames * run.period
        body += f".meas tran active_min min v(store) from={START} to={end}\n"
        body += f".meas tran rail_tx_min min v(rail) from={START} to={end}\n"
        body += f".meas tran run_tx_min min v(run) from={START} to={end}\n"
        yield label, params, body


if __name__ == "__main__":
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("case", "quantity", "value"))
    with ThreadPoolExecutor(max_workers=4) as pool:
        for result in pool.map(execute, cases()):
            output.writerows(result)
            sys.stdout.flush()
