from pathlib import Path
import csv

import numpy as np

import transient

HERE = Path(__file__).parent
TRACE = HERE / "buck_h100_trace.csv"


def gate(name, time, enabled):
    levels = [f"0 {int(enabled[0])}"]
    for k in np.flatnonzero(np.diff(enabled.astype(int)) != 0) + 1:
        t = time[k]
        levels.extend((f"{t:.12g} {int(enabled[k-1])}",
                       f"{t+1e-9:.12g} {int(enabled[k])}"))
    return f"V{name} {name} 0 PWL(" + " ".join(levels) + ")\n"


def replay():
    rows = np.genfromtxt(TRACE, delimiter=",", names=True)
    deck = """
Vinput vin 0 6
Sh vin sw high 0 hi
Sl 0 sw low 0 lo
.model hi sw(ron=.125 roff=1e10 vt=.5 vh=.1)
.model lo sw(ron=.068 roff=1e10 vt=.5 vh=.1)
Dlow 0 sw body
Dhigh sw vin body
.model body d(is=5e-10 n=1.04 rs=.06 cjo=1p)
Csw sw 0 2p
Rsw sw rail 10meg
Rind sw ind .26
L1 ind rail 6.8u ic=0
Rout rail cap .004
Cout cap 0 40u ic=3.329032258
R45 rail fb 196k
R46 fb 0 62k
C41 rail fb 100p ic=2.529032258
Iload rail 0 .618m
.options method=gear reltol=1m abstol=1n vntol=1u
"""
    deck += gate("high", rows["s"], rows["mode"] == 1)
    deck += gate("low", rows["s"], np.isin(rows["mode"], [2, 3]))
    data = transient.simulate({}, deck, ["v(rail)", "v(fb)", "i(l1)", "v(sw)"], .003, 10e-9)
    t = rows["s"]
    ref = np.interp(t, data["time"], data["v(rail)"])
    il = np.interp(t, data["time"], data["i(l1)"])
    report = dict(ode_rail_min_v=min(rows["out"]), spice_rail_min_v=min(data["v(rail)"]),
                  ode_rail_max_v=max(rows["out"]), spice_rail_max_v=max(data["v(rail)"]),
                  max_rail_difference_mv=1000*max(abs(ref-rows["out"])),
                  ode_il_peak_a=max(rows["il"]), spice_il_peak_a=max(data["i(l1)"]),
                  il_sample_rms_difference_a=float(np.sqrt(np.mean((rows["il"]-il)**2))))
    return report


if __name__ == "__main__":
    row = replay()
    with (HERE / "buck_h100_replay.csv").open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(row))
        writer.writeheader()
        writer.writerow(row)
    print(row)
