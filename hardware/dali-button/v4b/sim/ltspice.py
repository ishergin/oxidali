import argparse
import csv
from itertools import product
import os
from pathlib import Path
import re
import subprocess
import sys

import numpy as np

HERE = Path(__file__).resolve().parent
OUT = HERE / "out" / "ltspice"
WINE = os.environ.get("LTSPICE_WINE", "/Applications/LTspice.app/Contents/SharedSupport/ltspice/LTspice/wine")
BOTTLE = os.environ.get("LTSPICE_BOTTLE", "ltspice")
EXE = r"C:\Program Files\ADI\LTspice\LTspice.exe"
TIMEOUT_S = 900
R1 = 24.9e3
R2 = 120
CHG_V = 10
STORE_V = 13
BUS_V = 16
STEP_V = 22.5
SUSTAIN_RATIO = 0.5
SUSTAIN_FLOOR_V = 0.1
REFERENCE_FACTOR = 10
SOURCE_R = (0.5, 1, 2, 3)
LINE_L = ("1u", "2.2u", "4.7u", "10u", "22u")
INPUT_C = ("1n", "2.2n", "2.5n", "2.75n", "3n", "4.7n", "10n", "100n")
DAMPERS = (("none", "1g", "1p"), ("rc_100r_100n", "100", "100n"), ("rc_330r_100n", "330", "100n"), ("rc_1k_10n", "1k", "10n"))
CABLE_M = (10, 50, 100)
CABLE_L_PER_M = "0.7u"
CABLE_C_PER_M = "60p"
CABLE_R_PER_M = 0.024
WINDOWS = (("w1", "320u", "420u"), ("w2", "700u", "800u"), ("w3", "1100u", "1200u"))
FRACTIONS = (0.5, 0.9, 0.99, 0.999)
DIODE = ".model pmeg D(Is=5.06e-7 N=1.052 Rs=0.0965 Cjo=129p Vj=0.34 M=0.461 Eg=0.598 Xti=5)\n"
PART = "XU1 0 set out 0 rect LT3092\nR1 set chg {r1}\nR2 out chg {r2}\n".format(r1=R1, r2=R2)
IDEAL = "Iideal rect chg {i}\n".format(i=10e-6 * (1 + R1 / R2))


def winpath(path):
    return "Z:" + str(path).replace("/", "\\")


def simulate(name, deck, ascii_raw=False):
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{name}.net"
    path.write_text(deck)
    for stale in (path.with_suffix(".log"), path.with_suffix(".raw")):
        stale.unlink(missing_ok=True)
    flags = ["-ascii"] if ascii_raw else []
    subprocess.run([WINE, f"--bottle={BOTTLE}", "--wait-children", EXE, *flags, "-b", winpath(path)],
                   capture_output=True, timeout=TIMEOUT_S)
    log = path.with_suffix(".log")
    if not log.exists():
        raise RuntimeError(f"LTspice wrote no log for {name}")
    text = log.read_text(errors="replace")
    if "LT3092.sub" not in text:
        raise RuntimeError(f"{name}: the LT3092 library was not loaded\n{text[-800:]}")
    return text, path.with_suffix(".raw")


def ascii_raw(path):
    lines = path.read_text(errors="replace").splitlines()
    start = lines.index("Variables:") + 1
    stop = lines.index("Values:")
    names = [line.split()[1] for line in lines[start:stop]]
    tokens = " ".join(lines[stop + 1:]).split()
    width = len(names) + 1
    rows = [[float(x.split(",")[0]) for x in tokens[k + 1:k + width]] for k in range(0, len(tokens), width)]
    return names, np.array(rows)


def measured(log, name):
    lines = log.splitlines()
    at = lines.index(f"Measurement: {name}") + 2
    values = []
    while at < len(lines) and re.match(r"\s+\d+\t", lines[at]):
        values.append(float(lines[at].split("\t")[1]))
        at += 1
    return values


def dropout():
    deck = f"""* LT3092 two-terminal headroom sweep
{PART}Vchg chg 0 {CHG_V}
Vin rect 0 {CHG_V}
.dc Vin {CHG_V - 25} {CHG_V + 3} 5m
.save I(Vchg)
.lib LT3092.sub
.end
"""
    _, raw = simulate("lt3092_dropout", deck, ascii_raw=True)
    names, data = ascii_raw(raw)
    headroom = data[:, 0] - CHG_V
    current = data[:, names.index("I(Vchg)")]
    full = current[-1]
    rows = [dict(study="dropout", quantity=f"headroom_at_{f:g}_of_full_v", value=headroom[np.argmax(current >= f * full)])
            for f in FRACTIONS]
    rows.append(dict(study="dropout", quantity="full_current_a", value=full))
    for v in (-25, -10, -1, 0.5, 1.0, 1.2, 1.3, 1.4, 1.5):
        rows.append(dict(study="dropout", quantity=f"current_at_{v:g}v_a", value=float(np.interp(v, headroom, current))))
    return rows


def network(load):
    return f"""Vs src 0 PWL(0 {BUS_V} 300u {BUS_V} 300.5u {STEP_V})
{load}D2 chg store pmeg
C2 store 0 100u Rser=0.17
Iload store 0 1m
{DIODE}.ic V(store)={STORE_V}
"""


def window_measures():
    return "".join(f".meas tran {k} PP V(rect) from={a} to={b}\n" for k, a, b in WINDOWS)


def grid(load, tag, damper):
    _, rd, cd = damper
    deck = f"""* LT3092 input network {tag} {damper[0]}
Rs src l1 {{rs}}
Ls l1 rect {{lin}}
Cin rect 0 {{cin}}
Rdamp rect damp {rd}
Cdamp damp chg {cd}
{network(load)}.step param rs list {" ".join(map(str, SOURCE_R))}
.step param lin list {" ".join(LINE_L)}
.step param cin list {" ".join(INPUT_C)}
{window_measures()}.tran 0 1200u 0 20n
.save V(rect)
.lib LT3092.sub
.end
"""
    log, _ = simulate(f"lt3092_{tag}_{damper[0]}", deck)
    values = {k: measured(log, k) for k, _, _ in WINDOWS}
    out = []
    for n, (cin, lin, rs) in enumerate(product(INPUT_C, LINE_L, SOURCE_R)):
        out.append(dict(rs=rs, lin=lin, cin=cin, damper=damper[0], **{k: v[n] for k, v in values.items()}))
    return out


def stability():
    rows = []
    for damper in DAMPERS:
        part = grid(PART, "part", damper)
        ideal = grid(IDEAL, "ideal", damper)
        for a, b in zip(part, ideal):
            rows.append(dict(study="stability", rs_ohm=a["rs"], line_h=a["lin"], input_f=a["cin"], damper=a["damper"],
                             pp_320_420us_v=a["w1"], pp_700_800us_v=a["w2"], pp_1100_1200us_v=a["w3"],
                             ideal_pp_1100_1200us_v=b["w3"], verdict=verdict(a["w2"], a["w3"], b["w3"])))
    return rows


def cable(metres, load):
    seg = "".join(f"Rc{k} n{k} m{k} {CABLE_R_PER_M}\nLc{k} m{k} n{k + 1} {CABLE_L_PER_M}\nCc{k} n{k + 1} 0 {CABLE_C_PER_M}\n"
                  for k in range(metres))
    return f"""* LT3092 behind {metres} m of cable
Rs src n0 2
{seg}Lend n{metres} rect 100n
Cin rect 0 2.75n
{network(load)}{window_measures()}.tran 0 1200u 0 20n
.save V(rect)
.lib LT3092.sub
.end
"""


def single(log, name):
    return float(re.search(rf"^{name}: PP\(v\(rect\)\)=([-0-9.e+]+)", log, re.I | re.M).group(1))


def verdict(early, late, ideal):
    return "sustained" if late > SUSTAIN_RATIO * early and late > SUSTAIN_FLOOR_V and late > REFERENCE_FACTOR * ideal else "decays"


def cables():
    rows = []
    for metres in CABLE_M:
        log, _ = simulate(f"lt3092_cable_{metres}m", cable(metres, PART))
        ref, _ = simulate(f"lt3092_cable_{metres}m_ideal", cable(metres, IDEAL))
        a = {k: single(log, k) for k, _, _ in WINDOWS}
        ideal = single(ref, "w3")
        rows.append(dict(study="cable", rs_ohm=2, line_h=f"{metres}m", input_f="2.75n", damper="none",
                         pp_320_420us_v=a["w1"], pp_700_800us_v=a["w2"], pp_1100_1200us_v=a["w3"],
                         ideal_pp_1100_1200us_v=ideal, verdict=verdict(a["w2"], a["w3"], ideal)))
    return rows


def main():
    cli = argparse.ArgumentParser(description="LT3092 checks with the vendor model in LTspice")
    cli.add_argument("study", nargs="*", default=["dropout", "stability", "cable"])
    args = cli.parse_args()
    rows = []
    if "dropout" in args.study:
        rows += dropout()
    if "stability" in args.study:
        rows += stability()
    if "cable" in args.study:
        rows += cables()
    fields = []
    for row in rows:
        fields += [k for k in row if k not in fields]
    out = csv.DictWriter(sys.stdout, fieldnames=fields, lineterminator="\n")
    out.writeheader()
    out.writerows(rows)


if __name__ == "__main__":
    main()
