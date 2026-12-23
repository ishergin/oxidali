from dataclasses import replace
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from buck_h100 import build, corners, evaluate
from release_h100 import as_table


def at_voltage(volts,ns):
    weak = next(c for c in corners() if c.name=="startup_weak_store")
    return replace(weak,name=f"enable_{volts:.3f}_{ns}",vstart=volts,dt=ns*1e-9,duration=.010)


def margin(binary,volts,ns):
    values = evaluate(at_voltage(volts,ns),binary)
    return dict(enable_v=volts,dt_ns=ns,store_min=values["enabled_store_min"],
                restarts=int(values["restarts"]),rail_final=values["vout_final"],
                min_after_3v=values["enabled_rail_min"])


if __name__=="__main__":
    with TemporaryDirectory() as scratch:
        binary = Path(scratch)/"switch"
        build(binary)
        volts = (5.44453, *(mv/1000 for mv in range(5500,5851,25)))
        rows = [margin(binary,v,ns) for ns in (20,10,5,2) for v in volts]
        as_table(Path(sys.argv[1]),rows)
