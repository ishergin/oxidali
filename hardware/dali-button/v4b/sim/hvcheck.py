import argparse
from dataclasses import dataclass
from itertools import product
from pathlib import Path
import re
import struct
import subprocess
import time
from tempfile import TemporaryDirectory

import numpy as np

import devices
import fault_screen as fs
import mains
from netlist import swap
import pulse_review as pr
import run

BOARD = Path(__file__).with_name("board_h100.inc").read_text()
RECOVERY_EXTRA = ("u1_reverse", "d10_w", "d10_w_avg", "r47_w", "r47_w_avg",
                  "d2_rev", "rect_pk", "ninp_pk", "ninp_min")
HOT = 85
COLD = -20
WARM_PREROLL = 0.6e-3


@dataclass(frozen=True)
class Recovery:
    voltage: int
    phase: int
    warm: bool
    temp: int
    bus: int
    mov: int


RECOVERIES = (
    Recovery(253, 0, False, HOT, 10, 387),
    Recovery(230, 90, True, COLD, 16, 473),
)
FAULTS = {
    "intact": (),
    "q2_short": ((devices.FITTED_Q2, fs.Q2_SHORT),),
    "q2_open": ((devices.FITTED_Q2, "Ropen qd src 10g\n"),),
    "q4_open": (("Qov c4 b4 brm qlim", "Ropen c4 brm 10g"),),
    "q5_open": (("Qhold c5 b4 brm qlim", "Ropen c5 brm 10g"),),
    "q3_open": (("Qlim c3 b3 brm qlim", "Ropen c3 brm 10g"),),
    "d5_open": (("Dzd hz hy z24", "Ropen hz hy 10g"),),
    "d10_open": (("Dl chg lnode zcharge", "Ropen chg lnode 10g"),),
    "d10_short": (("Dl chg lnode zcharge", "Rshort chg lnode .02"),),
    "d1_open": (("Dt1 tx tm tvs", "Ropen tx tm 10g"),),
    "d1_short": (("Dt1 tx tm tvs\nDt2 0 tm tvs", "Rshort tx 0 .02"),),
    "rv1_open": ((next(line for line in BOARD.splitlines() if line.startswith("Bmov ")), "Ropen mvx pb 10g"),
                 ("Cmov daf pb {cmov}", "Cmov daf pb 1p")),
    "rv1_short": (("Rmvs mvx pb 1g", "Rshort mvx pb .02"),),
    "r28_short": (("Rs src brm {rs}", "Rs src brm .02"),),
    "r34_open": (("Rdet rect hy {rdet}", "Rdet rect hy 10g"),),
    "r34_short": (("Rdet rect hy {rdet}", "Rdet rect hy 200k"),),
    "r29_short": (("Rstr rect hx {rstr}", "Rstr rect hx 440k"),),
    "r38_short": (("Ra daf n {rleg}", "Ra daf n 200k"),),
    "r47_short": (("Ru rect uin 100", "Ru rect uin .02"),),
    "d7_open": (("Dzs 0 store z24", "Ropen 0 store 10g"),),
    "d2_short": (("Dd2 chg store pmeg", "Rshort chg store .02"),),
    "br1_diode_short": (("Dbr1 daf sb1 brd", "Rshort daf sb1 .02"),),
    "c1_short": (("C1 rect 0 220p", "Rshort rect 0 .02"),),
    "f1_open": (("Rf pl pfr {rf}", "Rf pl pfr 10g"),),
}


EXTRA_FAULTS = {
    "d8_open": (("Dcl 0 n bav170", "Ropen 0 n 10g"),
                (next(line for line in BOARD.splitlines() if line.startswith("Bclrev ")), "Rleak n 0 10g")),
    "d8_short": (("Dcl 0 n bav170", "Rshort 0 n .02"),),
    "r10_short": (("R10 n ninp 10k", "R10 n ninp .02"),),
    "r11_open": (("R11 ninp 0 {rn}", "R11 ninp 0 10g"),),
    "d4_open": (("Dz brm hvb z10", "Ropen brm hvb 10g"),),
    "d4_short": (("Dz brm hvb z10", "Rshort brm hvb .02"),),
    "d3_open": (("Db hx hvb d4148", "Ropen hx hvb 10g"),),
    "r32_short": (("Rg hvb hvg {rg}", "Rg hvb hvg .02"),),
    "r32_open": (("Rg hvb hvg {rg}", "Rg hvb hvg 10g"),),
    "r37_short": (("Rbe b4 brm {rbe}", "Rbe b4 brm .02"),),
}


def charge_path(r47=100):
    return swap(BOARD, "Ru rect uin 100\n", f"Ru rect uin {r47}\n")


def fault_board(name, r47=100):
    board = fs.diode_sensors(charge_path(100 if name == "r47_short" else r47))
    for old, new in (FAULTS | EXTRA_FAULTS)[name]:
        board = swap(board, old, new)
    return board


def recovery_deck(case, seconds, step, *, r47=100):
    trial = mains.Trial(f"adj_{run.R2}r", case.warm, case.voltage, case.phase,
                        seconds, case.bus, step=step, load=".60m")
    original = mains.netlist(trial)
    raw = fs.restore_model(devices.BOARD, case.warm)
    h100 = fs.restore_model(charge_path(r47), case.warm)
    deck = swap(original, raw, h100)
    deck = swap(deck, "abs(v(rect,chg))", "abs(v(uin,chg))")
    deck = swap(deck, "vmov=430", f"vmov={case.mov}")
    end = seconds + .005
    params = {"u1_reverse": "-v(uin,chg)", "d10_w": "abs(i(Vl)*v(uin,chg))",
              "r47_w": f"v(rect,uin)^2/{r47}", "d2_rev": "v(store,chg)",
              "rect_pk": "v(rect)", "ninp_pk": "v(ninp)", "ninp_min": "-v(ninp)"}
    add = f".temp {case.temp}\n"
    for key, expression in params.items():
        add += f"Bm_{key} m_{key} 0 V={expression}\n.save v(m_{key})\n"
        add += f".meas tran {key} max v(m_{key}) from=5m to={end}\n"
        if key.endswith("_w"):
            add += f".meas tran {key}_avg avg v(m_{key}) from=5m to={end}\n"
    return swap(deck, ".end\n", add + ".end\n"), trial


def raw_last_time(path):
    if not path.exists():
        return None
    with path.open("rb") as stream:
        header = stream.read(16384)
        marker = header.find(b"Binary:\n")
        if marker < 0:
            return None
        n = int(re.search(rb"No\. Variables:\s+(\d+)", header[:marker]).group(1))
        offset = marker + len(b"Binary:\n")
        rows = (path.stat().st_size - offset) // (n * 8)
        if rows < 1:
            return None
        stream.seek(offset + (rows - 1) * n * 8)
        return struct.unpack("=d", stream.read(8))[0]


def stream_integration(path, raw, progress, timeout):
    cmd = ["ngspice", "-n", "-b", "-r", str(raw), str(path)]
    deadline = time.monotonic() + timeout
    with progress.open("w") as log, subprocess.Popen(cmd, stdout=log, stderr=log) as proc:
        try:
            while proc.poll() is None:
                try:
                    proc.wait(timeout=min(30, max(.01, deadline - time.monotonic())))
                except subprocess.TimeoutExpired:
                    log.write(f"Progress: simulated {raw_last_time(raw)} s\n")
                    log.flush()
                    if time.monotonic() >= deadline:
                        raise
        except BaseException:
            proc.kill()
            proc.wait()
            raise
    return subprocess.CompletedProcess(cmd, proc.returncode, "", progress.read_text())


def measure_raw(raw, original):
    measures = [line[1:].replace("meas tran ", "meas tran db4b_", 1)
                for line in original if line.startswith(".meas ")]
    commands = ["H100 stored transient", ".control", f"load {raw.name}", *measures, "quit", ".endc", ".end"]
    measure_deck = raw.with_suffix(".measure.cir")
    measure_deck.write_text("\n".join(commands) + "\n")
    result = subprocess.run(["ngspice", "-n", "-b", measure_deck.name], cwd=raw.parent, text=True,
                            capture_output=True, timeout=300)
    result.stdout = re.sub(r"^db4b_(?=[a-z][a-z_0-9]+\s*=)", "", result.stdout, flags=re.MULTILINE)
    return result


def stream_recovery(path, progress, timeout):
    original = path.read_text().splitlines()
    path.write_text("\n".join(line for line in original if not line.startswith(".meas ")) + "\n")
    raw = path.with_suffix(".raw")
    output = stream_integration(path, raw, progress or path.with_suffix(".progress"), timeout)
    if output.returncode or "aborted" in output.stderr.lower() or not raw.exists():
        return output
    return measure_raw(raw, original)


def execute_recovery(path, progress, timeout, stream_raw):
    if stream_raw:
        return stream_recovery(path, progress, timeout)
    cmd = ["ngspice", "-n", "-b", str(path)]
    if not progress:
        return subprocess.run(cmd, text=True, capture_output=True, timeout=timeout)
    with progress.open("w") as stream:
        result = subprocess.run(cmd, text=True, stdout=subprocess.PIPE, stderr=stream, timeout=timeout)
    result.stderr = progress.read_text()
    return result

def recovery(case, seconds, step, progress=None, timeout=7200, stream_raw=False, *, r47=100):
    deck, trial = recovery_deck(case, seconds, step, r47=r47)
    with TemporaryDirectory(prefix="hvcheck-") as tmp:
        path = Path(tmp) / "line.cir"
        path.write_text(deck)
        log = progress / f"{trial.label}_{case.temp}C.log" if progress else None
        result = execute_recovery(path, log, timeout, stream_raw)
        if stream_raw and not result.returncode:
            last = raw_last_time(path.with_suffix(".raw"))
            expected = seconds + .015 + trial.delay + .05
            if last is None or abs(last - expected) > 1e-8:
                raise RuntimeError(f"Truncated recovery transient: {last} vs {expected}")
        if result.returncode or "aborted" in result.stderr.lower() or "failed!" in result.stderr.lower():
            raise RuntimeError(f"{trial.label}\n{result.stderr[-1800:]}\n{result.stdout[-1000:]}")
    measured = mains.postprocess(trial, result)
    if any(not np.isfinite(measured.get(key, np.nan)) for key in RECOVERY_EXTRA):
        raise ValueError("Missing fitted-protection recovery measurement")
    return dict(temp_c=case.temp, mov_v=case.mov, **measured)


@dataclass(frozen=True)
class Fault:
    fault: str
    polarity: int
    source: str = "line"
    volts: int = 253
    ohms: float = .5
    temp: int = HOT
    stop_us: int = 120
    step_ns: float = 10
    warm: bool = False


def fault_cases():
    for name, sign in product(FAULTS, (1, -1)):
        yield Fault(name, sign)
    for name, sign in product(("intact", "q2_short", "d5_open", "q4_open", "q5_open",
                               "d1_short", "rv1_short", "br1_diode_short"), (1, -1)):
        yield Fault(name, sign, stop_us=10000, step_ns=1000)
    for name in ("intact", "q2_short", "d5_open", "q4_open", "q5_open", "q3_open", "r34_open"):
        yield Fault(name, 1, warm=True, step_ns=20)
    for name in ("intact", "d10_open", "r47_short", "d1_open", "rv1_open", "r28_short"):
        yield Fault(name, 1, source="combo", volts=1000, ohms=2, stop_us=220)


def fault_source(case):
    if case.source == "dali":
        return run.bus(case.volts, "100n") + "Vdrv drv 0 0\n"
    if case.source == "combo":
        return pr.combo(case.polarity * case.volts, case.ohms)
    if case.source.startswith("prebias"):
        return pr.prebias(case.polarity * case.volts, case.ohms)
    if case.warm:
        contact = WARM_PREROLL
        tx = contact - 100e-6
        return (f"Venv env 0 PWL(0 0 {contact} 0 {contact + fs.CONNECT_TIME} 1)\n"
                f"Bm s pb V={case.polarity * case.volts * np.sqrt(2)}*cos(314.159265*(time-{contact}))\n"
                f"Bmains s pa I=v(env)*v(s,pa)/{case.ohms}\n"
                "Bfeed pb pa I=(1-v(env))*min(0.25,max(0,(16-v(pa,pb))/2))\n"
                "Cline pa pb 100n ic=16\n"
                f"Vdrv drv 0 PWL(0 0 {tx} 0 {tx + 2e-8} 5)\n")
    src = fs.drive_mains(np.pi / 2, case.ohms, case.polarity)
    return swap(src, str(fs.PEAK_MAINS * case.polarity),
                str(case.volts * np.sqrt(2) * case.polarity)) + "Cline pa pb 100n\n"


def fault_vectors(case):
    probes = "v(rect) v(uin) v(chg) v(store) v(ninp) v(src) v(brm) v(hvg) v(g) v(vmv) i(vif) i(vit) i(vimov) i(vih) i(vl)".split()
    probes += [f"i(vb{i})" for i in range(1, 5)]
    probes += ["v(daf)", "v(pb)"]
    if case.fault not in ("q2_open", "q2_short"):
        probes += ["i(v.xq2.vch)"]
    return probes


def fault_wave(case, r47=100):
    net = fault_board(case.fault, r47)
    if case.source == "prebias-inert":
        net = fs.disable_q1(net)
    params = run.BASE | devices.WORST | dict(vcb0=9.5 * case.warm, vst0=13 * case.warm, vg0=0, bfq=100)
    source = fault_source(case) + run.OPTS + f".temp {case.temp}\n"
    start = 1.99e-6 if case.source.startswith("prebias") else WARM_PREROLL if case.warm else 0
    data = devices.traces(net, params, source, fault_vectors(case),
                          start + case.stop_us * 1e-6, case.step_ns * 1e-9)
    keep = data["time"] >= start
    return {key: value[keep] for key, value in data.items()}


def fault_metrics(case, data):
    t = data["time"]
    vds = -data["v(src)"]
    u1 = data["v(uin)"] - data["v(chg)"]
    vgs = data["v(hvg)"] - data["v(src)"]
    vbr = [data["v(rect)"] - data[n] for n in ("v(daf)", "v(pb)")]
    vbr += [data[n] - data["v(brm)"] for n in ("v(daf)", "v(pb)")]
    bridge_peak = max(max(data[f"i(vb{i})"]) for i in range(1, 5))
    r28 = .02 if case.fault == "r28_short" else 1.
    f1 = 10e9 if case.fault == "f1_open" else 3.3
    f1_power = data["i(vif)"] ** 2 * f1
    return dict(f1_a=abs(data["i(vif)"]).max(), f1_w=f1_power.max(),
                f1_mj=1e3 * np.trapezoid(f1_power, t),
                br1_fwd_a=bridge_peak, br1_rev_v=max(max(x) for x in vbr),
                rv1_a=max(abs(data["i(vimov)"])), rv1_j=np.trapezoid(abs(data["v(vmv)"] * data["i(vimov)"]), t),
                q2_vds_pk=max(vds), q2_vgs_abs=max(abs(vgs)), q2_port_a=max(abs(data["i(vih)"])),
                q1_vgs_abs=max(abs(data["v(g)"])), d1_a=max(abs(data["i(vit)"])),
                r28_w=max((data["v(src)"] - data["v(brm)"]) ** 2 / r28),
                rect_v=max(data["v(rect)"]), u1_abs=max(abs(u1)), store_v=max(data["v(store)"]),
                d10_a=max(abs(data["i(vl)"])), d2_rev=max(data["v(store)"] - data["v(chg)"]),
                ninp_min=min(data["v(ninp)"]), ninp_max=max(data["v(ninp)"]))


def fault(case, r47=100):
    data = fault_wave(case, r47)
    channel = data.get("i(v.xq2.vch)")
    q2 = dict(q2_channel_a="", q2_channel_w="", q2_channel_mj="", q2_soa_1us="",
              q2_soa_10us="", q2_soa_100us="")
    if channel is not None:
        vds = -data["v(src)"]
        power = np.maximum(vds * channel, 0)
        q2.update(q2_channel_a=max(channel), q2_channel_w=max(power),
                  q2_channel_mj=1e3 * np.trapezoid(power, data["time"]),
                  q2_soa_1us=pr.soa(vds, channel, 1e-6, case.temp),
                  q2_soa_10us=pr.soa(vds, channel, 1e-5, case.temp),
                  q2_soa_100us=pr.soa(vds, channel, 1e-4, case.temp))
    conditions = {key: val for key, val in vars(case).items() if key != "warm"}
    return conditions | fault_metrics(case, data) | q2


def extra_cases():
    for name, sign in product(("intact", "d8_open", "d8_short", "r10_short", "r11_open"), (1, -1)):
        yield Fault(name, sign, stop_us=2000, step_ns=100)
    for name in ("intact", "d4_open", "d4_short", "d3_open", "r32_short", "r32_open", "r37_short",
                 "r11_open", "d8_open"):
        yield Fault(name, 1, source="dali", volts=22.5, ohms=2, temp=85, stop_us=500000, step_ns=10000)
    for name in ("d4_open", "r32_short", "r37_short"):
        yield Fault(name, 1, stop_us=10000, step_ns=1000)


def receiver_cases():
    for name, sign in product(("intact", "d8_open", "r10_short", "r11_open", "r38_short"), (1, -1)):
        yield Fault(name, sign, stop_us=2000, step_ns=100)
    for name in ("intact", "d8_open", "r10_short", "r38_short"):
        yield Fault(name, 1, source="prebias", volts=4000, ohms=42, stop_us=220, step_ns=10)


def receiver_clamp(case, r47=100):
    net = fault_board(case.fault, r47) + "Vclamp 0 u7cl 0\nBclamp u7cl ninp I=max(0,(-.3-v(ninp))/1)\n"
    params = run.BASE | devices.WORST | dict(vcb0=0, vst0=0, vg0=0, bfq=100)
    source = fault_source(case) + run.OPTS + f".temp {case.temp}\n"
    data = devices.traces(net, params, source, ["v(ninp)", "v(n)", "i(vclamp)"],
                          case.stop_us * 1e-6, case.step_ns * 1e-9)
    return dict(fault=case.fault, polarity=case.polarity, source=case.source, volts=case.volts,
                stop_us=case.stop_us, clamp_peak_ma=max(data["i(vclamp)"])*1000,
                clamp_charge_uc=np.trapezoid(data["i(vclamp)"], data["time"])*1e6,
                u7_input_min_v=min(data["v(ninp)"]), u7_input_max_v=max(data["v(ninp)"]),
                vin_n_min_v=min(data["v(n)"]), vin_n_max_v=max(data["v(n)"]))


def thermal_fault(case, r47=100):
    data = fault_wave(case, r47)
    p = np.maximum(0, -data["v(src)"] * data["i(v.xq2.vch)"])
    rise = pr.thermal(data["time"], p)
    return dict(fault=case.fault, stop_us=case.stop_us, temp_c=case.temp,
                peak_w=max(p), channel_mj=1e3 * np.trapezoid(p, data["time"]),
                tj_rise_k=rise, tj_est_c=case.temp + rise,
                pass_tj_screen=case.temp + rise <= devices.TJ_MAX)


def pulse_cases():
    for volts, ohms, temp, sign in product((1000,), (2, 42), (COLD, HOT), (1, -1)):
        for rf in (3.135, 3.465):
            yield pr.Stress("H100", "prebias", temp, sign * volts, ohms, rf=rf, step_ns=5)
    for sign, temp in product((1, -1), (COLD, HOT)):
        yield pr.Stress("H100", "combo", temp, sign * 4000, 42, "active", step_ns=5)
    for step in (10, 5, 2):
        yield pr.Stress("H100", "combo", HOT, 1000, 2, step_ns=step)


def surge_cases(source):
    for name, sign in product(("intact", "d10_open", "r47_short", "d1_open", "rv1_open", "r28_short"), (1, -1)):
        yield Fault(name, sign, source, 1000, 2, stop_us=220, step_ns=5)


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("mode", choices=("recovery", "fault", "pulse", "thermal", "fault-surge", "fault-surge-inert", "extra", "receiver"))
    cli.add_argument("--seconds", type=float, default=60)
    cli.add_argument("--step", default="60u")
    cli.add_argument("--jobs", type=int, default=2)
    cli.add_argument("--warm", action="store_true")
    cli.add_argument("--progress", type=Path)
    cli.add_argument("--timeout", type=int, default=7200)
    cli.add_argument("--stream-raw", action="store_true")
    args = cli.parse_args()

    def evaluate(case):
        return recovery(case, args.seconds, args.step, args.progress, args.timeout, args.stream_raw)
    if args.mode == "recovery":
        if args.progress:
            args.progress.mkdir(parents=True, exist_ok=True)
        pr.report(evaluate, RECOVERIES, args.jobs)
    elif args.mode == "fault":
        pr.report(fault, (case for case in fault_cases() if case.warm == args.warm), args.jobs)
    elif args.mode == "receiver":
        pr.report(receiver_clamp, receiver_cases(), args.jobs)
    elif args.mode == "extra":
        pr.report(fault, extra_cases(), args.jobs)
    elif args.mode.startswith("fault-surge"):
        source = "prebias-inert" if args.mode.endswith("inert") else "prebias"
        pr.report(fault, surge_cases(source), args.jobs)
    elif args.mode == "thermal":
        pr.report(thermal_fault, (Fault(name, 1, stop_us=10000, step_ns=1000)
                                   for name in ("intact", "d5_open", "q4_open", "q5_open")), args.jobs)
    else:
        pr.report(pr.avalanche, pulse_cases(), args.jobs)


if __name__ == "__main__":
    main()
