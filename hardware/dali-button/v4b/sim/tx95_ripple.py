from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np

from buck_h100 import build, evaluate, Case
from release_h100 import as_table
from tx95_adc import Gate, INSTALLED, LEGACY, LEAKAGE, C18, ADC_LSB, residue, reference, decode

TEMP = -20
SEPARATIONS_US = (180,200,300,400,600)
STEP = 1e-7


def bounds(meter,volts,divider,rail,later):
    d = divider.at(TEMP,-1)
    pin = volts/d.factor - LEAKAGE*d.rth
    sense = np.rint(4095*pin*(1-residue(d.rth,C18))/rail).astype(int)-ADC_LSB
    ref = reference(later,TEMP,-1)
    mv = decode(meter,sense,ref)[:,0]
    return int(min(mv)),int(max(mv))


def sample(meter,binary,folder,load,volts,divider):
    path = folder/"trace.csv"
    case = Case("ripple","fixed",volts,load*.001,duration=.004)
    evaluate(case,binary,path)
    t,v = np.loadtxt(path,delimiter=",",skiprows=1,usecols=(0,2)).T
    times = np.arange(.001,.0039,STEP)
    rail = np.interp(times,t,v)
    for gap in SEPARATIONS_US:
        n = round(gap*1e-6/STEP)
        lo,hi = bounds(meter,volts,divider,rail[:-n],rail[n:])
        yield dict(divider=divider.name,load_ma=load,vin=volts,delay_us=gap,rail_pp_mv=round(np.ptp(rail)*1000,4),
                   min_mv=lo,max_mv=hi,margin_mv=lo-6000)


def run(directory):
    with TemporaryDirectory() as folder, Gate() as meter:
        work = Path(folder)
        binary=work/"buck"
        build(binary)
        results = []
        for d,src in ((INSTALLED,"analog"),(LEGACY,"legacy")):
            data = np.genfromtxt(directory/src/"electrical.csv",names=True,dtype=None,encoding="utf8",delimiter=",")
            for row in data:
                if row["profile"]=="p3" and row["temp_c"]==TEMP and row["initial_v"]==6.1:
                    results.extend(sample(meter,binary,work,row["load_ma"],row["min_v"],d))
        as_table(directory/"ripple.csv",results)


if __name__=="__main__":
    run(Path(sys.argv[1]))
