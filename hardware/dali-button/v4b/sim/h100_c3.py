from itertools import product
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from release_h100 import as_table
from tx95_policy import paired, waits

HERE=Path(__file__).resolve().parent
VALUES=(1.,2.2,4.7,6.8,10.,15.,22.)
GATES={"independent":(5.44453,4.40011),"low":paired(.491,-110e-9),
       "typical":paired(.5,25e-9),"high":paired(.509,110e-9)}
PERIOD=50/2400+.017


def trial(nf,gate,corner,phase,cold=False,weak=True,ns=10,bus=9.5,heavy=False):
    rise, fall=GATES[gate]
    ms=waits(nf)[corner]
    fields=[rise,fall,ms/1e3,phase,bus,int(weak),int(heavy),int(cold),ns]
    row=dict(c3_nf=nf,gate=gate,delay_ms=round(ms,5),phase_ms=round(phase*1e3,5) if phase>=0 else -1,
             cold=int(cold),weak=int(weak),step_ns=ns,heavy=int(heavy),bus=bus,fall=round(fall,5))
    return row," ".join(map(str,fields))


def cases():
    for nf in VALUES:
        for phase in (-1,*(i*PERIOD/36 for i in range(36))):
            yield trial(nf,"independent",0,phase,cold=True)
        if nf in (1.,4.7,6.8,10.,15.,22.):
            for i in range(36):
                yield trial(nf,"independent",0,i*(50/2400+.0149)/36,cold=True,heavy=True)
        for gate, phase in product(("low","typical","high"),(-1,0,.009,.021)):
            yield trial(nf,gate,0,phase,cold=True)
        for phase,bus in product((-1,.009),(9.5,16.)):
            yield trial(nf,"typical",1,phase,cold=True,weak=False,bus=bus)
            yield trial(nf,"typical",2,phase,cold=True,weak=False,bus=bus)
        if nf in (6.8,10.,15.):
            for phase in (0,.004,.009,.024):
                yield trial(nf,"independent",0,phase,cold=True,ns=5)
        for phase,step in product((-1,.0005,.006,.023),(5,20)):
            yield trial(nf,"independent",0,phase,cold=False,ns=step)


def build(dst):
    subprocess.run(["clang++","-std=c++17","-O3","-Wall","-Wextra","-Werror",
                    HERE/"h100_c3.cpp","-o",dst],check=True)


def replay(dst,trials):
    rows,cmds=zip(*trials)
    result=subprocess.run([dst],input="\n".join(cmds)+"\n",capture_output=True,text=True,check=True)
    for row,line in zip(rows,result.stdout.splitlines(),strict=True):
        crossing,at_enable,ready,minimum,drop,final=map(float,line.split())
        yield dict(**row,cross_ms=crossing,vin_enable=at_enable,first_3v_ms=ready,
                   min_store=minimum,dropout=int(drop),end_rail=final)


if __name__=="__main__":
    with TemporaryDirectory() as folder:
        dst=Path(folder)/"start"
        build(dst)
        as_table(Path(sys.argv[1]),list(replay(dst,cases())))
