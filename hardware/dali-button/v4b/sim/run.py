import csv
from concurrent.futures import ThreadPoolExecutor
import os
import pathlib
import re
import subprocess
import sys

from netlist import RELTOL_STEPS, tolerance_variants

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "out"
HALF = 416.7e-6
R2 = 120
BUDGET_MA = 3.0
BUCK_FB_V = 0.8
RAIL_DIVIDER_K = (150, 47)
RX_DIVIDER_K = (330, 95.3)
RAIL_V = BUCK_FB_V * (1 + RAIL_DIVIDER_K[0] / RAIL_DIVIDER_K[1])
RAIL_DIVIDER_A = BUCK_FB_V / (RAIL_DIVIDER_K[1] * 1000)
VREF_V = RAIL_V * RX_DIVIDER_K[1] / sum(RX_DIVIDER_K)
BASE = dict(rf=3.3, brk=1, vz10=10, vz24=24, vz27=27, bvt=32.75, bvt24=28.1, vmov=430, isat=9.6, rdr=1.0, vthh=3.0,
            rs=1.0, rstr="660k", cb="22n", vcb0=9, rg="330k", igl=0, rdet="300k", rbe="47k", cbe="2.2n", bfq=290, q1w="1u", vth=2.0,
            c33="220p", c14="330p", r8="4.7k", cc="200n", rdrv=40, rpd="2.2k", vg0=0, iset="2.085m", vst0=13, iload="1m",
            rleg="300k", rn="43k", vref=VREF_V, cbr="34p", ctvs="490p", rtvs=0.583, cmov="115p", pmegis=5.06e-7,
            isbat=4.44e-8, zleak=1, tvsleak=1, nmov=34.8, kmov=80.8, bmov=10.68, imov=0.362, hmov=7.65, tcmov=-5e-4,
            icb="50p", q1ron="36m", cs=1, vos=0, ltrk="15n", ltvs="8n", q2ilk=1, q2cs=1, q2igs=0, q2gd=0.5)
RUN_RISE_V = 5.67
OPTS = ".options method=gear reltol=1m abstol=1n vntol=10u gmin=1e-12\n"
STRESS = """
.meas tran i_in_pk max par('abs(i(Vif))')
.meas tran v_qhv_pk max par('-v(src)')
.meas tran v_rect_pk max v(rect)
.meas tran v_u1_pk max par('v(rect)-v(chg)')
.meas tran v_store_pk max v(store)
.meas tran i_qhv_pk max i(Vih)
.meas tran p_qhv_pk max par('-v(src)*i(Vih)')
.meas tran i_tvs_pk max par('abs(i(Vit))')
.meas tran i_q1_pk max par('abs(i(Viq))')
.meas tran v_n_min min v(n)
.meas tran v_n_max max v(n)
.meas tran p_q1_pk max par('v(rect)*i(Viq)')
.meas tran e_q1 integ par('v(rect)*i(Viq)') from=1n
"""


def bus(hi, cl, rsrc=2):
    return "Bfeed pb pa I=min(0.25,max(0,(%s-v(pa,pb))/%s))\nCline pa pb %s ic=%s\n" % (hi, rsrc, cl, hi)


def drv(edges, level=5):
    pts, v = ["0 0"], 0
    for t in edges:
        nv = level - v
        pts.append("%.7g %g %.7g %g" % (t, v, t + 2e-8, nv))
        v = nv
    return "Vdrv drv 0 PWL(%s)\n" % " ".join(pts)


def energy(tag, t0, t1):
    return (".meas tran e_qhv_%s integ par('-v(src)*i(Vih)') from=%s to=%s\n"
            ".meas tran e_tvs_%s integ par('abs(v(rect)*i(Vit))') from=%s to=%s\n"
            ".meas tran e_mov_%s integ par('abs(v(vmv)*i(Vimov))') from=%s to=%s\n"
            ".meas tran e_f1_%s integ par('i(Vif)*i(Vif)*%s') from=%s to=%s\n"
            % (tag, t0, t1, tag, t0, t1, tag, t0, t1, tag, "{rf}", t0, t1))


def surge(vp, rs):
    return ("Bs s pb V=%s*1.037*(exp(-time/68.2u)-exp(-time/0.405u))\nRsg s pa %s\nVdrv drv 0 0\n" % (vp, rs))


MAINS = "Venv env 0 PWL(0 0 0.2u 1)\nBm s pb V=v(env)*358*cos(314.159*time)\nRsm s pa 0.5\n"
T0 = 400e-6
TX_EDGES = [T0, T0 + HALF, T0 + 3 * HALF, T0 + 5 * HALF]
TX_MEAS = """
.meas tran f1 when v(vbus)=8 fall=1 td=300u
.meas tran r1 when v(vbus)=8 rise=1 td=300u
.meas tran f2 when v(vbus)=8 fall=2 td=300u
.meas tran r2 when v(vbus)=8 rise=2 td=300u
.meas tran tfall trig v(vbus) val=11.5 fall=1 td=300u targ v(vbus) val=4.5 fall=1 td=300u
.meas tran trise trig v(vbus) val=4.5 rise=1 td=300u targ v(vbus) val=11.5 rise=1 td=300u
.meas tran v_low find v(vbus) at=700u
.meas tran i_in_pk max par('abs(i(Vif))') from=300u to=3.2m
.meas tran vgs_min min par('v(hvg)-v(src)') from=300u to=3.2m
.meas tran i_lim_pk max par('abs(i(Vic3))') from=300u to=3.2m
.meas tran i_ov_pk max par('abs(i(Vic4))') from=300u to=3.2m
.meas tran ef1 when v(rxo)=1.65 fall=1 td=300u
.meas tran er1 when v(rxo)=1.65 rise=1 td=300u
"""


def tx_case(name, hi, cl, **kw):
    checks = [("tfall", 3e-6, 15e-6), ("trise", 3e-6, 15e-6), ("v_low", 0, 4.5),
              ("halfbit_err", -16.7e-6, 16.7e-6), ("pattern", -2e-6, 2e-6), ("vgs_min", 5.5, 11),
              ("i_lim_pk", 0, 1e-3), ("i_ov_pk", 0, 1e-4), ("echo_err", 0, 8e-6)]
    if hi < 12:
        checks = [c for c in checks if c[0] not in ("tfall", "trise")]
    body = bus(hi, cl) + drv(TX_EDGES) + OPTS + ".tran 0.2u 3.4m uic\n" + TX_MEAS
    return dict(name=name, body=body, checks=checks, params=dict(vcb0=min(9.5, hi - 1.5), vst0=min(13, hi - 4), **kw))


def signal_cases():
    out = []
    for hi in (12, 16, 22.5):
        for cl in ("10n", "100n"):
            for vth in (1.2, 2.0, 2.7):
                out.append(tx_case("tx_%s_%s_vth%s" % (hi, cl, vth), hi, cl, vth=vth))
    out.append(tx_case("tx_16_10n_hot_weak_gate", 16, "10n", vthh=3.5, rdr=1.92, isat=5.2, igl="1.5u", brk=10))
    out.append(tx_case("tx_10_10n_weak_gate", 10, "10n", vthh=3.5, rdr=1.92, isat=5.2, igl="1.5u", vz10=9.4))
    out.append(tx_case("tx_16_220n", 16, "220n"))
    for tag, kw in (("typ", {}), ("lo", dict(vref=0.97 * VREF_V, rn="43.86k", rleg="297k", brk=10)),
                    ("hi", dict(vref=1.03 * VREF_V, rn="42.14k", rleg="303k", brk=0.1))):
        body = ("Vb pa pb PWL(0 16 1m 16 9m 4 10m 4 18m 16)\nVdrv drv 0 0\n" + OPTS + ".tran 2u 18m uic\n"
                ".meas tran th_fall find v(vbus) when v(rxo)=1.65 fall=1 td=1m\n"
                ".meas tran th_rise find v(vbus) when v(rxo)=1.65 rise=1 td=1m\n")
        out.append(dict(name="rx_threshold_" + tag, body=body, params=kw,
                        checks=[("th_fall", 6.5, 9.5), ("th_rise", 6.5, 9.5)]))
    return out


def mains_cases():
    out = []
    hit = [("v_rect_pk", 0, 40), ("v_u1_pk", 0, 40), ("v_qhv_pk", 0, 885), ("v_store_pk", 0, 28),
           ("e_qhv_first", 0, 1.5e-3), ("i_qhv_pk", 0, 3), ("i_rx_neg_bound", 0, 1e-4), ("v_n_max", -1, 5.5), ("vg_late", -1, 1.5)]
    late = ".meas tran vg_late max par('v(hvg)-v(src)') from=5m to=60m\n.meas tran i_late max par('abs(i(Vif))') from=5m to=60m\n"
    for tag, kw in (("typ", {}), ("strong", dict(isat=14, vthh=2.5, rdr=0.9, vz10=10.6, bvt=31.1)),
                    ("empty", dict(vst0=0)), ("tvs_hi", dict(bvt=34.4))):
        out.append(dict(name="mains_idle_" + tag, params=kw, checks=hit + [("i_late", 0, 3e-3), ("p_mains_avg", 0, 0.6)],
                        body=MAINS + "Vdrv drv 0 0\n" + OPTS + ".tran 0.05u 60m 0 5u uic\n" + STRESS + late
                        + energy("first", 0, "1m") + ".meas tran p_mains_avg avg par('v(vbus)*i(Vif)') from=40m to=60m\n"))
    out.append(dict(name="mains_during_tx_low", params=dict(vg0=5, isat=14, vthh=2.5), checks=hit[:6] + [("i_q1_pk", 0, 3)],
                    body=MAINS + "Vdrv drv 0 5\n" + OPTS + ".tran 0.05u 20m 0 5u uic\n" + STRESS + late.replace("60m", "20m")
                    + energy("first", 0, "1m")))
    out.append(dict(name="mains_key_pressed", params=dict(vcb0=0, vst0=10), checks=[("i_press", 0, 3e-3), ("e_qhv_press", 0, 1e-4)],
                    body=MAINS + drv([25e-3, 26.7e-3]) + OPTS + ".tran 1u 40m uic\n" + STRESS
                    + ".meas tran i_press max par('abs(i(Vif))') from=25m to=27m\n"
                    ".meas tran e_qhv_press integ par('-v(src)*i(Vih)') from=25m to=27m\n"))
    for hi in (10, 16):
        out.append(dict(name="recover_after_mains_%sV" % hi, params=dict(vcb0=0, vst0=0, vthh=3.5),
                        checks=[("t_on", 0, 0.1), ("t_run", 0, 1.2), ("v_rect_pk", 0, 40)],
                        body=("Venv env 0 PWL(0 1 25m 1 25.01m 0)\nVbv busv 0 PWL(0 0 30m 0 30.1m %s)\n"
                              "Bm s pb V=v(env)*358*cos(6.2832*50*time)+v(busv)\nRsm s pa 2\nVdrv drv 0 0\n" % hi)
                        + OPTS + ".tran 5u 1250m uic\n" + STRESS
                        + ".meas tran t_on_abs when par('v(hvg)-v(src)')=5.5 rise=last\n"
                        ".meas tran t_run_abs when v(store)=%s rise=last\n" % RUN_RISE_V))
    return out


def surge_cases():
    out = []
    sur = [("v_rect_pk", 0, 40), ("v_u1_pk", 0, 40), ("v_qhv_pk", 0, 885), ("e_qhv_all", 0, 1.5e-3),
           ("e_mov_all", 0, 28), ("i_tvs_pk", 0, 8.8), ("i_rx_neg_bound", 0, 1e-4)]
    for vp, rs in ((1000, 42), (2000, 42), (4000, 42), (1000, 2)):
        for tag, kw in (("empty", dict(vst0=0)), ("worst", dict(vst0=0, vmov=473, bvt=34.4, isat=14, vthh=2.5))):
            out.append(dict(name="surge_%dV_%dohm_%s" % (vp, rs, tag), params=kw, checks=sur,
                            body=surge(vp, rs) + OPTS + ".tran 5n 400u uic\n" + STRESS + energy("all", 0, "400u")))
    out.append(dict(name="spike_35V_100us_at_10V", params=dict(vst0=6, vcb0=8.5),
                    checks=[("t_blind", 0, 1e-3), ("v_store_min", 5, 30), ("v_rect_pk", 0, 40)],
                    body="Vb s pb PWL(0 10 1m 10 1.001m 35 1.1m 35 1.101m 10)\nRsb s pa 5\nVdrv drv 0 0\n" + OPTS
                    + ".tran 0.2u 6m uic\n" + STRESS
                    + ".meas tran t_off_abs when par('v(hvg)-v(src)')=4 fall=1\n.meas tran t_back_abs when par('v(hvg)-v(src)')=5.5 rise=last\n"
                    ".meas tran v_store_min min v(store)\n"))
    for tag, kw in (("typ", {}), ("lo", dict(vz24=22.8)), ("hi", dict(vz24=25.6)),
                    ("lo_gain_hi", dict(vz24=22.8, bfq=450)), ("hi_gain_lo", dict(vz24=25.6, bfq=20))):
        out.append(dict(name="slow_overvoltage_" + tag, params=dict(vst0=14, bvt=31.1, **kw),
                        checks=[("v_trip", 23.5, 31), ("i_tvs_run", 0, 1e-3)],
                        body="Vb s pb PWL(0 16 1m 16 121m 40 130m 40)\nRsb s pa 5\nVdrv drv 0 0\n" + OPTS
                        + ".tran 5u 130m uic\n" + STRESS
                        + ".meas tran v_trip find v(vbus) when par('v(hvg)-v(src)')=4 fall=1\n"
                        ".meas tran i_tvs_run max par('abs(i(Vit))') from=2m to=130m\n"))
    return out


def supply_cases():
    out = []
    out.append(dict(name="startup_10V", params=dict(vst0=0, vcb0=0, vthh=3.5, iset="1.329m", iload="0.2m"),
                    checks=[("t_run", 0, 1.2)],
                    body="Vb s pb PWL(0 0 1m 10)\nRsb s pa 5\nVdrv drv 0 0\n" + OPTS + ".tran 20u 1.3 uic\n"
                    + ".meas tran t_run_abs when v(store)=%s rise=1\n" % RUN_RISE_V))
    for tag, n, kw in (("powered", 1, dict(vst0=13)), ("powered_low_store", 1, dict(vst0=6, vth=1.2)),
                       ("unpowered", 1, dict(vst0=0, rdrv="1g")), ("unpowered_low_vth", 1, dict(vst0=0, rdrv="1g", vth=1.2)),
                       ("unpowered_low_vth_x8", 8, dict(vst0=0, rdrv="1g", vth=1.2)),
                       ("unpowered_low_vth_2mA_x64", 64, dict(vst0=0, rdrv="1g", vth=1.2, iset="1.79m"))):
        feed = "Bfeed pb pa I=min(%g,max(0,(16-v(pa,pb))/%g))\nCline pa pb %gn ic=16\n" % (0.25 / n, 2.0 * n, 100.0 / n)
        out.append(dict(name="foreign_edge_" + tag, params=dict(vcb0=9, **kw),
                        checks=[("e_q1_edge", -1e-7, 1e-7)] if n == 64 else [("trise_foreign", 0, 15e-6), ("e_q1_edge", -1e-6, 2.9e-3)],
                        body=feed + "Vsw sw 0 PWL(0 0 300u 0 300.1u 1 716.7u 1 716.8u 0)\nSm pa pb sw 0 swm\n"
                        ".model swm sw(vt=0.5 vh=0.1 ron=%g roff=100meg)\nVdrv drv 0 0\n" % (3.0 * n) + OPTS
                        + ".tran 0.1u 1.2m uic\n" + STRESS
                        + ".meas tran trise_foreign trig v(vbus) val=4.5 rise=1 td=600u targ v(vbus) val=11.5 rise=1 td=600u\n"
                        ".meas tran e_q1_edge integ par('v(rect)*i(Viq)') from=600u to=1.2m\n"))
    for tag, iset, cap in (("2mA", "1.79m", 2e-3), ("3mA", "2.67m", 3e-3), ("5mA", "4.03m", 5e-3)):
        out.append(dict(name="idle_current_" + tag, params=dict(iset=iset, vst0=15, vcb0=9.5, iload=iset),
                        checks=[("i_bus_avg", 0, cap)],
                        body="Vb s pb 22.5\nRsb s pa 5\nVdrv drv 0 0\n" + OPTS + ".tran 20u 60m uic\n"
                        + ".meas tran i_bus_avg avg i(Vif) from=30m to=60m\n"))
    return out


def eft_source(volts):
    burst = "".join("+ %.9g 0 %.9g %g %.9g %g %.9g 0\n" % (t, t + 5e-9, volts, t + 55e-9, volts / 2, t + 2e-7)
                    for t in (k * 1e-5 + 1e-6 for k in range(30)))
    return "Vdc dc pb 16\nVe s dc PWL(0 0\n" + burst + "+ 1m 0)\nRse s pa 50\nVdrv drv 0 0\n"


def eft_cases():
    out = []
    out.append(dict(name="eft_burst_1kV_100kHz", params=dict(vst0=12),
                    checks=[("v_rect_pk", 0, 40), ("v_u1_pk", 0, 40), ("v_qhv_pk", 0, 885), ("e_qhv_all", 0, 1.5e-3),
                            ("v_store_min", 5, 30)],
                    body=eft_source(1000) + OPTS
                    + ".tran 1n 400u uic\n" + STRESS + energy("all", 0, "400u") + ".meas tran v_store_min min v(store)\n"))
    return out


def cases():
    out = signal_cases() + mains_cases() + surge_cases() + supply_cases() + eft_cases()
    q1 = [("i_q1_pk", 0, 24), ("p_q1_pk", 0, 360), ("e_q1", -1e-4, 2.9e-3)]
    inert = []
    for c in out:
        if c["name"].split("_")[0] in ("mains", "surge", "spike", "eft", "recover"):
            c["checks"] = c["checks"] + q1
            if c["name"] in ("mains_idle_typ", "surge_4000V_42ohm_worst", "surge_1000V_2ohm_worst", "spike_35V_100us_at_10V",
                             "eft_burst_1kV_100kHz"):
                inert.append(dict(name=c["name"] + "_q1_inert", params=dict(c.get("params", {}), q1w="1p"), body=c["body"],
                                  checks=[("v_rect_pk", 0, 40), ("v_u1_pk", 0, 40), ("i_tvs_pk", 0, 8.8), ("v_qhv_pk", 0, 885)]))
    return out + inert


def write_deck(case):
    params = dict(BASE)
    params.update(case.get("params", {}))
    text = "DB4B %s\n.param %s\n.include ../board.inc\n%s.end\n" % (
        case["name"], " ".join("%s=%s" % kv for kv in params.items()), case["body"].replace("{rf}", str(params["rf"])))
    path = OUT / (case["name"] + ".cir")
    path.write_text(text)
    return path


def run_deck(path):
    original = path.read_text()
    try:
        for reltol, text in tolerance_variants(original):
            path.write_text(text)
            vals = run_once(path)
            if not vals["_aborted"]:
                break
        else:
            raise RuntimeError(f"{path.name}: all integration tolerances failed")
    finally:
        path.write_text(original)
    if reltol != RELTOL_STEPS[0]:
        vals["reltol_m"] = float(reltol[:-1])
    return vals


def run_once(path):
    res = subprocess.run(["ngspice", "-n", "-b", path.name], cwd=path.parent, capture_output=True, text=True, timeout=1500)
    vals = {}
    for line in res.stdout.splitlines():
        m = re.match(r"^([a-z_0-9]+)\s+=\s+([-+0-9.eE]+)", line)
        if m:
            vals[m.group(1)] = float(m.group(2))
    log = (res.stdout + res.stderr).lower()
    vals["_aborted"] = bool(res.returncode or not vals or "aborted" in log or "fatal error" in log)
    return vals


def derive(case, v):
    if "f1" in v and "r1" in v:
        v["halfbit_err"] = v["r1"] - v["f1"] - HALF
    if "f2" in v and "r2" in v and "halfbit_err" in v:
        v["pattern"] = (v["r2"] - v["f2"] - 2 * HALF) - v["halfbit_err"]
    if "ef1" in v and "er1" in v and "halfbit_err" in v:
        v["echo_err"] = (v["er1"] - v["ef1"] - HALF) - v["halfbit_err"]
    if "t_on_abs" in v:
        v["t_on"] = v["t_on_abs"] - 0.030
    if "v_n_min" in v:
        v["i_rx_neg_bound"] = max(0, -v["v_n_min"]) / 9900
    if "t_run_abs" in v:
        v["t_run"] = v["t_run_abs"] - (0.030 if "recover" in case["name"] else 0.0)
    if "t_off_abs" in v and "t_back_abs" in v:
        v["t_blind"] = v["t_back_abs"] - v["t_off_abs"]
    return v


def simulate_case(case):
    return derive(case, run_deck(write_deck(case)))


def main(argv):
    OUT.mkdir(exist_ok=True)
    selected = [c for c in cases() if not argv or any(a in c["name"] for a in argv)]
    rows, failed = [], 0
    if not selected:
        raise ValueError("No matching simulations")
    with ThreadPoolExecutor(int(os.environ.get("DB4B_JOBS", 1))) as pool:
        traces = list(pool.map(simulate_case, selected))
    for case, v in zip(selected, traces, strict=True):
        for name, lo, hi in case["checks"]:
            val = v.get(name)
            ok = val is not None and lo <= val <= hi and not v["_aborted"]
            failed += 0 if ok else 1
            rows.append((case["name"], name, "" if val is None else "%.6g" % val, "%g" % lo, "%g" % hi, "ok" if ok else "FAIL"))
        for name in sorted(k for k in v if k not in {c[0] for c in case["checks"]} and not k.startswith("_")):
            rows.append((case["name"], name, "%.6g" % v[name], "", "", ""))
    output = HERE / ("selected.csv" if argv else "results.csv")
    with open(output.with_suffix(".tmp"), "w", newline="") as f:
        csv.writer(f, lineterminator="\n").writerows([("case", "quantity", "value", "min", "max", "verdict")] + rows)
    output.with_suffix(".tmp").replace(output)
    for r in rows:
        if r[5]:
            print("%-34s %-13s %12s  [%s, %s] %s" % r)
    print("%d cases, %d checks, %d failed" % (len(selected), sum(1 for r in rows if r[5]), failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
