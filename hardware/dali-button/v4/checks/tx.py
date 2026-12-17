"""Run ngspice turn-on, release and foreign-edge screening cases."""

import csv
import re
import subprocess
import sys
import tempfile
from pathlib import Path

TEMPLATE = Path(__file__).with_name("tx.cir").read_text()
METRICS = "low gate vds kick rxfall rxrise tdown tup top".split()


def deck(params):
    text = TEMPLATE
    for key, value in params.items():
        text, count = re.subn(rf"\b{key}=[^\s]+", f"{key}={value}", text)
        assert count == 1, key
    return text


def spice(circuit, work):
    path = Path(work) / "run.cir"
    path.write_text(circuit)
    run = subprocess.run(
        ["ngspice", "-n", "-b", str(path)],
        cwd=work,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=60,
    )
    if run.returncode or re.search(r"aborted|failed!|error:", run.stdout, re.I):
        raise RuntimeError(run.stdout[-1500:])
    return run.stdout


def test(params):
    with tempfile.TemporaryDirectory() as work:
        log = spice(deck(params), work)
    m = dict(re.findall(r"^(\w+)\s+=\s+([-+.0-9eE]+)", log, re.M))
    assert all(k in m for k in METRICS), log[-1200:]
    low, gate, vds, kick, fall, rise, down, up, top = (float(m[k]) for k in METRICS)
    return [
        low,
        gate,
        vds,
        kick,
        round(fall * 1e6 - 30, 3),
        round(rise * 1e6 - 446.04, 3),
        round(down * 1e6, 3),
        round(up * 1e6, 3),
        top,
    ]


# Cgd constants are sensitivity cases. For SPN use Crss and Qgd/15 V.
# For the Toshiba use deliberately bracketed capacitances, not fitted data.
def builds():
    for label, gate, miller, added, series in (
        ("DB4_noC33", 510, 220, 0, 3000),
        ("DB4", 510, 220, 4700, 3000),
        ("direct", 455, 100, 0, 5600),
        ("direct_noC14", 455, 0, 0, 1800),
        ("direct_Cgs", 455, 0, 6800, 1800),
        ("direct_Cgs10", 455, 0, 10000, 2700),
    ):
        base = label.startswith("DB4")
        params = dict(cgs=f"{gate + added}p", ext=f"{miller}p", rg=series)
        if not base:
            params.update(cds="35p", vgtest=2.5, ron=0.095)
        for v in [5, 4.6] if base else [3.3, 3, 2.7, 2.5]:
            extra = dict(vgtest=4, ron=0.069) if base and v < 5 else {}
            yield label, dict(params, drive=v, **extra), base


def sweep():
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(
        (
            "build drive_V bus_V limit_A line_nF cgd_pF vth_V low_V gate_V vds_V "
            "foreign_gate_V rx_fall_us rx_rise_us fall9.5to6.5_us rise6.5to9.5_us "
            "high_V gate_spec_met kick_below_min_threshold"
        ).split()
    )
    for label, params, base in builds():
        for hi, limit, cap in ((16, 0.25, 10), (12, 0.05, 40), (22.5, 0.25, 2)):
            for gd, vt in [(40, 2), (130, 2.5)] if base else [(45, 0.85), (133, 1.2)]:
                p = dict(
                    params, hi=hi, ilim=limit, cline=f"{cap}n", cgd=f"{gd}p", vth=vt
                )
                result = test(p)
                out.writerow(
                    [
                        label,
                        p["drive"],
                        hi,
                        limit,
                        cap,
                        gd,
                        vt,
                        *result,
                        result[1] >= (4.0 if base else 2.5),
                        result[3] < (1.5 if base else 0.5),
                    ]
                )


if __name__ == "__main__":
    sweep()
