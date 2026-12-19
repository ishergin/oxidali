import csv
import math
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import fault_screen as fs
from netlist import swap
import run


def source(phase, mode, slew):
    stim = fs.drive_mains(math.pi / 2 + math.radians(phase), 0.5, 1)
    stim = stim.replace(str(fs.CONNECT_TIME), str(slew))
    return stim.replace("Vdrv drv 0 0", f"Vdrv drv 0 {5 if mode == 'tx' else 0}")


def schematic(curved):
    board = (fs.HERE / "board.inc").read_text()
    if curved:
        board = swap(board, "Cdsh qd src 20p", "Cdsh qd src Q={7p*v(qd,src)+45.2n*tanh(v(qd,src)/12.77)}")
        board = swap(board, "Cdm dm src 30p", "Cdm dm src 1p")
    return board


def metrics(stop):
    signals = {
        "i_q2": "abs(i(Vih))",
        "vds": "abs(v(src))",
        "vgs": "abs(v(hvg,src))",
        "p_q2": "max(0,-i(Vih)*v(src))",
        "vgs1": "abs(v(g))",
        "u1": "abs(v(rect,chg))",
        "p_shunt": "v(src,brm)^2/{rs}",
        "i_q3": "abs(i(Vic3))",
        "i_q4": "abs(i(Vic4))",
    }
    data = "".join(fs.peak(k, v) for k, v in signals.items())
    return data + fs.energy("e_q2", signals["p_q2"], stop) + fs.energy("e_shunt", signals["p_shunt"], stop)


def evaluate(case):
    rs, mode, phase, curved, slew = case
    warm = mode != "cold"
    params = run.BASE | dict(
        rs=rs, bvt=34.4, vst0=13 * warm, vcb0=9.5 * warm, vg0=5 * (mode == "tx"), vthh=2.5, isat=14, bfq=100
    )
    title = f"253V {rs} {mode} {phase} {curved} {slew}"
    deck = title + "\n.param " + " ".join(f"{k}={v}" for k, v in params.items()) + "\n"
    deck += schematic(curved) + source(phase, mode, slew) + run.OPTS + metrics("120u")
    deck += ".tran 20n 120u 0 20n uic\n.end\n"
    with TemporaryDirectory(prefix="db4b-cutoff-") as path:
        cir = Path(path) / "pulse.cir"
        cir.write_text(deck)
        proc = subprocess.run(["ngspice", "-b", str(cir)], text=True, capture_output=True, timeout=35)
    values = dict(fs.RESULT.findall(proc.stdout.lower()))
    if proc.returncode or "aborted" in proc.stderr or len(values) != 11:
        raise RuntimeError(title + str(values)[:500] + proc.stderr[-250:])
    return dict(
        ohm=rs, initial=mode, degrees_from_crest=phase, coss="charge" if curved else "flat", ramp_s=slew, **values
    )


def cases():
    for rs in (0.56, run.BASE["rs"]):
        for mode in ("cold", "idle", "tx"):
            for phase in range(0, 360, 45):
                for curved in (False, True):
                    yield rs, mode, phase, curved, fs.CONNECT_TIME
            for phase in (0, 180):
                yield rs, mode, phase, True, 50e-6


if __name__ == "__main__":
    with ThreadPoolExecutor(2) as pool:
        writer = None
        for row in pool.map(evaluate, cases()):
            if not writer:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
