"""Independent receiver and unpowered gate screens for the DB4A review."""

import csv
import re
import sys
import tempfile
from tx import deck, spice


def run(hi, old, active):
    p = dict(hi=hi, cgs="4740p", cgd="130p", ext="242p", rg=3030)
    text = deck(p)
    text = re.sub(
        r"Bfeed .*", f"Vbus bus 0 PULSE({hi} 3 30u 5u 5u 411.67u 833.33u)", text
    )
    text = re.sub(r"Bcharger .*", "Bcharger rect 0 I=0", text)
    text = re.sub(r"Vio .*", "Vio source 0 0", text)
    if old:
        text = text.replace("rx 33k", "rx 330k").replace("rx 0 3.9k", "rx 0 39k")
    if not active:
        text = text.replace("Rlow gf 0 {rout+rg}", "Rlow gf 0 1e12")
        text = text.replace("Rdrive source g {rout+rg}", "Rdrive source g 1e12")
    text = (
        text.split(".meas tran low")[0]
        + """.meas tran tbus trig v(bus) val=8 fall=1 targ v(bus) val=8 rise=1
.meas tran trx trig v(rx) val=.7133 fall=1 targ v(rx) val=.7133 rise=1
.meas tran kick max v(gf) from=10u to=20u
.end
"""
    )
    with tempfile.TemporaryDirectory() as work:
        log = spice(text, work)
    m = {k: float(v) for k, v in re.findall(r"^(\w+)\s+=\s+([-+.0-9eE]+)", log, re.M)}
    return [
        hi,
        "330k/39k" if old else "33k/3k9",
        "on" if active else "HiZ",
        round(m["tbus"] * 1e6, 3),
        round(m["trx"] * 1e6, 3),
        round((m["trx"] - m["tbus"]) * 1e6, 3),
        m["kick"],
        m["kick"] < 1.5,
    ]


if __name__ == "__main__":
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        "bus_V divider driver bus_low_us rx_low_us stretch_us imposed_gate_V below_1V5".split()
    )
    for hi in (10, 16, 20.5, 22.5):
        for old, active in ((True, True), (False, True), (False, False)):
            out.writerow(run(hi, old, active))
