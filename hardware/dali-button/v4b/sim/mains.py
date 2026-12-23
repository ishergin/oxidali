import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from dataclasses import dataclass
import math
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import fault_screen as fs
from cross_review import power_params
import run

HERE = Path(__file__).parent
HALF = 1 / 2400
LOAD = ".30m"
WORD = 0x01A0


@dataclass(frozen=True)
class Trial:
    profile: str
    powered: bool
    voltage: int
    phase: int
    duration: float
    bus: int
    step: str = "60u"
    rs: float = run.BASE["rs"]
    residual: bool = False
    capacitance: str = "88u"
    load: str = LOAD

    @property
    def delay(self):
        return 9 if self.residual else 0.95

    @property
    def label(self):
        if self.residual:
            return f"{self.profile}_charged_{self.capacitance}_{self.bus}V_{self.step}"
        return f"{self.profile}_{'warm' if self.powered else 'cold'}_{self.voltage}V_{self.phase}deg_{self.duration:g}s_{self.bus}V_{self.step}_{self.rs}ohm"


def frame():
    return [x for bit in ("1" + f"{WORD:016b}") for x in (int(bit), 1 - int(bit))]


def pattern(t):
    edges = []
    prev = 0
    for n, level in enumerate(frame() + [0]):
        if prev != level:
            time = t + n * HALF
            edges.extend([f"{time:.10f} {prev}", f"{time + 2e-8:.10f} {level}"])
            prev = level
    return "Vcommand cmd 0 PWL(0 0\n+ " + "\n+ ".join(edges) + ")\n"


def drive(t, reconnect):
    stim = fs.restore_stim(1, t.bus, t.powered, t.voltage, reconnect)
    if stim.count("(time-5m))") != 1:
        raise ValueError("unexpected source expression")
    stim = stim.split("Vcommand")[0].replace("(time-5m))", f"(time-5m)+{math.radians(t.phase)})")
    return stim + pattern(reconnect + t.delay) + f"Vload load 0 {t.load}\n"


def measures(reconnect, end, delay, residual):
    t = reconnect - 0.010
    selected = dict(
        u1="abs(v(rect,chg))",
        vgs1="abs(v(g))",
        vgs2="abs(v(hvg,src))",
        vds2="abs(v(src))",
        ipeak="abs(i(Vif))",
        p2="max(0,-v(src)*i(Vih))",
    )
    out = run.OPTS + ".save v(store) v(rail) v(run) v(rxo) v(vbus) v(vdrive)\n"
    for key, expr in selected.items():
        out += f"Bmeter{key} {key} 0 V={expr}\n.save v({key})\n.meas tran {key} max v({key})\n"
    for key, expr in dict(
        start="v(rect,hx)^2/{rstr}/3",
        sense="v(rect,hy)^2/{rdet}/3",
        leg1="v(daf,n)^2/{rleg}/3",
        leg2="v(pb,n)^2/{rleg}/3",
        fuse="i(Vif)^2*{rf}",
        mov="abs(v(vmv)*i(Vimov))",
    ).items():
        out += f"Bmeter{key} {key} 0 V={expr}\n.save v({key})\n"
        out += f".meas tran p_{key} avg v({key}) from=5m to={t}\n"
    out += f".meas tran p_q2 avg v(p2) from=5m to={t}\n"
    out += f".meas tran late_vgs max v(vgs2) from={t - 0.04} to={t}\n"
    out += f".meas tran store_pk max v(store) from=5m to={t}\n"
    out += f".meas tran rail_end find v(rail) at={t}\n"
    out += f".meas tran rail_recovered min v(rail) from={reconnect + 0.9} to={end}\n"
    out += f".meas tran gate_recovered min v(vdrive) from={reconnect + 0.9} to={end}\n"
    out += f".meas tran released find v(rxo) at={reconnect + delay + 0.035}\n"
    if residual:
        out += ".save v(ninp)\n"
        out += f".meas tran rx_min min v(ninp) from=5m to={t}\n.meas tran rx_max max v(ninp) from=5m to={t}\n"
        out += f".meas tran store_fast find v(store) at={reconnect + 0.95}\n"
        out += f".meas tran store_ready when v(store)=21 fall=1 td={reconnect}\n"
        out += f".meas tran store_pre find v(store) at={reconnect + delay - 1e-4}\n"
    for i in range(len(frame())):
        time = reconnect + delay + (i + 0.5) * HALF
        out += f".meas tran rx{i} find v(rxo) at={time}\n.meas tran bus{i} find v(vbus) at={time}\n"
    return out


def netlist(t):
    b = fs.restore_model((HERE / "board.inc").read_text(), t.powered)
    p = run.BASE | power_params(t.profile)
    p.update(vst0=13 if t.powered else 0, vcb0=9 if t.powered else 0, bvt=34.4, rs=t.rs)
    if t.residual:
        p.update(vst0=24, vcb0=0, cstore=t.capacitance)
    params = ".param " + " ".join(f"{k}={v}" for k, v in p.items()) + "\n"
    rec = t.duration + 0.015
    end = rec + t.delay + 0.05
    body = b + drive(t, rec) + measures(rec, end, t.delay, t.residual)
    if t.residual and t.load != LOAD:
        for key, limit in (("early", 21.03 / 0.96), ("late", 20.97 / 1.04)):
            body += f".meas tran allow_{key} when v(store)={limit} fall=1 td={rec}\n"
    return t.label + "\n" + params + body + f".tran {t.step} {end} 0 {t.step} uic\n.end\n"


def postprocess(t, result):
    measured = {k: float(v) for k, v in fs.RESULT.findall(result.stdout.lower())}
    fields = "u1 vgs1 vgs2 vds2 ipeak p2 p_start p_sense p_leg1 p_leg2 p_fuse p_mov p_q2"
    required = set((fields + " late_vgs store_pk rail_end rail_recovered gate_recovered released").split())
    if t.residual:
        required.update("rx_min rx_max store_fast store_ready store_pre".split())
    required.update(f"{key}{i}" for i in range(len(frame())) for key in ("bus", "rx"))
    invalid = sorted(name for name in required if not math.isfinite(measured.get(name, math.nan)))
    if invalid:
        raise ValueError(f"{t.label} missing or invalid readings {invalid}")
    if t.residual:
        for key in (["store_ready"] if t.load == LOAD else ["store_ready", "allow_early", "allow_late"]):
            measured[key] -= t.duration + 0.015
    levels = [measured.pop(f"bus{i}") for i in range(len(frame()))]
    errors = sum((measured.pop(f"rx{i}") < 1.65) != bool(x) for i, x in enumerate(frame()))
    low = max(v for v, x in zip(levels, frame()) if x)
    high = min(v for v, x in zip(levels, frame()) if not x)
    measured.update(rx_errors=errors, tx_low=low, tx_high=high)
    return {"case": t.label, **measured}


def evaluate(t):
    with TemporaryDirectory(prefix="db4b-service-") as path:
        deck = Path(path) / "line.cir"
        deck.write_text(netlist(t))
        result = subprocess.run(["ngspice", "-n", "-b", str(deck)], text=True, capture_output=True, timeout=3600)
    if result.returncode or "aborted" in result.stderr or "failed!" in result.stderr.lower():
        raise RuntimeError(t.label + result.stderr[-1400:] + result.stdout[-600:])
    return postprocess(t, result)


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--seconds", type=float, default=60)
    cli.add_argument("--jobs", type=int, default=2)
    cli.add_argument("--residual", action="store_true")
    args = cli.parse_args()
    runs = [
        Trial(p, w, v, a, args.seconds, volts)
        for p in (f"fixed_{run.R2}r", f"adj_{run.R2}r")
        for w, v, a, volts in [(False, 230, 180, 16), (True, 253, 0, 10)]
    ]
    if args.residual:
        runs = [
            Trial(p, True, 253, 0, 0.1, volts, step, residual=True, capacitance=c)
            for p in (f"fixed_{run.R2}r", f"adj_{run.R2}r")
            for c in ("88u", "176u")
            for volts, step in ((10, "60u"), (16, "100u"))
        ]
    with ThreadPoolExecutor(args.jobs) as pool:
        writer = None
        for row in pool.map(evaluate, runs):
            if not writer:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
                writer.writeheader()
            writer.writerow(row)
            sys.stdout.flush()


if __name__ == "__main__":
    main()
