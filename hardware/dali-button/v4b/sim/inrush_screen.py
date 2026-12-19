import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from dataclasses import dataclass, replace
from itertools import product
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
from run import R2, BASE, HERE, MAINS, OPTS, STRESS, bus, drv, energy, surge
from power_sweep import lt_current


@dataclass(frozen=True)
class FrontEnd:
    c1: str = "2.2n"
    mov: str = "115p"
    bridge: str = "31p"
    tvs: str = "800p"
    q2: str = "2.8n"
    port: str = "2p"
    c35: str = "22n"
    r32: str = "330k"
    mov_gap: bool = False
    leak: str = "1t"
    lin: str = "100n"
    qfloor: str = "4.5p"
    qgate: str = "470p"
    qron: float = 1
    qlimit: float = 9.6


NOMINAL = FrontEnd()
UPPER = replace(NOMINAL, mov="145p", bridge="41p", tvs="1.6n", q2="3.9n", port="5p", leak="281.25k", lin="1u")
PROFILES = {
    "legacy": replace(NOMINAL, mov="140p", bridge="15p", tvs="300p", q2="0", port="1f", lin="1u"),
    "current": NOMINAL,
    "upper": UPPER,
    "c470": replace(UPPER, c1="470p"),
    "c220": replace(UPPER, c1="220p"),
    "c220_slow": replace(UPPER, c1="220p", c35="47n", r32="470k"),
    "c0": replace(UPPER, c1="1f"),
    "hybrid": replace(UPPER, c1="220p", mov="5p", mov_gap=True),
    "smallq2": replace(NOMINAL, q2="1.88n", qfloor="3p", qgate="325p", qron=1.67, qlimit=6.4),
    "smallq2_c470": replace(UPPER, c1="470p", q2="2.63n", qfloor="3p", qgate="325p", qron=1.67, qlimit=6.4),
}
RAMPS_US = (0.1, 1, 10, 30, 100, 1000, 5000)
CONTACT = 10e-6


def switch_model():
    return """.func qc(x) {{qfloor}*x+({cq}*18/1.05)*(1-pwr(1+max(x,0)/18,-1.05))+{cq}*min(x,0)}
Cq2 qd src Q={qc(v(qd,src))}
"""


def add_probes(netlist):
    netlist = re.sub(r"^Cmov daf pb (.+)$", r"Vmovcap daf movcap 0\nCmov movcap pb \1", netlist, flags=re.M)
    netlist = netlist.replace("Dbr1 daf rect brd", "Vbridge daf acone 0\nDbr1 acone rect brd")
    netlist = netlist.replace("Dbr3 brm daf brd", "Dbr3 brm acone brd")
    netlist = netlist.replace("C1 rect 0", "Vc1 rect cp 0\nC1 cp 0")
    netlist = netlist.replace("Bchg rect chg", "Vharvest rect harvest 0\nBchg harvest chg")
    return netlist + """Vsjack jack pa 0
Vpad pa pad 0
Cpad pad pb {cport}
Bjack draw 0 V=max(0,{pol}*i(Vsjack))
Bkcl kcl 0 V=i(Vsjack)-i(Vif)-i(Vpad)
Bgatescope gate2 0 V=v(hvg,src)
Rleak daf pb {rleak}
"""


def protection_model(netlist, profile):
    adjusted = netlist.replace("cjo=15p", "cjo={cbridge}").replace("cjo=300p", "cjo={ctvs}")
    adjusted = adjusted.replace("Cmov daf pb 140p", "Cmov daf pb {cmov}").replace("C1 rect 0 2.2n", "C1 rect 0 {crect}")
    adjusted = adjusted.replace("Lin pa pl 1u", "Lin pa pl {lboard}")
    adjusted = adjusted.replace("Cgsh hvg src 470p", "Cgsh hvg src {qgate}")
    if profile.q2 != "0":
        adjusted = adjusted.replace("Cdm dm src 30p\n", "").replace("Cdsh qd src 20p\n", switch_model())
    if profile.mov_gap:
        adjusted = adjusted.replace("Bmov mvx pb I=", "Bmov mvx pb I={hybrid_on}*")
    return add_probes(adjusted)


def parameters(profile, pol=1, warm=False):
    iset = lt_current(R2, "maximum")
    return dict(BASE, iset=iset, cport=profile.port, cmov=profile.mov, cbridge=profile.bridge, ctvs=profile.tvs,
                cq=profile.q2, crect=profile.c1, cb=profile.c35, rg=profile.r32, pol=pol, hybrid_on=0, rleak=profile.leak, rs=1,
                lboard=profile.lin, qfloor=profile.qfloor, qgate=profile.qgate, rdr=profile.qron, isat=profile.qlimit,
                vcb0=9 if warm else 0, vst0=14 if warm else 0, iload="0.2m")


def power_source(transition, state, sign, voltage=22.5):
    if state == "cold":
        start = CONTACT
        points = ((0, 0), (start, 0), (start + transition, voltage * sign))
    else:
        gap = {"warm": 100e-6, "warm5ms": 5e-3}[state]
        start = CONTACT + gap
        points = ((0, voltage * sign), (CONTACT, voltage * sign), (CONTACT + 1e-7, 0), (start, 0), (start + transition, voltage * sign))
    source = "Vbus_src source pb PWL(" + " ".join(f"{t:.10g} {v:g}" for t, v in points) + ")\n"
    return source + "Bsource source jack I=min({ilim},max(-{ilim},v(source,jack)/{rsource}))\nVdrv drv 0 0\n", start


def startup_metrics(start, stop, transition, dt, use_ic):
    edge_limit = start + max(2*transition, 2e-6)
    probes = {"j1_peak": "v(draw)", "mov_peak": "par('abs(i(Vmovcap))')", "bridge_peak": "par('abs(i(Vbridge))')",
              "c1_peak": "par('abs(i(Vc1))')", "tvs_peak": "par('abs(i(Vit))')", "u1_peak": "i(Vharvest)",
              "rect_peak": "v(rect)", "store_peak": "v(store)", "kcl_error": "par('abs(v(kcl))')"}
    stats = [f".meas tran {name} max {node} from={start:.10g} to={stop:.10g}\n" for name, node in probes.items()]
    stats.append(f".meas tran edge_peak max v(draw) from={start:.10g} to={edge_limit:.10g}\n")
    stats.append(f".meas tran post_edge_peak max v(draw) from={edge_limit:.10g} to={stop:.10g}\n")
    for window in (1, 10, 100, 1000):
        stats.append(f".meas tran charge_{window}u integ v(draw) from={start:.10g} to={start+window*1e-6:.10g}\n")
    tail = "uic" if use_ic else ""
    return f".tran {dt:.10g} {stop:.10g} 0 {dt:.10g} {tail}\n" + "".join(stats)


def starter(netlist, name, profile, ramp_us, state, pol=1, rsource=3, ilim=1000, dt_scale=1):
    ramp = ramp_us*1e-6
    warm = state != "cold"
    stim, start = power_source(ramp, state, pol)
    params = dict(parameters(profile, pol, warm), rsource=rsource, ilim=ilim)
    max_step = min(ramp/12, 2e-6)
    stop = start + max(1.2e-3, 2.2*ramp)
    if ramp_us < 10:
        max_step = max(max_step, 15e-9)
    metrics = startup_metrics(start, stop, ramp, max_step*dt_scale, not warm)
    return name, params, protection_model(netlist, profile) + stim + metrics


def startup_cases(netlist):
    for tag, ramp in product(PROFILES, RAMPS_US):
        yield starter(netlist, f"cold_{tag}_{ramp:g}us", PROFILES[tag], ramp, "cold")
    for tag, ramp, state in product(("current", "upper", "c220", "c220_slow", "hybrid"), RAMPS_US, ("warm", "warm5ms")):
        if state == "warm5ms" and ramp < 10:
            continue
        yield starter(netlist, f"{state}_{tag}_{ramp:g}us", PROFILES[tag], ramp, state)
    for tag, ramp, (sign, impedance) in product(("current", "c220"), (0.1, 1, 10), ((-1, 3), (1, 42))):
        yield starter(netlist, f"corner_{tag}_{ramp:g}us_{sign:+d}pol_{impedance}r", PROFILES[tag], ramp, "cold", sign, impedance)
    for tag, ramp in product(("current", "upper", "c220", "c220_slow"), (0.1, 1, 10, 30)):
        yield starter(netlist, f"limited_{tag}_{ramp:g}us", PROFILES[tag], ramp, "cold", ilim=.25)
    for tag, ramp in product(("current", "c220"), (0.1, 1, 10)):
        yield starter(netlist, f"refine_{tag}_{ramp:g}us", PROFILES[tag], ramp, "cold", dt_scale=.25)
    for tag, ramp, state in product(("current", "upper", "c220", "smallq2_c470"), (20, 40, 50, 70), ("cold", "warm", "warm5ms")):
        yield starter(netlist, f"controlled_{tag}_{state}_{ramp:g}us", PROFILES[tag], ramp, state)


def calibration():
    model = "Cknown pa pb 115p\nVzero pb 0 0\nVsjack jack pa 0\nRsource source jack 3\nBjack draw 0 V=i(Vsjack)\n"
    for ramp in RAMPS_US:
        stop = CONTACT + ramp*1e-6
        source = f"Vsrc source pb PWL(0 0 {CONTACT} 0 {stop:.12g} 22.5)\n"
        checks = f".meas tran j1_peak max v(draw)\n.meas tran ramp_mid find v(draw) at={(CONTACT+stop)/2:.12g}\n"
        checks += f".meas tran known_charge integ v(draw) from={CONTACT} to={stop+1e-6:.12g}\n"
        dt = ramp*1e-6/20
        yield f"cal_{ramp:g}us", {}, model + source + checks + f".tran {dt:.10g} {stop+1e-6:.10g} 0 {dt:.10g} uic\n"


def later_cases(netlist):
    metrics = """.tran 1u 70m 0 2u uic
.meas tran q2_gate_open when v(gate2)=4.2 rise=1
.meas tran late_peak max v(draw) from=1m to=70m
.meas tran first_1m max v(draw) from=0 to=1m
.meas tran vstore_20m find v(store) at=20m
.meas tran vstore_70m find v(store) at=70m
.meas tran late_j1 avg v(draw) from=65m to=70m
.meas tran late_q2_vgs min v(gate2) from=65m to=70m
"""
    for tag, ramp, voltage in product(("current", "upper", "c470", "c220", "c220_slow", "smallq2", "smallq2_c470"), (10, 100, 5000), (10, 22.5)):
        profile = PROFILES[tag]
        stim, _ = power_source(ramp*1e-6, "cold", 1, voltage)
        params = dict(parameters(profile), rsource=3, ilim=1000)
        yield f"later_{tag}_{ramp:g}us_{voltage:g}v", params, protection_model(netlist, profile) + stim + metrics


def contact_cases(netlist):
    source = """Vservice source pb 22.5
Bfeed pb feed I=min(0.25,max(0,v(source,feed)/3))
Cexternal feed pb {external} ic=22.5
Llead feed end 200n
Rlead end tip 1
Splug tip jack ctrl 0 contact
.model contact sw(vt=0.5 vh=0.1 ron=0.3 roff=1t)
Vdrv drv 0 0
"""
    for tag, external, state in product(("current", "c220", "hybrid"), ("1n", "100n"), ("cold", "warm")):
        warm = state == "warm"
        start = 5.1e-3 if warm else CONTACT
        initial = "0 1 5m 1 5.000001m 0" if warm else "0 0"
        fixture = source + f"Vcontact ctrl 0 PWL({initial} {start:.10g} 0 {start+1e-9:.10g} 1)\n"
        fixture += startup_metrics(start, start + .0012, 1e-9, 20e-9, True)
        circuit = protection_model(netlist, PROFILES[tag])
        yield f"contact_{tag}_{external}_{state}", dict(parameters(PROFILES[tag], warm=warm), external=external), circuit + fixture


TX_TIMING = """
.meas tran tfall trig v(vbus) val=11.5 fall=1 td=390u targ v(vbus) val=4.5 fall=1 td=390u
.meas tran trise trig v(vbus) val=4.5 rise=1 td=800u targ v(vbus) val=11.5 rise=1 td=800u
.meas tran tx_f when v(vbus)=8 fall=1 td=390u
.meas tran tx_r when v(vbus)=8 rise=1 td=800u
.meas tran tx_low find v(vbus) at=600u
.meas tran vgs2_min min par('v(hvg,src)') from=390u to=1.22m
.meas tran rx_f when v(rxo)=1.65 fall=1 td=390u
.meas tran rx_r when v(rxo)=1.65 rise=1 td=800u
"""


def dali_cases(netlist):
    for tag, high, line in product(("current", "upper", "c470", "c220", "c220_slow", "smallq2", "smallq2_c470"), (12, 16, 20.5), ("10n", "100n")):
        profile = PROFILES[tag]
        stim = bus(high, line).replace("pa", "jack") + drv([400e-6, 816.667e-6], 4.25)
        params = dict(parameters(profile, warm=True), vst0=min(13, high-4), vth=2.7, rdrv=120)
        yield f"dali_{tag}_{high:g}v_{line}", params, protection_model(netlist, profile) + stim + ".tran 0.1u 1.3m uic\n" + TX_TIMING


def foreign_cases(netlist):
    for tag, number, (mode, impedance) in product(("current", "c470", "c220", "c220_slow", "smallq2", "smallq2_c470"), (1, 8, 64), (("on", 40), ("off", "1g"))):
        profile = PROFILES[tag]
        feed = bus(16, f"{100/number}n", rsrc=2 * number).replace("pa", "jack").replace("min(0.25,", f"min({.25/number},")
        stim = "Vsw sw 0 PWL(0 0 300u 0 300.1u 1 716.7u 1 716.8u 0)\nSremote jack pb sw 0 remote\nVdrv drv 0 0\n"
        stim += f".model remote sw(vt=0.5 vh=0.1 ron={3*number} roff=100meg)\n.tran 0.1u 1.2m uic\n"
        check = ".meas tran trise trig v(vbus) val=4.5 rise=1 td=690u targ v(vbus) val=11.5 rise=1 td=690u\n"
        check += ".meas tran gate_max max v(g) from=690u to=1.2m\n"
        params = dict(parameters(profile, warm=True), vst0=13 if mode == "on" else 0, rdrv=impedance, vth=1.2)
        yield f"foreign_{tag}_{number}_{mode}", params, protection_model(netlist, profile) + feed + stim + check


def fault_cases(netlist):
    for tag, (peak, imped, q1mode) in product(("current", "upper", "c470", "c220", "c220_slow", "hybrid", "smallq2", "smallq2_c470"),
                                               ((1000, 2, "inert"), (-1000, 2, "inert"), (4000, 42, "inert"), (4000, 42, "active"))):
        profile = PROFILES[tag]
        body = surge(peak, imped).replace("pa", "jack") + ".tran 5n 400u uic\n" + STRESS + energy("pulse", 0, "400u")
        params = dict(parameters(profile), bvt=34.4, vmov=473, amov=22.7, q1w="1p" if q1mode == "inert" else "1u")
        yield f"hv_surge_{tag}_{peak:+d}v_{q1mode}", params, protection_model(netlist, profile) + body
    for tag in ("current", "upper", "c470", "c220", "c220_slow", "smallq2", "smallq2_c470"):
        profile = PROFILES[tag]
        body = MAINS.replace("pa", "jack") + "Vdrv drv 0 0\n.tran 0.05u 60m 0 5u uic\n" + STRESS + energy("first", 0, "1m")
        params = dict(parameters(profile, warm=True), q1w="1p", bvt=34.4)
        yield f"hv_mains_{tag}", params, protection_model(netlist, profile) + body
    yield from tvs_slope_cases(netlist)


def tvs_slope_cases(netlist):
    high_slope = netlist.replace("rs=0.7 is=1e-12", "rs=1.2 is=1e-12")
    for tag, (peak, imped) in product(("current", "upper", "c470", "c220"), ((1000, 2), (4000, 42))):
        profile = PROFILES[tag]
        body = surge(peak, imped).replace("pa", "jack") + ".tran 5n 400u uic\n" + STRESS
        params = dict(parameters(profile), bvt=34.4, vmov=473, amov=22.7, q1w="1p")
        yield f"hv_tvs_slope_{tag}_{peak}v", params, protection_model(high_slope, profile) + body


def execute(case):
    label, params, circuit = case
    body = " ".join(f"{key}={value}" for key, value in params.items())
    directive = f".param {body}\n" if body else ""
    with TemporaryDirectory(prefix="v4b-inrush-") as path:
        deck = Path(path) / "case.cir"
        deck.write_text(f"{label}\n{directive}{OPTS}{circuit}\n.end\n")
        sim = subprocess.run(["ngspice", "-b", deck], capture_output=True, text=True, timeout=75)
    result = re.findall(r"^([a-z_0-9]+)\s+=\s+([-+0-9.eE]+)", sim.stdout, flags=re.M)
    if sim.returncode or "aborted" in sim.stdout + sim.stderr or not result:
        raise RuntimeError(f"{label}\n{sim.stdout[-1500:]}\n{sim.stderr}")
    return [(label, key, value) for key, value in result]


def main():
    parser = argparse.ArgumentParser(description="DB4B terminal current and capacitor sensitivities")
    parser.add_argument("pattern", nargs="*")
    parser.add_argument("--jobs", type=int, default=6)
    args = parser.parse_args()
    netlist = (HERE / "board.inc").read_text()
    cases = (*calibration(), *startup_cases(netlist), *contact_cases(netlist), *later_cases(netlist),
             *dali_cases(netlist), *foreign_cases(netlist), *fault_cases(netlist))
    selected = [case for case in cases if not args.pattern or any(re.search(term, case[0]) for term in args.pattern)]
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("case", "quantity", "value"))
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for readings in pool.map(execute, selected):
            output.writerows(readings)
            sys.stdout.flush()


if __name__ == "__main__":
    main()
