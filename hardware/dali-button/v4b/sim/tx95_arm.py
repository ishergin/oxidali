from dataclasses import replace
from pathlib import Path
import sys

import numpy as np

import arm_h100 as arm
from tx95 import C2_LEAK_UA
from tx95_adc import INSTALLED, SAMPLE, codes

TEST_LOAD_MA = .8


def loaded(x):
    params, body = arm.network(x)
    return params, body+f"Bcapleak store 0 I={C2_LEAK_UA}u*ramp(v(store)/2)\n"


def worst_low(x,w):
    arm.power_check(w)
    times = np.arange(5,arm.END_US,round(SAMPLE*1e6))
    sense,ref = codes(times*1e-6, w, INSTALLED, x.temp, -1)
    last=None
    for t,a,b in zip(times,sense,ref):
        if last != (a,b):
            if min(a,b) < 0 or max(a,b)>4095:
                raise ValueError("invalid code")
            yield f"sysbus.adc1 ScheduleInput {t} {a} {b}"
            last = (a,b)


if __name__ == "__main__":
    arm.END_US=245000
    base=next(c for c in arm.loop.EXAMPLES if c.name=="low")
    task=replace(base, name="cold-adc",background=TEST_LOAD_MA)
    arm.experiment(task,Path(sys.argv[2]).resolve(),Path(sys.argv[1]).resolve(),loaded,worst_low,range(130000,245000,1000))
