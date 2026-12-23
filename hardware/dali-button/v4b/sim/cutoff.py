import csv
import math
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import fault_screen as fs
import run

TEMPS = (-20, 25, 85)
RETRY_RELTOL = (1, 0.9, 0.8, 1.2, 0.7, 1.5)
ROOM = 25


def source(phase, mode, slew):
    stim = fs.drive_mains(math.pi / 2 + math.radians(phase), 0.5, 1)
    stim = stim.replace(str(fs.CONNECT_TIME), str(slew))
    return stim.replace("Vdrv drv 0 0", f"Vdrv drv 0 {5 if mode == 'tx' else 0}")


def schematic(temp):
    return (fs.HERE / "board.inc").read_text() + f".temp {temp}\n"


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
    rs, mode, phase, temp, slew = case
    warm = mode != "cold"
    params = run.BASE | dict(
        rs=rs, bvt=34.4, vst0=13 * warm, vcb0=9.5 * warm, vg0=5 * (mode == "tx"), vthh=2.5, isat=14, bfq=100
    )
    title = f"253V {rs} {mode} {phase} {temp} {slew}"
    for reltol in RETRY_RELTOL:
        deck = title + "\n.param " + " ".join(f"{k}={v}" for k, v in params.items()) + "\n"
        deck += schematic(temp) + source(phase, mode, slew) + run.OPTS.replace("reltol=1m", f"reltol={reltol}m")
        deck += metrics("120u") + ".tran 20n 120u 0 20n uic\n.end\n"
        with TemporaryDirectory(prefix="db4b-cutoff-") as path:
            cir = Path(path) / "pulse.cir"
            cir.write_text(deck)
            proc = subprocess.run(["ngspice", "-b", str(cir)], text=True, capture_output=True, timeout=300)
        values = dict(fs.RESULT.findall(proc.stdout.lower()))
        if not (proc.returncode or "aborted" in proc.stderr or len(values) != 11):
            return dict(ohm=rs, initial=mode, degrees_from_crest=phase, temp_c=temp, ramp_s=slew, reltol_m=reltol,
                        **values)
    raise RuntimeError(title + str(values)[:500] + proc.stderr[-250:])


def cases():
    for rs in (0.56, run.BASE["rs"]):
        for mode in ("cold", "idle", "tx"):
            for phase in range(0, 360, 45):
                for temp in TEMPS:
                    yield rs, mode, phase, temp, fs.CONNECT_TIME
            for phase in (0, 180):
                yield rs, mode, phase, ROOM, 50e-6


if __name__ == "__main__":
    with ThreadPoolExecutor(2) as pool:
        writer = None
        for row in pool.map(evaluate, cases()):
            if not writer:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
