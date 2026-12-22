from itertools import product
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np

from release_h100 import stage_guard, as_table
from tx95 import C2_LEAK_UA
from tx95_adc import Gate, INSTALLED, codes, SAMPLE
from tx_timer import HZ, compile_plan, echoes, schedule, sweep, tx


def early(args):
    plan, volts, phase = args
    x = tx.Trial(tx.CORNERS[3],"adj",-20,9.5,volts,step=.5e-6,extra_leak_ua=C2_LEAK_UA)
    first = echoes(tx.simulate_drive(x,0,tx.TX+80e-6),phase)[0]
    ticks = schedule(plan,first)
    w = tx.simulate_drive(x,0,tx.END+.0026,tx.TX+ticks/HZ)
    observed = echoes(w,phase)-ticks
    if min(observed)<0 or not np.array_equal(ticks,schedule(plan,observed)):
        raise ValueError("echo scheduling mismatch")
    valid = w["time"] > tx.TX-10e-6
    intervals = tx.intervals(x,w["time"][valid],w["v(vbus)"][valid],0)
    return dict(initial_v=volts,phase=phase,**intervals,run_min=min(w["v(run)"][valid]),
                store_min=min(w["v(store)"][valid]),rail_min=min(w["v(rail)"][valid]),
                active_mv=active_min(w,x.temp))


def active_min(w,temp):
    times = np.arange(0,tx.END+.0002,SAMPLE)
    sense,ref = codes(times,w,INSTALLED,temp,1)
    with Gate() as gate:
        return min(gate.read(int(a),int(b))[0] for a,b in set(zip(sense[100:-20],ref[120:])))


if __name__=="__main__":
    stage_guard(Path(__file__).resolve().parent)
    with TemporaryDirectory() as folder:
        plan = Path(folder)/"scheduler"
        compile_plan(plan)
        cases=product([plan],(5.30,5.60),range(16))
        as_table(Path(sys.argv[1]),sweep(early,cases,2))
