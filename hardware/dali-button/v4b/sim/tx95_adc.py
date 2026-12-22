import csv
import ctypes as ct
from dataclasses import dataclass
from itertools import product
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import numpy as np

from release_h100 import as_table
from transient import simulate
from tx95 import HISTORY, TAIL

FW = Path(__file__).resolve().parents[1]/"firmware"
ADC_CAP = 8e-12
ADC_R = 1000
MAX_CLOCK = 4505600
HOLD = 160.5*4/MAX_CLOCK
C18 = 1e-9
LEAKAGE = 50e-9
VREF_FACTORY = 1650
VREF_NOM = VREF_FACTORY * 3/4095
ADC_LSB = 4
SAMPLE = 10e-6
GUARD = .003
SEPARATION = 200e-6


@dataclass(frozen=True)
class Divider:
    name: str
    upper: float
    lower: float
    tolerance: float
    tcr: float

    @property
    def factor(self):
        return 1+self.upper/self.lower

    @property
    def rth(self):
        return self.upper/self.factor

    def at(self, temp, corner):
        error = (self.tolerance+self.tcr*abs(temp-25))*corner
        return Divider(self.name,self.upper*(1-error),self.lower*(1+error),0.,0.)


LEGACY = Divider("legacy",1e6,100e3,.01,100e-6)
INSTALLED = Divider("fitted",470e3,47e3,.001,25e-6)


class Gate:
    def __enter__(self):
        self.folder = TemporaryDirectory()
        library = Path(self.folder.name)/"gate.so"
        subprocess.run(["cc","-std=c11","-shared","-O2","-fPIC",FW/"store.c",FW/"wire.c","-o",library],check=True)
        self.driver = ct.CDLL(str(library))
        self.driver.store_mv.argtypes = [ct.c_uint]*3
        self.driver.store_mv.restype = ct.c_uint16
        self.driver.store_ready.argtypes = [ct.c_int,ct.c_uint16,ct.c_uint32]
        self.driver.store_ready.restype = ct.c_bool
        return self

    def read(self, sense, ref, age=0):
        mv = self.driver.store_mv(sense,ref,VREF_FACTORY)
        return mv,self.driver.store_ready(0,mv,age)

    def __exit__(self,*args):
        self.folder.cleanup()


def residue(rth, cap):
    a = 1/(rth*cap)+1/(ADC_R*cap)+1/(ADC_R*ADC_CAP)
    b = 1/(ADC_R*rth*cap*ADC_CAP)
    fast = (a+np.sqrt(a*a-4*b))/2
    slow = b/fast
    k = (fast-1/(ADC_R*ADC_CAP))/(fast-slow)
    return k*np.exp(-slow*HOLD)+(1-k)*np.exp(-fast*HOLD)


def lowpass(values, tau):
    length = int(np.ceil(16*tau/SAMPLE))
    t = np.arange(length)*SAMPLE
    coeff = np.exp(-t/tau)
    return np.convolve(np.pad(values,(length-1,0),mode="edge"),coeff/coeff.sum(),mode="valid")


def reference(rail, temp, corner):
    drift = 100e-6*abs(temp-25)+.002*abs(rail-3)+.001
    vref = VREF_NOM - corner*(.005+VREF_NOM*drift)
    return np.rint(vref*4095/rail).astype(int)-ADC_LSB*corner


def codes(times, wave, divider, temp, corner, cap=C18):
    d = divider.at(temp,corner)
    rail = np.interp(times,wave["time"],wave["v(rail)"])
    store = np.interp(times,wave["time"],wave["v(store)"])
    pin = lowpass(store/d.factor, d.rth*cap) + corner*LEAKAGE*d.rth
    precharge = {0:VREF_NOM, -1:0., 1:rail}[corner]
    sample = pin + residue(d.rth,cap)*(precharge-pin)
    sense = np.rint(sample*4095/rail).astype(int)+corner*ADC_LSB
    ref = reference(rail,temp,corner)
    return sense,ref


def decode(gate, sense, ref):
    unique = np.unique(sense*4096+ref,return_inverse=True)
    decoded = np.array([gate.read(int(c)//4096,int(c)%4096) for c in unique[0]])
    return decoded[unique[1]]


def replay(gate, row, wave, divider, corner):
    t = np.arange(HISTORY-TAIL-GUARD,HISTORY,SAMPLE)
    sense,ref = codes(t, wave, divider, int(row["temp_c"]),corner)
    head = round(GUARD/SAMPLE)
    delay = round(SEPARATION/SAMPLE)
    values = decode(gate,sense[head:-delay],ref[head+delay:])
    millivolts, allowed = values.T
    return dict(case=row["case"],divider=divider.name,corner=corner,min_mv=int(min(millivolts)),
                max_mv=int(max(millivolts)),eligible_fraction=round(float(allowed.mean()),6))


def stationary(gate,temp,divider,corner,minimum=None):
    volts = np.arange(4.8,7.001,.001)
    d = divider.at(temp,corner)
    rail = 3.30
    ref = int(reference(rail,temp,corner))
    pre = {-1:0.,0:VREF_NOM,1:rail}[corner]
    pin = volts/d.factor + corner*LEAKAGE*d.rth
    sample = pin + residue(d.rth,C18)*(pre-pin)
    sense = np.rint(sample*4095/rail).astype(int)+corner*ADC_LSB
    values = decode(gate, sense, np.full_like(sense,ref))
    first = np.flatnonzero(values[:,1] if minimum is None else values[:,0]>=minimum)[0]
    return dict(temp_c=temp,divider=divider.name,corner=corner,rth_k=round(d.rth/1000,3),
                gate_v=round(volts[first],3),at_6v_mv=int(values[1200,0]),at_6v45_mv=int(values[1650,0]))


def compare(case):
    d, pre, cap = case
    v0 = 6/d.factor
    body = f"""Vtap v 0 {v0}
Rin v adc {d.rth}
Cf adc 0 {cap} ic={v0}
Rsw adc hold {ADC_R}
Cs hold 0 {ADC_CAP} ic={pre}
.options reltol=1e-6 vntol=1n
"""
    w = simulate({},body,["v(hold)"],HOLD,100e-9)
    got = w["v(hold)"][-1]
    expect = v0+(pre-v0)*residue(d.rth,cap)
    if abs(got-expect) > 2e-6:
        raise ValueError((got,expect))
    return dict(divider=d.name,cf_nf=round(cap*1e9,2),previous_v=pre,adc_v=round(got,8),
                store_error_mv=round((got-v0)*11000,4),model_error_uv=round((got-expect)*1e6,5))


def run(folder):
    with Gate() as gate:
        fixed = product((-20,25,85),(INSTALLED,LEGACY),(-1,0,1))
        as_table(folder/"static.csv",[stationary(gate,*trial) for trial in fixed])
        apertures = product((INSTALLED,LEGACY),(0.,VREF_NOM,3.30),(.7e-9,C18,1.3e-9))
        as_table(folder/"aperture.csv",[compare(case) for case in apertures])
        results = []
        with (folder/"electrical.csv").open() as stream:
            for row in csv.DictReader(stream):
                with np.load(folder/(row["case"]+".npz")) as z:
                    wave = {k:z[k] for k in ("time","v(rail)","v(store)")}
                for d,corner in product((INSTALLED,LEGACY),(-1,0,1)):
                    results.append(replay(gate,row,wave,d,corner))
        as_table(folder/"availability.csv",results)


if __name__ == "__main__":
    run(Path(sys.argv[1]))
