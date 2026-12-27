import argparse
import csv
from itertools import product
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.dont_write_bytecode = True
from netlist import resub, swap
from run import R2, BASE, HERE, OPTS, RAIL_DIVIDER_A, RAIL_V, STRESS, VREF_V, bus, drv, surge


TVS_SLOPE = 1.0
LEAKY_PMEG = 30 * BASE["pmegis"]
POWER_CHECKS = """
.meas tran run_first when v(run)=1.23 rise=1
.meas tran rail_first when v(rail)=3.0 rise=1
.meas tran run_min min v(run) from=850m to=1100m
.meas tran rail_min min v(rail) from=850m to=1100m
.meas tran rail_end find v(rail) at=1100m
.meas tran store_min min v(store) from=850m to=1100m
.meas tran store_initial find v(store) at=850m
.meas tran vdrive_min min v(vdrive) from=850m to=1100m
.meas tran i_bus_start max i(Vif) from=0 to=20m
.meas tran i_bus_1ms avg i(Vif) from=20m to=21m
.meas tran i_bus_idle avg i(Vif) from=810m to=850m
"""
POWER_BOARDS = {
    "ldo_5m": dict(iset="4.03m", linear=1, eff=1, iq="1u", crail="10u", ifb=0, ven=0.9),
    "fixed_5m": dict(iset="4.03m", linear=0, eff=0.75, iq="22u", crail="25u", ifb=0, ven=1.23),
    "fixed_2m": dict(iset="1.67m", linear=0, eff=0.65, iq="22u", crail="25u", ifb=0, ven=1.23),
    "adj_2m": dict(iset="1.67m", linear=0, eff=0.65, iq="22u", crail="25u", ifb=RAIL_DIVIDER_A, ven=1.23),
    "fixed_180r": dict(iset="1.39333m", linear=0, eff=0.65, iq="22u", crail="25u", ifb=0, ven=1.23),
    "adj_180r": dict(iset="1.39333m", linear=0, eff=0.65, iq="22u", crail="25u", ifb=RAIL_DIVIDER_A, ven=1.23),
    "adj_3m": dict(iset="2.50m", linear=0, eff=0.65, iq="22u", crail="25u", ifb=RAIL_DIVIDER_A, ven=1.23),
}
POWER_STIM = """
Vservice service 0 PWL(0 0 1m {vbus_high})
Bb s pb V=v(service)*(1-v(sw))+0.4*v(sw)
Rsource s pa 3
Vload load 0 PWL(0 0.2m 849.999m 0.2m 850m {runload} 1100m {runload} 1100.001m 0.2m)
Vctl ctl 0 PWL(0 0 849.999m 0 850m 1 1060m 1 1060.001m 0)
Vgap gap 0 PWL(0 0 1059.999m 0 1060m 1 1100m 1 1100.001m 0)
Vpattern pattern 0 PULSE(0 1 850m 8u 8u 408.667u 833.334u)
Bswitch sw 0 V=max(v(pattern)*v(ctl),v(gap))
Vcommand cmd 0 0
.tran 20u 1.18 0 20u uic
"""
RX_CHECKS = """
.meas tran rx_f1 when v(rxo)=1.65 fall=1 td=300u
.meas tran rx_f2 when v(rxo)=1.65 fall=2 td=300u
.meas tran rx_r1 when v(rxo)=1.65 rise=1 td=300u
.meas tran rx_r2 when v(rxo)=1.65 rise=2 td=300u
.meas tran pin_min min v(ninp) from=100u
.meas tran pin_max max v(ninp) from=100u
"""
RX_MODEL = """Bcmp rxraw 0 V=3.3*min(1,max(0,(v(ninp,refs)+v(coupled)-2.1m+4.2m*v(rxo)/3.3)/0.2m+0.5))
Rcmp rxraw rxo 1k
Ccmp rxo 0 0.26n
R12 vlogic refs 330k
R13 refs 0 95.3k
C17 refs 0 100n ic={vref}
Vlogic vlogic 0 SIN({rail} {vripple} 7k)
Vcoupled coupled 0 SIN(0 {vcoupled} 250k)
"""
RX_STIM = """Vquiet q pb PULSE({vb} 2 400u {et} {et} 400u 2m)
Bnoise s q V={vnoise}*sin(6.2831853*350k*time)
Rnoise s pa 3
Vdrv drv 0 0
.tran 35n 1.2m uic
"""
HAZARD_CHECKS = """
.meas tran pin_min min v(ninp)
.meas tran pin_max max v(ninp)
.meas tran vgs2_max max par('v(hvg,src)')
.meas tran vgs2_min min par('v(hvg,src)')
.meas tran vgs1_max max v(g)
.meas tran v_f1_pk max par('abs(v(pl,pf))')
.meas tran p_f1_pk max par('abs(v(pl,pf)*i(Vif))')
.meas tran p_tvs_pk max par('abs(v(rect)*i(Vit))')
"""


def power_cases(netlist):
    power_model = (HERE / "cross_review_power.inc").read_text()
    circuit = swap(netlist, "Bload store 0 I={iload}*min(1,max(0,(v(store)-3)/0.5))", power_model)
    circuit = swap(circuit, "120u ic={vst0}", "{cstore} ic={vst0}")
    for profile, (voltage, load) in product(POWER_BOARDS, ((10, 1), (10, 2), (10, 4), (16, 4), (22.5, 1))):
        params = power_params(profile)
        stim = POWER_STIM.format(vbus_high=voltage, runload=f"{load}m")
        yield f"power_{profile}_{voltage}v_{load}ma", circuit, params, stim + POWER_CHECKS
    for profile in ("fixed_2m", "adj_2m", "fixed_180r", "adj_180r"):
        stim = POWER_STIM.format(vbus_high=10, runload="1m")
        local = swap(stim, "Vcommand cmd 0 0", "Bcommand cmd 0 V=v(pattern)*v(ctl)")
        fixed_bus = resub(r"^Bdrv .*", "Vdrv drv 0 0", circuit)
        yield f"power_{profile}_10v_1ma_local_tx_load", fixed_bus, power_params(profile), local + POWER_CHECKS
        params = dict(power_params(profile), cstore="80u", iset="1.329m" if profile.endswith("_180r") else "1.59m", brk=10)
        leaky = circuit
        params["pmegis"] = LEAKY_PMEG
        yield f"power_{profile}_9.5v_1ma_weak_harvest", leaky, params, swap(stim, "1m 10)", "1m 9.5)") + POWER_CHECKS


def cap_cases(netlist):
    reference = next(case for case in power_cases(netlist) if case[0] == "power_fixed_2m_10v_1ma_local_tx_load")
    _, circuit, _, stim = reference
    for profile, capacitance in product(("fixed_2m", "adj_2m", "fixed_180r", "adj_180r"), ("120u", "150u", "176u")):
        params = dict(power_params(profile), cstore=capacitance)
        yield f"cap_{profile}_{capacitance}_10v_1ma_local_tx_load", circuit, params, stim


def power_params(profile):
    if profile in (f"fixed_{R2}r", f"adj_{R2}r"):
        params = POWER_BOARDS[profile.split("_")[0]+"_2m"] | {"iset": BASE["iset"]}
    else:
        params = POWER_BOARDS[profile]
    return dict(params, cstore="88u", vst0=0, vcb0=0, vout=RAIL_V if profile.startswith("adj") else 3.3)


def rx_cases(netlist):
    circuit = resub(r"^Brx .*", RX_MODEL, netlist)
    trials = ((16, "9u", 0, 0, 0), (16, "9u", 0.15, 0.05, 0), (10, "15u", 0.5, 0.05, 0),
              (16, "100u", 0.5, 0.05, 0.020), (6.5, "100u", 0.15, 0.05, 0))
    for voltage, edge, noise, rail, coupled in trials:
        params = dict(vb=voltage, et=edge, vnoise=noise, vripple=rail, vcoupled=coupled, rail=RAIL_V, vref=VREF_V)
        yield f"rx_{voltage}v_{edge}_{noise:g}v_noise", circuit, params, RX_STIM + RX_CHECKS


def hazard_cases(netlist):
    circuit = netlist
    for sign, vp, ohms in product((1, -1), (1000, 4000), (2, 42)):
        if vp == 4000 and ohms == 2:
            continue
        stim = surge(sign * vp, ohms) + ".tran 5n 400u uic\n"
        params = dict(vst0=0, vmov=473, bvt=34.4, q1w="1p", rtvs=TVS_SLOPE)
        yield f"surge_{sign*vp}v_{ohms}ohm_q1_inert", circuit, params, stim + STRESS + HAZARD_CHECKS


def fault_cases(netlist):
    base = netlist
    params = dict(vst0=0, vcb0=0, bvt=34.4, q1w="1p", rtvs=TVS_SLOPE)
    for sign, q2 in product((1, -1), ("healthy", "short")):
        circuit = base + ("Rfault src 0 0.1\n" if q2 == "short" else "")
        stimulus = f"Vf s pb PWL(0 0 200n {sign*358})\nRfault_source s pa 0.5\nVdrv drv 0 0\n"
        yield f"fault_{sign*358}v_q2_{q2}", circuit, params, stimulus + ".tran 20n 500u uic\n" + STRESS + HAZARD_CHECKS


def tx_cases(netlist):
    stim = bus(20.5, "100n") + drv([400e-6, 1.233333e-3], 4.25)
    checks = """
.meas tran v_low_first find v(vbus) at=450u
.meas tran v_low_late find v(vbus) at=1.23m
.meas tran gate_late find v(g) at=1.23m
.meas tran tfall trig v(vbus) val=11.5 fall=1 td=390u targ v(vbus) val=4.5 fall=1 td=390u
.meas tran trise trig v(vbus) val=4.5 rise=1 td=1.2m targ v(vbus) val=11.5 rise=1 td=1.2m
"""
    for tag, params in (("typ", {}), ("low_cc", dict(cc="100n")), ("low_cgd", dict(c14="294p")),
                        ("high_cgd", dict(c14="365p")), ("weak_gate_hot", dict(vth=2.7, rdrv=120, cc="100n", rf=3.465))):
        yield f"tx_20.5v_100n_{tag}", netlist, params, stim + ".tran 0.1u 1.6m uic\n" + checks


def simulate(case, directory):
    name, circuit, params, body = case
    defaults = dict(BASE, **params)
    parameters = " ".join(f"{key}={value}" for key, value in defaults.items())
    deck = Path(directory) / "review.cir"
    deck.write_text(f"{name}\n.param {parameters}\n{circuit}\n{OPTS}{body}.end\n")
    sim = subprocess.run(["ngspice", "-b", deck], capture_output=True, text=True)
    if sim.returncode or "aborted" in sim.stdout + sim.stderr:
        raise RuntimeError(f"{name}\n{sim.stdout[-1500:]}\n{sim.stderr}")
    return re.findall(r"^([a-z_0-9]+)\s+=\s+([-+0-9.eE]+)", sim.stdout, flags=re.M)


def main():
    parser = argparse.ArgumentParser(description="Additional DB4B ngspice screens")
    parser.add_argument("case", nargs="*", help="Case name substrings")
    args = parser.parse_args()
    netlist = (HERE / "board.inc").read_text()
    cases = (*power_cases(netlist), *cap_cases(netlist), *rx_cases(netlist), *tx_cases(netlist),
             *hazard_cases(netlist), *fault_cases(netlist))
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("case", "quantity", "value"))
    with TemporaryDirectory(prefix="db4b-cross-review-") as directory:
        for case in cases:
            if not args.case or any(pattern in case[0] for pattern in args.case):
                output.writerows((case[0], key, value) for key, value in simulate(case, directory))
                sys.stdout.flush()


if __name__ == "__main__":
    main()
