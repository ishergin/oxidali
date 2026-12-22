import argparse
import csv
from dataclasses import replace
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import numpy as np

import current_budget
import cutoff
import devices
import fault_screen
import low_bus
import mains
from netlist import swap
import run
import transient

SERIES_OHM = 47
ZENER_HIGH_V = 25.125
ZENER_RS = 15
ZENER_CAP_F = 50e-12
STORE_PROBE_START = low_bus.START


def local_clamp(board, resistance=SERIES_OHM, reference="chg", knee=ZENER_HIGH_V,
                dynamic=ZENER_RS, capacitance=ZENER_CAP_F, knee_factor=8.757, tunnel=False):
    source = "harvest" if "Bchg harvest chg" in board else "rect"
    board = swap(board, f"Bchg {source} chg", "Bchg uin chg")
    board = swap(board, "ltfrac(v(rect,chg)", "ltfrac(v(uin,chg)")
    board = swap(board, "min(0,v(rect,chg))", "min(0,v(uin,chg))")
    leakage = "jtun=2.639e-10 ntun=124.55 keg=76.59 " if tunnel else ""
    model = (f".model zcharge d(is=5e-12 n=1.2 rs={dynamic} eg=1.11 xti=3 bv={knee} ibv=5m nbv={knee_factor} {leakage}"
             f"tbv1={-6e-4*knee} cjo={capacitance} vj=0.7 m=0.331 tnom=25)\n")
    return board + f"\n{model}Ru {source} uin {resistance}\nVl uin lnode 0\nDl {reference} lnode zcharge\n"


def surge_variant(variant):
    board = fault_screen.diode_sensors(fault_screen.disable_q1(devices.BOARD))
    if variant == "local_24V":
        board = local_clamp(board)
        board = swap(board, "Dd2 chg store pmeg", "Vd2 chg d2out 0\nDd2 d2out store pmeg")
    return board


def surge(case):
    variant, temp, ohms, sign = case
    board = surge_variant(variant)
    local = variant == "local_24V"
    params = run.BASE | devices.WORST
    if variant == "SMCJ28CA":
        params["rtvs"] = 0.155
    nodes = ["v(rect)", "v(chg)", "v(store)", "i(Vif)", "i(Vit)"]
    if local:
        nodes += ["v(uin)", "i(Vl)", "i(Vd2)"]
    deck = run.surge(sign * 1000, ohms) + run.OPTS + f".temp {temp}\n"
    data = devices.traces(board, params, deck, nodes, devices.SURGE_END, 10e-9)
    uin = data["v(uin)"] if local else data["v(rect)"]
    differential = uin - data["v(chg)"]
    row = dict(variant=variant, temp_c=temp, ohm=ohms, polarity=sign, u1_chg_peak_v=max(abs(differential)),
               u1_chg_min_v=min(differential), rect_peak_v=max(data["v(rect)"]), store_peak_v=max(data["v(store)"]),
               d1_peak_a=max(abs(data["i(vit)"])), f1_peak_a=max(abs(data["i(vif)"])))
    if local:
        power = (data["v(rect)"] - uin) ** 2 / SERIES_OHM
        row.update(clamp_peak_a=max(abs(data["i(vl)"])),
                   clamp_energy_j=np.trapezoid(abs(data["i(vl)"] * differential), data["time"]),
                   series_peak_w=max(power), series_energy_j=np.trapezoid(power, data["time"]),
                   d2_forward_peak_a=max(data["i(vd2)"]), d2_reverse_peak_v=max(data["v(store)"] - data["v(chg)"]))
    return row


def startup(case):
    local, ramp, tunnel = case
    label, params, board = current_budget.terminal_case((run.R2, 85, ramp, "cold", -1, 22.5))
    if local:
        board = local_clamp(board, tunnel=tunnel)
    values = {k: float(v) for _, k, v in current_budget.port.execute((label, params, board))}
    return dict(local=local, zener_tunnel=tunnel, ramp_us=ramp, temp_c=85, peak_ma=values["j1_peak"] * 1000,
                edge_ma=values["edge_peak"] * 1000, late_ma=values["late"] * 1000)


def low(case):
    local, temp = case
    trial = low_bus.Trial(replace(low_bus.CORNERS[1], store=80), "adj", temp, 9.5, 0, source=.05, step=20e-6)
    params, board = low_bus.deck(trial, 0)
    if local:
        board = local_clamp(board)
    uin = "v(uin)" if local else "v(rect)"
    nodes = ["v(store)", "v(rail)", "v(chg)", uin]
    data = transient.simulate(params, board, nodes, low_bus.STOP + .25, 20e-6)
    time = data["time"]
    frame = (time >= STORE_PROBE_START) & (time < low_bus.STOP)
    return dict(local=local, temp_c=temp, store_pre_v=np.interp(STORE_PROBE_START, time, data["v(store)"]),
                store_min_v=min(data["v(store)"][frame]), rail_min_v=min(data["v(rail)"][frame]),
                u1_chg_min_v=min((data[uin] - data["v(chg)"])[frame]))


def reverse(temp):
    board = local_clamp(devices.BOARD)
    params = run.BASE | dict(vst0=13, pmegis=30 * run.BASE["pmegis"])
    source = run.bus(16, "100n") + run.drv([.0004, .0014]) + run.OPTS + f".temp {temp}\n"
    data = devices.traces(board, params, source, ["v(uin)", "v(chg)", "v(store)", "i(Vl)"], .003, 1e-6)
    voltage = data["v(uin)"] - data["v(chg)"]
    return dict(temp_c=temp, u1_chg_min_v=min(voltage), u1_chg_max_v=max(voltage), store_min_v=min(data["v(store)"]),
                clamp_forward_peak_a=-min(data["i(vl)"]), clamp_reverse_peak_a=max(data["i(vl)"]))


def zener_sensitivity(reference, resistance, knee, dynamic, knee_factor):
    board = fault_screen.diode_sensors(fault_screen.disable_q1(devices.BOARD))
    board = local_clamp(board, resistance, reference, knee, dynamic, knee_factor=knee_factor)
    source = run.surge(1000, 2) + run.OPTS + ".temp 85\n"
    data = devices.traces(board, run.BASE | devices.WORST, source, ["v(uin)", "v(chg)", "i(Vl)"], devices.SURGE_END, 1e-8)
    return dict(reference=reference, series_ohm=resistance, knee_v=knee, dynamic_ohm=dynamic,
                u1_chg_peak_v=max(abs(data["v(uin)"] - data["v(chg)"])), clamp_peak_a=max(abs(data["i(vl)"])))


def cutoff_comparison(case):
    c36, transistor, mode, temp = case
    board = swap(devices.BOARD, "Qlim c3 b3 brm qlim", f"Qlim c3 b3 brm {transistor}")
    warm = mode == "tx"
    params = run.BASE | devices.CUTOFF_PARAMS | dict(cbe=c36, vst0=13 * warm, vcb0=9.5 * warm, vg0=5 * warm)
    source = cutoff.source(0, mode, fault_screen.CONNECT_TIME) + run.OPTS + f".temp {temp}\n"
    data = devices.traces(board, params, source, ["v(src)", "i(v.xq2.vch)"], devices.CUTOFF_END, devices.CUTOFF_STEP)
    stress = devices.q2_stress(data["time"], -data["v(src)"], abs(data["i(v.xq2.vch)"]), max(temp, 25))
    return dict(c36=c36, q3=transistor, mode=mode, temp_c=temp, **stress)


def mains_recovery(case):
    local, warm, rms, seconds, timeout = case
    trial = mains.Trial(f"adj_{run.R2}r", warm, rms, 0, seconds, 10, step="80u" if seconds >= 60 else "60u")
    return evaluate_recovery(trial, local, timeout)


def evaluate_recovery(trial, local, timeout):
    deck = mains.netlist(trial)
    if local:
        body, end = deck.rsplit(".end", 1)
        deck = swap(local_clamp(body), "abs(v(rect,chg))", "abs(v(uin,chg))") + ".end" + end
    with TemporaryDirectory() as directory:
        path = Path(directory) / "mains.cir"
        path.write_text(deck)
        output = subprocess.run(["ngspice", "-n", "-b", str(path)], capture_output=True, text=True, timeout=timeout)
    if output.returncode or "aborted" in output.stderr or "failed!" in output.stderr.lower():
        raise RuntimeError(output.stderr[-1500:] + output.stdout[-500:])
    return dict(local=local, **mains.postprocess(trial, output))


def studies(study, seconds, timeout):
    if study == "surge":
        for variant in ("SMAJ28CA", "SMCJ28CA", "local_24V"):
            for temp in (-20, 85):
                for ohms in (42, 2):
                    yield surge((variant, temp, ohms, 1 if temp == 85 else -1))
    if study == "startup":
        for local, tunnel in ((False, False), (True, False), (True, True)):
            for ramp in (30, 50):
                yield startup((local, ramp, tunnel))
    if study == "low":
        for local in (False, True):
            for temp in (-20, 85):
                yield low((local, temp))
    if study == "reverse":
        for temp in (-20, 85):
            yield reverse(temp)
    if study == "sensitivity":
        for dynamic in (30, 60):
            yield zener_sensitivity("chg", SERIES_OHM * .95, 25.2 - .005 * dynamic, dynamic, 8.757)
        for resistance in (47, 100):
            yield zener_sensitivity("0", resistance, 34.5, 30, 12)
    if study == "cutoff":
        for c36 in ("220p", "2.2n"):
            for transistor in ("qn", "qlim"):
                for mode, temp in (("tx", -20), ("cold", 85)):
                    yield cutoff_comparison((c36, transistor, mode, temp))
    if study == "mains":
        for warm, rms in ((False, 230), (True, 253)):
            yield mains_recovery((True, warm, rms, seconds, timeout))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("study", choices=("surge", "startup", "low", "reverse", "sensitivity", "cutoff", "mains"))
    parser.add_argument("--seconds", type=float, default=60)
    parser.add_argument("--timeout", type=int, default=3600)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("case", "quantity", "value"))
    for case, row in enumerate(studies(args.study, args.seconds, args.timeout), 1):
        for key, value in row.items():
            writer.writerow((case, key, value))
        sys.stdout.flush()


if __name__ == "__main__":
    main()
