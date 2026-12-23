from contextlib import contextmanager
from itertools import product
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from release_h100 import as_table
from transient import sweep
from tx95_adc import Gate, INSTALLED, LEGACY, stationary

HERE = Path(__file__).resolve().parent
FW = HERE.parent/"firmware"


@contextmanager
def fixture():
    with TemporaryDirectory() as scratch:
        binary = Path(scratch)/"policy"
        journal = Path(scratch)/"nv.o"
        subprocess.run(["cc","-std=c11","-O2","-c",FW/"nv.c","-o",journal],check=True)
        subprocess.run(["clang++","-O3","-std=c++17","-Wall","-Wextra","-Werror","-I",FW,
                        HERE/"tx95_policy.cpp",journal,"-o",binary],check=True)
        yield binary


def waits(nf):
    return nf*.9*.85*.95/.300, nf/.25, nf*1.1*1.15*1.05/.2


def paired(threshold,current):
    rise=threshold*(11+1/3)+1e6*current
    fall=((threshold-.005)*(11+1/3.1)+.15/3.1+1e6*current)/(1+1/3.1)
    return rise,fall


def measure(binary,period,gate,rise,fall,delay,ns):
    args = [round(period*1000),gate,rise,fall,delay*1e-3,ns*1e-9]
    result = subprocess.check_output([binary,*map(str,args)],text=True)
    initial,low,high,rail,restarts,writes,done,end = map(float,result.split())
    return dict(enable_v=initial,store_min=low,store_max=high,restarts=int(restarts),
                rail_min=rail,writes=int(writes),committed=int(done),stop_ms=round(end/1000,3))


def virtual_save(binary,period,gate):
    limits=measure(binary,period,gate,5.44453,4.40011,60.,20)
    return dict(period_ms=period,gate_v=gate,**limits)


def delayed(args):
    binary,source,delay = args
    rise,fall=source
    limits=measure(binary,0,0,rise,fall,delay,5)
    return dict(rise_v=rise,fall_v=fall,delay_ms=delay,enable_v=limits["enable_v"],
                store_min=limits["store_min"],restarts=limits["restarts"],
                margin=round(limits["store_min"]-fall,5) if not limits["restarts"] else "")


def save_case(args):
    binary,period,record=args
    limits=virtual_save(binary,period,record["gate_v"])
    return dict(nv_mv=record["nv_mv"],divider=record["divider"],temp_c=record["temp_c"],
                corner=record["corner"],**limits)


def levels():
    with Gate() as meter:
        for threshold in (6000,5700):
            for divider,temp,polarity in ((INSTALLED,-20,-1),(INSTALLED,85,-1),
                                          (INSTALLED,85,1),(INSTALLED,25,0),(LEGACY,-20,-1)):
                result = stationary(meter,temp,divider,polarity,threshold)
                yield dict(nv_mv=threshold,**result)


if __name__=="__main__":
    folder=Path(sys.argv[1])
    with fixture() as solver:
        sources = [(5.44453,4.40011),paired(.491,-110e-9),paired(.5,25e-9),paired(.509,110e-9)]
        trials=product([solver],sources,(4.,*waits(15.)))
        as_table(folder/"paired.csv",sweep(delayed,trials,2))
        checks=product([solver],(10.5,13.5,16,19.5),list(levels()))
        as_table(folder/"save.csv",sweep(save_case,checks,2))
