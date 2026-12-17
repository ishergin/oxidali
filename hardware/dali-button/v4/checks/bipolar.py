"""Exploratory low-side BJT and Darlington alternatives in the same test fixture."""

import csv
import re
import sys
from tempfile import TemporaryDirectory

from tx import deck, spice


def build(darlington, rb, gain, supply):
    text = deck(dict(drive=supply, rg=rb, ext="0"))
    head = text.split(".model FET")[0]
    stimulus = text[text.index("Vio source") : text.index("* Independent")]
    dev = """Qout rect b 0 np
.model np npn(is=3e-14 bf=GAIN vaf=70 rb=4 re=.13 rc=.35 tf=.8n tr=100n cje=24p cjc=7p)
"""
    if darlington:
        dev += """Qin rect g b np
Rb2 b 0 5k
"""
    else:
        dev += "Rlink g b .01\n"
    return (
        head
        + dev.replace("GAIN", str(gain))
        + stimulus
        + """.options method=gear
.tran .1u 600u
.meas tran low find v(bus) at=430u
.meas tran input find i(Vio) at=430u
.meas tran drop find v(rect) at=430u
.meas tran back find v(bus) at=580u
.meas tran dly when v(rx)=0.7133 rise=1
.end
"""
    )


def trial(darlington, rb, gain, supply):
    with TemporaryDirectory() as work:
        sim = build(darlington, rb, gain, supply)
        log = spice(re.sub(r"^.meas tran dly.*$", "", sim, flags=re.M), work)
        if float(re.search(r"^low\s+=\s+([-+.0-9eE]+)", log, re.M)[1]) < 4.5:
            log = spice(sim, work)
    m = dict(re.findall(r"^(\w+)\s+=\s+([-+.0-9eE]+)", log, re.M))
    low, current, drop, back = [float(m[k]) for k in ("low", "input", "drop", "back")]
    release = round(float(m["dly"]) * 1e6 - 446.04, 2) if "dly" in m else ""
    return [low, round(-current * 1000, 3), drop, back, release, low < 4.5]


def run():
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        "configuration drive_V series_ohm beta_each low_V pin_mA drop_V high_V rx_release_us low_below_4V5".split()
    )
    for pair in (False, True):
        for supply in (3.3, 2.7):
            for beta in (40, 100, 250):
                for rb in (1800, 4700) if pair else (1000, 330, 100):
                    out.writerow(
                        [
                            "pair" if pair else "single",
                            supply,
                            rb,
                            beta,
                            *trial(pair, rb, beta, supply),
                        ]
                    )


if __name__ == "__main__":
    run()
