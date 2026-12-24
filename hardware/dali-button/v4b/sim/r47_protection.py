import argparse
from dataclasses import replace
from itertools import product
from pathlib import Path

import f1_review as f1
import h100_discharge as discharge
import hvcheck as hv
import pulse_review as pulse
import r47_faults
from release_h100 import as_table


def variants():
    for source, name, resistance in (("H100", "H68", 68), ("Hsoft", "H68soft", 67.32),
                                     ("Hlow", "H68low", 67.32), ("H100", "H68high", 68.68)):
        pulse.PARTS[name] = replace(pulse.PARTS[source], ohms=resistance)


def surge():
    for case in f1.surges():
        if case.rf == 3.3:
            yield replace(case, variant="H68")
    for case in pulse.narrow():
        if case.source == "legacy" and case.variant == "H100" and abs(case.volts) == 1000 and case.step_ns == 5:
            yield replace(case, variant="H68")


def corners():
    for name, source, sign in product(("H68", "H68soft", "H68low", "H68high"), ("combo", "legacy"), (-1, 1)):
        yield pulse.Stress(name, source, 85, sign * 1000, 2, step_ns=5)
        yield pulse.Stress(name, source, 85, sign * 4000, 42, step_ns=5)


def edges():
    for name, sign in product(("H68", "H68soft"), (-1, 1)):
        yield pulse.Stress(name, "eft", 85, sign * 1000, 50, step_ns=1)


def startup_cases():
    for name, *case in pulse.narrow_start():
        yield ("H68low" if name == "Hlow" else "H68", *case)


def fine_cases():
    for name, *case in pulse.narrow_edges():
        yield ("H68low" if name == "Hlow" else "H68", *case)


def vendor_slope(case):
    name, temp, step, trap = case
    return dict(method="trap" if trap else "gear", **pulse.slope((name, temp, step), trap))


def residual(case):
    ohms, temp, uf, step = case
    start = {27: 23.3133, -20: 22.7345, 85: 24.1041}[temp]
    return dict(r47=ohms, **discharge.measure((temp, uf, step), r47=ohms, initial=start))


def exposures():
    cold = hv.Recovery(230, 180, False, 27, 16, 430)
    for ohms in (100, 68):
        for seconds, step in ((1, "60u"), (1, "30u"), (3, "60u")):
            yield ohms, cold, seconds, step
        for case in hv.RECOVERIES:
            yield ohms, case, 1, "60u"


def exposure(case):
    ohms, source, seconds, step = case
    return dict(r47=ohms, **hv.recovery(source, seconds, step, r47=ohms))


def candidate(evaluate, resistance=68):
    return lambda case: dict(r47=resistance, **evaluate(case, resistance))


def protection_matrix():
    thermal = (hv.Fault(name, 1, stop_us=10000, step_ns=1000)
               for name in ("intact", "d5_open", "q4_open", "q5_open"))
    return {
        "hv-cold": (candidate(hv.fault), (c for c in hv.fault_cases() if not c.warm)),
        "hv-warm": (candidate(hv.fault), (c for c in hv.fault_cases() if c.warm)),
        "hv-extra": (candidate(hv.fault), hv.extra_cases()),
        "hv-surge": (candidate(hv.fault), hv.surge_cases("prebias")),
        "hv-inert": (candidate(hv.fault), hv.surge_cases("prebias-inert")),
        "hv-thermal": (candidate(hv.thermal_fault), thermal),
        "hv-receiver": (candidate(hv.receiver_clamp), hv.receiver_cases()),
        "hv-pulse": (pulse.avalanche, (replace(c, variant="H68") for c in hv.pulse_cases())),
    }


def matched_recovery(warm):
    case = list(pulse.recoveries(60))[int(warm)]
    for seconds in (1, 60):
        yield "H100", *case[1:5], seconds


def tasks():
    variants()
    return {
        **protection_matrix(),
        "residual": (residual, product((100, 68), (27, -20, 85), (88, 128), (100, 250))),
        "exposure": (exposure, exposures()),
        "surge": (pulse.stress, surge()),
        "corners": (pulse.stress, corners()),
        "extremes": (pulse.avalanche, (replace(c, variant="H68") for c in pulse.extremes() if c.variant == "H100")),
        "eft": (pulse.stress, edges()),
        "faults": (r47_faults.trial, r47_faults.faults()),
        "shorted": (lambda c: r47_faults.trial(c, True, 120), r47_faults.shorted()),
        "pins": (lambda c: r47_faults.trial(c, clamped=True), r47_faults.pin_cases()),
        "tx": (lambda c: dict(variant="H68", **f1.tx(c, "H68")), product((3.3,), f1.TEMPS, (9.5, 16, 22.5))),
        "start": (pulse.startup, startup_cases()),
        "fine": (pulse.precise, fine_cases()),
        "slope": (vendor_slope, product(("H68",), (25, 85), (.2, .05, .025), (False, True))),
        "line": (pulse.stress, (replace(c, variant="H68") for c in f1.line() if c.rf == 3.3)),
        "reference-cold": (pulse.recovery, matched_recovery(False)),
        "reference-warm": (pulse.recovery, matched_recovery(True)),
        "recovery1": (pulse.recovery, (("H68", *c[1:]) for c in list(pulse.recoveries(1))[:2])),
        "recovery": (pulse.recovery, (("H68", *c[1:]) for c in list(pulse.recoveries(60))[:2])),
    }


if __name__ == "__main__":
    all_tasks = tasks()
    cli = argparse.ArgumentParser()
    cli.add_argument("out", type=Path)
    cli.add_argument("tests", nargs="+", choices=list(all_tasks))
    args = cli.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    for test in args.tests:
        print(test, flush=True)
        evaluate, cases = all_tasks[test]
        as_table(args.out / f"{test}.csv", list(map(evaluate, cases)))
