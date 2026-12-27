import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
import math
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np

import cutoff
import fault_screen as fs
from netlist import swap
import run
import transient
import vendor

HERE = Path(__file__).resolve().parent
BOARD = (HERE / "board.inc").read_text()
FITTED = (HERE / "board_h100.inc").read_text()
FITTED_Q2 = "Xq2 qd hvg src ipd95r1k2p7 vth={vthh} ron={rdr} w={isat/9.6} ilk={q2ilk} cs={q2cs} igs={q2igs} vgi0={vcb0} gd={q2gd}\n"
VENDOR_Q2 = "Xq2 qd hvg src IPD95R1K2P7_L1\n"
TEMPS = (-20, 25, 85)
RETRY_RELTOL = (1, 0.9, 0.8, 1.2, 0.7, 1.5)
ZTH_R = (0.0012937, 0.0024663, 0.0088575, 0.099336, 0.11613, 0.37337, 1.7986)
ZTH_C = (1.1953e-06, 6.4376e-06, 1.6913e-05, 5.1053e-05, 0.0011174, 0.0010299, 0.0019698)
TJ_MAX = 150
SOA_25 = {
    1e-6: ((1, 0.324), (49.7, 16.08), (241.5, 16.08), (649, 5.92), (950, 2.46)),
    1e-5: ((1, 0.324), (49.7, 16.08), (63.5, 16.08), (163, 6.27), (950, 0.146)),
    1e-4: ((1, 0.324), (35.3, 11.43), (59.6, 6.76), (950, 0.0223)),
}
SOA_80 = {
    1e-6: ((1, 0.322), (49.6, 15.96), (134, 15.96), (950, 2.25)),
    1e-5: ((1, 0.322), (42.1, 13.57), (256, 2.22), (950, 0.147)),
    1e-4: ((1, 0.322), (26.4, 8.50), (101, 2.23), (950, 0.0220)),
}
SOA_HOT_C = 80
NFR25H_PULSE = ((1e-6, 750), (2e-6, 530), (5.6e-6, 370), (1e-5, 325), (1.7e-5, 286), (5e-5, 240), (1e-4, 210),
                (1e-3, 116), (1e-2, 38))
SMAJ_PPP_1US = 3800
SMAJ_PPP_SLOPE = -0.326
ABS10_IFSM = 35
MOV_8_20_A = 1200
MOV_ENERGY_J = 28
LT3092_ABS_V = 40
CUTOFF_PARAMS = dict(bvt=34.4, vst0=13, vcb0=9.5, vg0=5, vthh=2.5, isat=14, bfq=100)
SMAJ24CA_MAX = 29.5
SMAJ24CA_RS = 0.42
CUTOFF_STATES = (("tx", 0), ("tx", 90), ("idle", 0), ("cold_prebiased", 0), ("cold", 0))
CUTOFF_END = 120e-6
PREROLL = 3e-3
TX_LEAD = 100e-6
DALI_V = 16
MAINS_R = 0.5
CUTOFF_STEP = 20e-9
BIAS_SETTLE = 0.5
BIAS_STORE_V = 7.4
BIAS_TX = 1e-3
BIAS_BUS_V = 9.5
LEAKAGE = {"typical": {}, "bjt_limit": dict(icb="10n"), "bjt_100x_typical": dict(icb="5n"),
           "gate_limit": dict(zleak=1, q2igs="1u", q2ilk=100), "all_limit": dict(zleak=1, icb="10n", q2igs="1u", q2ilk=100)}
BUS_LOW_MAX_V = 4.5
ICB_BRACKET = (5e-9, 50e-9)
ICB_STEPS = 6
OV_BUS_V = 22.5
OV_SETTLE = 0.1
GATE_TRIP_V = 5.5
ZENERS = (("BZT52C24", "z24", "vz24", (22.8, 24, 25.2)), ("BZT52C27", "z27", "vz27", (25.65, 27, 28.35)))
SURGE_END = 400e-6
SURGE_STEP = 5e-9
SURGE_CASES = ((1000, 42), (1000, 2))
WORST = dict(vst0=0, vmov=473, bvt=34.4, isat=14, vthh=2.5)
STORE_C = 100e-6
STORE_LOW = 0.8
CERAMIC_STORE = 2 * 10e-6 * 0.728
SOFTSTART_C = 53e-6
U2_TOP = 1e6
U2_BOTTOM = 100e3
U2_FEEDBACK = 3e6
U2_PULLUP = 100e3
U2_RISE_MIN_V = 0.4804
U2_FALL_MAX_V = 0.5097
VDRV_DROP = 0.15
RUN_RISE_MIN = U2_RISE_MIN_V * (1 + U2_TOP / U2_BOTTOM + U2_TOP / U2_FEEDBACK)
RUN_FALL_MAX = ((U2_FALL_MAX_V * (1 + U2_TOP / U2_BOTTOM + U2_TOP / (U2_FEEDBACK + U2_PULLUP))
                 + VDRV_DROP * U2_TOP / (U2_FEEDBACK + U2_PULLUP)) / (1 + U2_TOP / (U2_FEEDBACK + U2_PULLUP)))
VDRV_FALL = 4.06


def traces(board, params, body, vectors, end, step, ps=False):
    for scale in RETRY_RELTOL:
        options = body.replace(run.OPTS, run.OPTS.replace("reltol=1m", f"reltol={scale}m"))
        try:
            data = (vendor_traces if ps else transient.simulate)(params, board + options, vectors, end, step)
        except (RuntimeError, ValueError) as error:
            failure = error
            continue
        if scale != RETRY_RELTOL[0]:
            print(f"retried reltol={scale}m", file=sys.stderr)
        return data
    raise RuntimeError(str(failure)) from failure


def vendor_traces(params, deck, vectors, end, step):
    settings = ".param " + " ".join(f"{k}={v}" for k, v in params.items())
    text = (f"DB4B\n.lib {vendor.library('ipd95r1k2p7')}\n{settings}\n{deck}.save {' '.join(vectors)}\n"
            f".tran {step} {end} 0 {step} uic\n.end\n")
    _, blob = vendor.run_ps(text)
    with TemporaryDirectory(prefix="db4b-raw-") as folder:
        raw = Path(folder) / "run.raw"
        raw.write_bytes(blob)
        data = transient.binary(raw)
    if data["time"][-1] < end - 1e-11:
        raise RuntimeError("Truncated vendor transient run")
    return data


def branch(data, name):
    return next(v for k, v in data.items() if name in k)


def zth_rise(t, p):
    rise = np.zeros(len(ZTH_R))
    peak = 0.0
    for k in range(1, len(t)):
        dt = t[k] - t[k - 1]
        for n, (r, c) in enumerate(zip(ZTH_R, ZTH_C)):
            decay = math.exp(-dt / (r * c))
            rise[n] = rise[n] * decay + p[k] * r * (1 - decay)
        peak = max(peak, rise.sum())
    return peak


def loglog(points, x):
    xs, ys = zip(*points)
    if x <= xs[0]:
        return ys[0]
    if x >= xs[-1]:
        return ys[-1]
    return float(np.exp(np.interp(math.log(x), np.log(xs), np.log(ys))))


def soa_limit(vds, width, case_c):
    table = SOA_25 if case_c <= 25 else SOA_80
    widths = sorted(table)
    w = min(max(width, widths[0]), widths[-1])
    lo = max(x for x in widths if x <= w)
    hi = min(x for x in widths if x >= w)
    a, b = loglog(table[lo][1:], vds), loglog(table[hi][1:], vds)
    if hi == lo:
        return a
    f = math.log(w / lo) / math.log(hi / lo)
    return math.exp(math.log(a) + f * (math.log(b) - math.log(a)))


def pulse_rating(points, width):
    return loglog(points, width) if width >= points[0][0] else points[0][1]


def q2_stress(t, vds, ich, case_c):
    p = np.maximum(vds * ich, 0)
    energy = float(np.trapezoid(p, t))
    peak = float(p.max())
    width = energy / peak if peak > 0 else 0.0
    ratio = max((i / soa_limit(max(v, 1), width, case_c) for v, i in zip(vds, ich) if i > 0 and v > 1), default=0.0)
    rise = zth_rise(t, p)
    return dict(i_peak_a=float(ich.max()), vds_peak_v=float(vds.max()), p_peak_w=peak, energy_j=energy,
                width_s=width, tj_rise_k=rise, tj_peak_c=case_c + rise, soa_ratio=ratio)


def cutoff_board(model, tvs, board=BOARD):
    if model == "vendor":
        board = swap(board, FITTED_Q2, VENDOR_Q2)
    if tvs == "SMAJ24CA":
        board = swap(swap(board, "bv={bvt-0.592} ibv=1m", "bv={bvt24-0.592} ibv=1m"), "rs={rtvs}", f"rs={SMAJ24CA_RS}")
    return board


def warm_source(phase, mode):
    angle = math.pi / 2 + math.radians(phase)
    tx = PREROLL - TX_LEAD if mode == "tx" else 2 * PREROLL
    return (f"Venv env 0 PWL(0 0 {PREROLL} 0 {PREROLL + fs.CONNECT_TIME} 1)\n"
            f"Bm s pb V={fs.PEAK_MAINS}*sin({2 * math.pi * fs.LINE_HZ}*(time-{PREROLL})+{angle})\n"
            f"Bmains s pa I=v(env)*v(s,pa)/{MAINS_R}\n"
            f"Bfeed pb pa I=(1-v(env))*min(0.25,max(0,({DALI_V}-v(pa,pb))/2))\nCline pa pb 100n\n"
            f"Vdrv drv 0 PWL(0 0 {tx} 0 {tx + 2e-8} 5)\n")


def cutoff_case(model, temp, mode, phase, tvs="SMAJ28CA"):
    warm = mode not in ("cold", "cold_prebiased")
    params = run.BASE | CUTOFF_PARAMS | dict(bvt24=SMAJ24CA_MAX, vst0=13 * warm, vcb0=9.5 * warm, vg0=0)
    start = 0 if mode == "cold" else PREROLL
    source = (fs.drive_mains(math.pi / 2 + math.radians(phase), MAINS_R, 1) + "Cline pa pb 100n\n"
              if mode == "cold" else warm_source(phase, mode))
    body = source + run.OPTS + f".temp {temp}\n"
    channel = "i(v.xq2.vch)" if model == "fitted" else "i(v.xq2.x1.v_ichannel)"
    vectors = ["v(src)", "v(rect)", "v(uin)", "v(chg)", "i(Vih)", channel]
    data = traces(cutoff_board(model, tvs, FITTED), params, body, vectors, start + CUTOFF_END, CUTOFF_STEP,
                  ps=model == "vendor")
    keep = data["time"] >= start
    data = {k: v[keep] for k, v in data.items()}
    t = data["time"]
    vds = -data["v(src)"]
    ich = np.abs(data[channel])
    out = dict(question="a_mains_cutoff", model=model, tvs=tvs, mode=mode, phase_deg=phase, temp_c=temp,
               r28_ohm=params["rs"])
    for case_c in sorted({25, max(temp, 25)}):
        out |= {f"{k}_case{case_c}": v for k, v in q2_stress(t, vds, ich, case_c).items()}
    out |= dict(i_port_peak_a=float(np.abs(data["i(vih)"]).max()), v_rect_peak_v=float(data["v(rect)"].max()),
                v_u1_peak_v=float(np.abs(data["v(uin)"] - data["v(chg)"]).max()), u1_limit_v=LT3092_ABS_V)
    return out


def bias_case(rstr, temp, leak):
    extra = LEAKAGE[leak]
    params = run.BASE | dict(vst0=BIAS_STORE_V, vcb0=9, rstr=rstr) | extra
    edge = BIAS_SETTLE
    body = (run.bus(BIAS_BUS_V, "100n") + f"Vdrv drv 0 PWL(0 0 {edge} 0 {edge + 1e-7} 5)\n" + run.OPTS + f".temp {temp}\n")
    data = traces(FITTED, params, body, ["v(hvg)", "v(src)", "v(vbus)", "v(store)", "i(Vih)"], edge + BIAS_TX, 2e-6)
    t = data["time"]
    k = np.searchsorted(t, edge + BIAS_TX * 0.9)
    k0 = np.searchsorted(t, edge * 0.99)
    vgs = data["v(hvg)"] - data["v(src)"]
    current = abs(data["i(vih)"][k])
    return dict(question="b_gate_bias", model="fitted", rstr=rstr, temp_c=temp, leakage=leak,
                vgs_idle_v=float(vgs[k0]), vgs_tx_v=float(vgs[k]), i_q2_tx_a=current,
                rds_tx_ohm=float(-data["v(src)"][k] / current), bus_low_v=float(data["v(vbus)"][k]),
                bus_low_limit_v=BUS_LOW_MAX_V, v_store_v=float(data["v(store)"][k]))


def collapse_threshold(rstr):
    lo, hi = ICB_BRACKET
    for _ in range(ICB_STEPS):
        mid = math.sqrt(lo * hi)
        LEAKAGE["bisect"] = dict(icb=f"{mid:.4g}")
        if bias_case(rstr, 85, "bisect")["bus_low_v"] <= BUS_LOW_MAX_V:
            lo = mid
        else:
            hi = mid
    del LEAKAGE["bisect"]
    return dict(question="b_gate_bias", model="fitted", rstr=rstr, temp_c=85, leakage="icb_threshold",
                icb_25c_pass_a=lo, icb_25c_fail_a=hi, icb_85c_pass_a=lo * 2 ** 6, icb_85c_fail_a=hi * 2 ** 6)


def overvoltage_case(part, model, name, vz, temp, leak):
    board = FITTED if model == "z24" else swap(FITTED, "Dzd hz hy z24", "Dzd hz hy z27")
    params = run.BASE | {"vst0": 14, name: vz} | LEAKAGE[leak]
    body = f"Vb s pb {OV_BUS_V}\nRsb s pa 5\nVdrv drv 0 0\n" + run.OPTS + f".temp {temp}\n"
    data = traces(board, params, body, ["v(hvg)", "v(src)", "i(Vic4)"], OV_SETTLE, 20e-6)
    late = data["time"] > OV_SETTLE / 2
    vgs = (data["v(hvg)"] - data["v(src)"])[late]
    return dict(question="c_overvoltage", model="fitted", part=part, vz_5ma_v=vz, temp_c=temp, leakage=leak,
                vgs_min_v=float(vgs.min()), i_q4_max_a=float(np.abs(data["i(vic4)"][late]).max()),
                false_trip=bool(vgs.min() < GATE_TRIP_V))


def store_dip():
    rows = []
    for tag, scale in (("nominal", 1.0), ("C2_minus_20", STORE_LOW)):
        c = STORE_C * scale + CERAMIC_STORE
        dip = SOFTSTART_C / c
        low = RUN_RISE_MIN - dip
        rows.append(dict(question="d_store_dip", model="calculation", case=tag, store_c_f=c, dip_v=dip,
                         store_after_dip_v=low, run_fall_vdrv_held_v=VDRV_FALL, run_fall_tracking_max_v=RUN_FALL_MAX,
                         margin_vdrv_held_v=low - VDRV_FALL, margin_tracking_v=low - RUN_FALL_MAX))
    return rows


def surge_waveform(volts, ohms, params, q1_inert):
    board = fs.diode_sensors(FITTED)
    if q1_inert:
        board = fs.disable_q1(board)
    body = run.surge(volts, ohms) + run.OPTS + ".temp 25\n"
    vectors = ["v(src)", "v(rect)", "v(uin)", "v(chg)", "i(Vif)", "i(Vimov)", "i(Vit)", "i(v.xq2.vch)", "v(daf)", "v(pb)",
               "v(n)", "v(store)", "v(mvx)", "i(Vb1)", "i(Vb2)", "i(Vb3)", "i(Vb4)"]
    return traces(board, params, body, vectors, SURGE_END, SURGE_STEP)


def surge_case(volts, ohms, tag, kw, q1_inert=False):
    params = run.BASE | kw
    data = surge_waveform(volts, ohms, params, q1_inert)
    t = data["time"]
    p_f1 = data["i(vif)"] ** 2 * params["rf"]
    e_f1 = float(np.trapezoid(p_f1, t))
    w_f1 = e_f1 / p_f1.max()
    p_tvs = np.abs(data["v(rect)"] * data["i(vit)"])
    e_tvs = float(np.trapezoid(p_tvs, t))
    w_tvs = e_tvs / max(p_tvs.max(), 1e-12)
    e_mov = float(np.trapezoid(np.abs((data["v(mvx)"] - data["v(pb)"]) * data["i(vimov)"]), t))
    q2 = q2_stress(t, -data["v(src)"], np.abs(branch(data, "xq2.vch")), 25)
    leg = np.maximum(np.abs(data["v(daf)"] - data["v(n)"]), np.abs(data["v(pb)"] - data["v(n)"]))
    bridge_peak = max(float(data[f"i(vb{leg})"].max()) for leg in range(1, 5))
    return dict(question="g_surge", model="fitted", surge=f"{volts}V_{ohms}ohm", state=tag,
                q1="inert" if q1_inert else "fitted",
                f1_p_peak_w=float(p_f1.max()), f1_width_s=w_f1, f1_rating_w=pulse_rating(NFR25H_PULSE, w_f1),
                f1_energy_j=e_f1, mov_i_peak_a=float(np.abs(data["i(vimov)"]).max()), mov_energy_j=e_mov,
                mov_i_rating_a=MOV_8_20_A, mov_energy_rating_j=MOV_ENERGY_J,
                br1_i_peak_a=bridge_peak, br1_ifsm_a=ABS10_IFSM,
                d1_p_peak_w=float(p_tvs.max()), d1_width_s=w_tvs,
                d1_rating_w=SMAJ_PPP_1US * (max(w_tvs, 1e-6) / 1e-6) ** SMAJ_PPP_SLOPE,
                q2_vds_peak_v=q2["vds_peak_v"], q2_energy_j=q2["energy_j"], q2_tj_rise_k=q2["tj_rise_k"],
                q2_soa_ratio=q2["soa_ratio"], u1_peak_v=float(np.abs(data["v(uin)"] - data["v(chg)"]).max()),
                rleg_v_peak=float(leg.max()), store_peak_v=float(data["v(store)"].max()))


def guarded(study, *args):
    try:
        return study(*args)
    except RuntimeError as error:
        raise RuntimeError(f"aborted {study.__name__}{args}") from error


def cutoff_cases():
    models = ("fitted", "vendor") if vendor.available("ipd95r1k2p7") else ("fitted",)
    for model in models:
        for mode, phase in CUTOFF_STATES:
            for temp in TEMPS:
                yield model, temp, mode, phase
    for mode, phase in CUTOFF_STATES:
        yield "fitted", 85, mode, phase, "SMAJ24CA"


def surge_cases():
    for volts, ohms in SURGE_CASES:
        for tag, kw in (("empty", dict(vst0=0)), ("worst", WORST)):
            yield volts, ohms, tag, kw
            for sign in (-1, 1):
                yield sign * volts, ohms, tag, kw, True


def parallel_studies(study, cases, jobs):
    with ThreadPoolExecutor(jobs) as executor:
        yield from executor.map(lambda case: guarded(study, *case), cases)


def studies(selected, jobs=1):
    if "a" in selected:
        yield from parallel_studies(cutoff_case, cutoff_cases(), jobs)
    if "b" in selected:
        for rstr in ("660k",):
            for leak in LEAKAGE:
                yield guarded(bias_case, rstr, 85, leak)
            yield guarded(bias_case, rstr, -20, "typical")
            yield guarded(collapse_threshold, rstr)
    if "c" in selected:
        for part, model, name, values in ZENERS:
            for vz in values:
                for temp in TEMPS:
                    for leak in ("typical", "bjt_limit"):
                        yield guarded(overvoltage_case, part, model, name, vz, temp, leak)
    if "d" in selected:
        yield from store_dip()
    if "g" in selected:
        yield from parallel_studies(surge_case, surge_cases(), jobs)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("questions", nargs="*", default=["a", "b", "c", "d", "g"])
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    if args.jobs < 1 or set(args.questions) - set("abcdg"):
        parser.error("expected a positive job count and study IDs a, b, c, d, g")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("question", "model", "case", "quantity", "value"))
    for row in studies(set(args.questions), args.jobs):
        keys = ("question", "model")
        label = "/".join(f"{k}={row[k]}" for k in row if k not in keys and not isinstance(row[k], float))
        for k, v in row.items():
            if isinstance(v, float):
                writer.writerow((row["question"], row["model"], label, k, "%.6g" % v))
        sys.stdout.flush()


if __name__ == "__main__":
    main()
