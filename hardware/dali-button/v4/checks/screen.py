"""Engineering estimates for both power options. No component macromodels."""

import csv
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def simulate(variant, load, step, efficiency):
    template = Path(__file__).with_name("power.cir").read_text()
    params = dict(
        buck=int(variant == "BUCK"),
        iload=f"{load}u",
        eff=efficiency,
        cout="67u" if variant == "BUCK" else "20u",
    )
    for k, v in params.items():
        template, count = re.subn(rf"\b{k}=[^\s]+", f"{k}={v}", template)
        assert count == 1
    with tempfile.TemporaryDirectory() as work:
        deck = Path(work) / "test.cir"
        deck.write_text(template.replace(".tran 10u", f".tran {step}u"))
        run = subprocess.run(
            ["ngspice", "-n", "-b", str(deck)],
            cwd=work,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=30,
            check=True,
        )
    hits = dict(re.findall(r"^(\w+)\s+=\s+([-+.0-9eE]+)", run.stdout, re.M))
    if re.search("failed|error|aborted", run.stdout, re.I):
        raise RuntimeError(run.stdout[-1600:])
    return [
        float(hits[k])
        for k in ("tstart", "vburst", "vgap", "outmin", "runmin", "endvolt")
    ]


out = csv.writer(sys.stdout, lineterminator="\n")
out.writerow(
    "rail load_uA assumed_eff step_us first_3V_s burst_min_V gap_min_V rail_min_V run_min rail_end_V".split()
)
for rail, eta in [("LDO", 1), ("BUCK", 0.72), ("BUCK", 0.60)]:
    for current in (900, 1420, 1820, 2600, 4000):
        a = simulate(rail, current, 10, eta)
        b = simulate(rail, current, 5, eta)
        assert (a[4] > 0.5) == (b[4] > 0.5), (rail, current, a, b)
        out.writerow([rail, current, eta, 5, *b])
