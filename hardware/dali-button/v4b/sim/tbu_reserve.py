import subprocess
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

import mains
import pulse_review as pr
from tbu_study import Part, parse_result, timed_deck


def loaded(case):
    vac, cap = case
    p = Part("ak")
    t = mains.Trial("adj_120r", True, vac, 0, .1, 10 if vac==253 else 16,
                    residual=True, capacitance=cap, load=".60m")
    with TemporaryDirectory() as folder:
        path = Path(folder)/"reserve.cir"
        path.write_text(timed_deck(p,t))
        res = subprocess.run(["ngspice","-n","-b",path], capture_output=True,text=True,timeout=900)
    return dict(vac=vac, initial_v=24, **parse_result(p,t,res))


if __name__ == "__main__":
    pr.report(loaded, product([230,253],["88u","176u"]), 4)
