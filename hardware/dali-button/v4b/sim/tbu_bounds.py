from itertools import product

import pulse_review as pr
import tbu_pulse as pulse
from tbu_study import Part


def clamp():
    for kind, z in [("combo",2), ("combo",42), ("prebias",2), ("eft",50)]:
        for sign, lead, c in product((-1,1), (15,100), (200,2000)):
            part = Part("ak", 85, lead_nh=lead, shunt_pf=c, knee=519)
            yield part, sign*1000, z, 5, kind


if __name__ == "__main__":
    pr.report(pulse.pulse, clamp(), 2)
