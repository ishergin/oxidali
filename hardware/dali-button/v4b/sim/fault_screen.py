import csv
import math
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

import run
from cross_review import power_params
from netlist import RELTOL_STEPS, resub, swap, tolerance_variants

HERE = Path(__file__).resolve().parent
PEAK_MAINS = 230 * 1.10 * math.sqrt(2)
LINE_HZ = 50
CONNECT_TIME = 200e-9
FUSE_I2T = (0.24, 0.62)
LIMITS = {"u1_violation_s": ("v(rect,chg)", 40),
          "q1_gate_violation_s": ("v(g)", 20),
          "i_tvs_limit_s": ("abs(i(Vit))", 8.8)}
BRIDGE_SENSE = """Dbr1 daf sb1 brd
Vb1 sb1 rect 0
Dbr2 pb sb2 brd
Vb2 sb2 rect 0
Dbr3 brm sb3 brd
Vb3 sb3 daf 0
Dbr4 brm sb4 brd
Vb4 sb4 pb 0
"""
Q2_SHORT = "Rfail qd src 0.02\n"
I2T = "Bener 0 i2t I=i(Vif)*i(Vif)\nCener i2t 0 1 ic=0\n"
VBR = ("v(rect,daf)", "v(rect,pb)", "v(daf,brm)", "v(pb,brm)")
RESULT = re.compile(r"^([a-z][a-z_0-9]+)\s*=\s*([-+0-9.eE]+)", re.MULTILINE)
RESTORE_AT = 1.015
RESTORE_END = 1.700
TX_AFTER_RESTORE = 0.5
CHARGE_CURRENT = run.BASE["iset"]


def diode_sensors(board):
    lines = [line for line in board.splitlines() if not line.startswith("Dbr")]
    return "\n".join(lines) + "\n" + BRIDGE_SENSE + I2T


def drive_mains(phase, resist, polarity):
    return (f"Venv env 0 PWL(0 0 {CONNECT_TIME} 1)\n"
            f"Bm s pb V=v(env)*{PEAK_MAINS*polarity}*sin({2*math.pi*LINE_HZ}*time+{phase})\n"
            f"Rsm s pa {resist}\nVdrv drv 0 0\n")


def disable_q1(board):
    return swap(board, "w={q1w}", "w=1p")


def switched_return(board, opening):
    if opening is None:
        return board
    return swap(board, "Vih 0 qd 0", f"""Vih 0 qs 0
Vopen cut 0 PWL(0 1 {opening} 1 {opening + 5e-9} 0)
Sopen qs qd cut 0 breaker
.model breaker sw(ron=0.05 roff=100meg vt=0.5 vh=0.1)
Cbreak qs qd 25p
""")


def fault_path(board, state, tvs):
    if state.startswith("short"):
        board = swap(board, "Xq2 qd hvg src ipd95r1k2p7 vth={vthh} ron={rdr} w={isat/9.6} ilk={q2ilk} cs={q2cs} igs={q2igs} vgi0={vcb0} gd={q2gd}\n", Q2_SHORT)
    if tvs == "smcj24_gatez":
        board = swap(swap(board, "bv={bvt-0.592} ibv=1m", "bv={29.5-0.592} ibv=1m"), "rs={rtvs}", "rs=0.243")
        board += ".model zgate d(bv=12 ibv=1m rs=2 is=1e-14 cjo=100p)\nDgate 0 g zgate\n"
    return board


def peak(name, expression):
    return f".meas tran {name} max par('{expression}')\n"


def energy(name, expression, end):
    return f".meas tran {name} integ par('{expression}') from=0 to={end}\n"


def screen_measurements(end):
    peaks = {
        "i_in_pk": "abs(i(Vif))", "i_q2_pk": "abs(i(Vih))",
        "vds_q2_pk": "abs(v(qd,src))", "vgs_q2_pk": "abs(v(hvg,src))",
        "p_q2_pk": "max(0,v(qd,src)*i(Vih))", "i_q1_pk": "abs(i(Viq))",
        "vgs_q1_pk": "abs(v(g))", "v_rect_pk": "v(rect)", "v_u1_proxy_pk": "v(rect,chg)",
        "i_tvs_pk": "abs(i(Vit))", "p_tvs_pk": "abs(v(rect)*i(Vit))",
        "v_mov_pk": "abs(v(vmv))", "v_f1_pk": "abs(v(pl,pf))",
        "p_r28_pk": "v(src,brm)*v(src,brm)/{rs}",
        "v_rstart_piece_pk": "abs(v(rect,hx))/3",
        "v_rdetect_piece_pk": "abs(v(rect,hy))/3",
        "v_rreceive_a_piece_pk": "abs(v(daf,n))/3",
        "v_rreceive_b_piece_pk": "abs(v(pb,n))/3",
    }
    terms = {"e_tvs": "abs(v(rect)*i(Vit))", "e_mov": "abs(v(vmv)*i(Vimov))",
             "e_f1": "i(Vif)*i(Vif)*{rf}", "e_q2": "max(0,v(qd,src)*i(Vih))"}
    text = run.OPTS + "".join(peak(k, v) for k, v in peaks.items())
    for n, reverse in enumerate(VBR, 1):
        text += peak(f"bridge_{n}_v_rev", reverse) + peak(f"bridge_{n}_i_fwd", f"i(Vb{n})")
    text += "".join(energy(k, v, end) for k, v in terms.items())
    for n, marker in enumerate(FUSE_I2T, 1):
        text += f".meas tran fuse_{n}_melt_marker_s when v(i2t)={marker} rise=1\n"
    for name, (expr, limit) in LIMITS.items():
        text += f".meas tran {name} when par('{expr}')={limit} rise=1\n"
    return text + f".meas tran in_i2t find v(i2t) at={end}\n"


def restore_model(board, powered):
    model = (HERE / "cross_review_power.inc").read_text()
    board = resub(r"^Bload .*", model, board)
    board = swap(board, "120u ic={vst0}", "{cstore} ic={vst0}")
    if powered:
        board = swap(board, "Cvdrive vdrive 0 {c_drive}", "Cvdrive vdrive 0 {c_drive} ic=4.9")
        board = swap(board, "Crail rail 0 {crail}", "Crail rail 0 {crail} ic={vout}")
        board = swap(board, "Cdelay delay 0 {tdelay*250n}", "Cdelay delay 0 {tdelay*250n} ic=1.01")
        board = swap(board, "Cuv uvok 0 18n", "Cuv uvok 0 18n ic=1")
        board = swap(board, "Cslope ss 0 {tsoft}", "Cslope ss 0 {tsoft} ic=1")
    return board


def restore_measurements(reconnect, end):
    during_tx = reconnect + TX_AFTER_RESTORE + 0.0002
    after_tx = reconnect + TX_AFTER_RESTORE + 0.0007
    mains_end = reconnect - 0.025
    return f"""
.meas tran rail_at_disconnect find v(rail) at={reconnect-0.01}
.meas tran rail_at_end find v(rail) at={end}
.meas tran store_at_end find v(store) at={end}
.meas tran rail_restored_s when v(rail)=3.0 rise=1 td={reconnect}
.meas tran run_restored_s when v(run)=1.23 rise=1 td={reconnect}
.meas tran v_tx_low find v(vbus) at={during_tx}
.meas tran v_rx_echo find v(rxo) at={during_tx}
.meas tran v_tx_released find v(vbus) at={after_tx}
.meas tran v_rx_released find v(rxo) at={after_tx}
.meas tran p_rstart_mains_avg avg par('v(rect,hx)*v(rect,hx)/{{rstr}}/3') from=10m to={mains_end}
.meas tran p_rdet_mains_avg avg par('v(rect,hy)*v(rect,hy)/{{rdet}}/3') from=10m to={mains_end}
.meas tran p_rreceive_a_avg avg par('v(daf,n)*v(daf,n)/{{rleg}}/3') from=10m to={mains_end}
.meas tran p_rreceive_b_avg avg par('v(pb,n)*v(pb,n)/{{rleg}}/3') from=10m to={mains_end}
"""


def execute(folder, title, state, tvs, stimulus, end, step, changes=None, opening=None,
            powered=None, reconnect=RESTORE_AT):
    board = diode_sensors((HERE / "board.inc").read_text())
    board = fault_path(board, state, tvs)
    if state.endswith("_q1_inert"):
        board = disable_q1(board)
    board = switched_return(board, opening)
    values = run.BASE | {"iset": CHARGE_CURRENT} | (changes or {})
    restore = powered is not None
    if restore:
        board = restore_model(board, powered)
    params = ".param " + " ".join(f"{key}={val}" for key, val in values.items()) + "\n"
    body = stimulus + f".tran {step} {end} 0 {step} uic\n" + screen_measurements(end)
    if restore:
        body += restore_measurements(reconnect, end)
    path = folder / "screen.cir"
    for reltol, text in tolerance_variants(title + "\n" + params + board + body + ".end\n"):
        path.write_text(text)
        proc = subprocess.run(["ngspice", "-b", str(path)], text=True, capture_output=True, timeout=600)
        measured = dict(RESULT.findall(proc.stdout.lower()))
        if not (proc.returncode or "aborted" in proc.stdout + proc.stderr or "in_i2t" not in measured):
            if reltol != RELTOL_STEPS[0]:
                print(f"retried {title} reltol={reltol}", file=sys.stderr)
            return measured
    raise RuntimeError(title + "\n" + proc.stderr[-3000:] + "\n" + proc.stdout[-3000:])


def mains_cases():
    for ohms in (0.5, 5, 50):
        for angle in ("crest", "zero"):
            phase = math.pi / 2 if angle == "crest" else 0
            for state in ("intact_q1_inert", "short"):
                title = f"mains_{angle}_{ohms:g}ohm_{state}"
                kwargs = dict(changes={"bvt": 34.4, "vst0": 0, "vcb0": 0})
                yield (title, state, "fitted", drive_mains(phase, ohms, 1), "12m", "1u", kwargs)
    for tvs in ("fitted", "smcj24_gatez"):
        for ohms in (0.5, 5, 50):
            state = "short_q1_inert"
            name = f"mains_crest_{ohms:g}ohm_{state}_{tvs}"
            yield (name, state, tvs, drive_mains(math.pi / 2, ohms, -1), "1m", "20n",
                   dict(changes={"bvt": 34.4, "vst0": 0, "vcb0": 0}))


def independent_cases():
    at_threshold = CONNECT_TIME * (28 / PEAK_MAINS)
    for delay in (0.05e-6, 0.2e-6, 1e-6):
        for tvs in ("fitted", "smcj24_gatez"):
            state = "short"
            name = f"mains_crest_0.5ohm_cutoff_{delay*1e6:g}us_{tvs}"
            yield (name, state, tvs, drive_mains(math.pi / 2, 0.5, 1), "50u", "10n",
                   dict(opening=at_threshold + delay, changes={"bvt": 34.4, "vst0": 0, "vcb0": 0}))


def surge_cases():
    for volts, ohms in ((1000, 2), (2000, 42), (4000, 42)):
        for sign in (-1, 1):
            for state in ("intact_q1_inert", "short"):
                title = f"surge_{sign*volts:+d}V_{ohms}ohm_{state}"
                kwargs = dict(changes={"vst0": 0, "vmov": 473,
                                       "bvt": 34.4, "isat": 14, "vthh": 2.5})
                yield (title, state, "fitted", run.surge(sign * volts, ohms), "400u", "20n", kwargs)


def restore_stim(sign, volts, prepowered, rms, reconnect):
    pre = int(prepowered)
    disconnect = reconnect - 0.01
    tx = reconnect + TX_AFTER_RESTORE
    return f"""Vmain main 0 PWL(0 0 5m 0 5.0002m 1 {disconnect} 1 {disconnect+2e-7} 0)
Vdali dali 0 PWL(0 0 150u {pre} 5m {pre} 5.000001m 0 {reconnect} 0 {reconnect+1e-4} 1)
Vtap busset 0 PWL(0 16 10m 16 {reconnect} {volts})
Bmis pb pa I=v(main)*({sign*rms*math.sqrt(2)}*cos({2*math.pi*LINE_HZ}*(time-5m))-v(pa,pb))/0.5
Bbus pb pa I=v(dali)*min(0.25,max(0,(v(busset)-v(pa,pb))/2))
Cterm pa pb 100n ic=0
Vcommand cmd 0 PWL(0 0 {tx} 0 {tx+2e-8} 1 {tx+run.HALF} 1 {tx+run.HALF+2e-8} 0)
Vload load 0 1m
"""


def recovery_case(profile, prepowered, volts, sign, rms, extra_seconds):
    initial = "powered" if prepowered else "cold"
    title = f"restore_{profile}_{initial}_{rms}vac_{volts}v_{sign:+d}_{1+extra_seconds}s"
    params = power_params(profile) | {"iset": CHARGE_CURRENT, "bvt": 34.4, "vst0": 13 if prepowered else 0,
                                      "vcb0": 9 if prepowered else 0}
    reconnect = RESTORE_AT + extra_seconds
    kwargs = dict(changes=params, powered=prepowered, reconnect=reconnect)
    return (title, "intact", "fitted", restore_stim(sign, volts, prepowered, rms, reconnect),
            str(RESTORE_END + extra_seconds), "5u" if not extra_seconds else "12u", kwargs)


def restore_cases():
    for profile in ("fixed_2m", "adj_2m"):
        for prepowered in (False, True):
            for volts, sign, rms in ((10, 1, 253), (16, -1, 230)):
                yield recovery_case(profile, prepowered, volts, sign, rms, 0)
        yield recovery_case(profile, True, 10, 1, 253, 4)


def main():
    cases = list(mains_cases()) + list(independent_cases()) + list(surge_cases()) + list(restore_cases())
    filters = sys.argv[1:]
    with TemporaryDirectory(prefix="db4b-fault-") as tmp:
        rows = []
        for title, state, tvs, stimulus, end, step, kwargs in cases:
            if filters and not any(key in title for key in filters):
                continue
            row = execute(Path(tmp), title, state, tvs, stimulus, end, step, **kwargs)
            rows.append({"case": title, **row})
        if not rows:
            raise SystemExit("No matching cases")
        columns = ["case"] + sorted(set().union(*rows) - {"case"})
        out = csv.DictWriter(sys.stdout, fieldnames=columns, lineterminator="\n")
        out.writeheader()
        out.writerows(rows)


if __name__ == "__main__":
    main()
