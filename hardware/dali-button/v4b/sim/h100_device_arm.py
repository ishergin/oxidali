from pathlib import Path
import shutil
import sys
import numpy as np

from h100_reply import tx, echoes, HZ, analyze, stage_guard, FW, as_table
sys.path.insert(0, str(FW))
import emulate_device as dev


def reply(work, platform, speed, delay):
    work.mkdir(parents=True)
    shutil.copyfile(FW/"EmulatorEcho.cs", work/"EmulatorEcho.cs")
    dev.build(work, "device-test", False)
    edges = dev.device_edges(dev.ask(work, platform, speed, delay), speed)
    as_table(work/"pa1.csv", [dict(bus_us=t,pa1=int(v)) for t,v in edges])
    if [bool(v) for t,v in edges] != [True,False]*8:
        raise ValueError("Invalid backward waveform")
    return np.array([t for t,_ in edges])


def run(root, platform, index, x, phase):
    speed = dev.speeds(dev.MSI_HZ)[index]
    probe = tx.simulate_drive(x,0,tx.TX+80e-6)
    delay = echoes(probe,phase)[0]*1e6/HZ
    at = reply(root/f"{x.part.label}-{phase}-{index}",platform,speed,delay)
    plan = tx.TX + (at-at[0])*1e-6
    wave = tx.simulate_drive(x,0,.012,plan)
    if abs(echoes(wave,phase)[0]*1e6/HZ-delay) > .01:
        raise ValueError("Inconsistent PA0 timing")
    row = analyze(x,wave,phase,plan)
    gap = at[0]-dev.question_end_us()+row["first_delay_us"]
    return dict(**row, speed=str(speed), echo_us=round(delay,3), pa1_first_us=round(at[1]-at[0],3),
                virtual_gap_us=round(gap,3), pa1_idle_us=round(12000-(plan[-1]*1e6),3))


if __name__ == "__main__":
    stage_guard(Path(__file__).resolve().parent)
    root = Path(sys.argv[2]).resolve()
    rows=[]
    for part, temp, bus, phase in [(3,-20,22.5,0), (2,85,9.5,8), (3,-20,22.5,8), (3,-20,22.5,15)]:
        x=tx.Trial(tx.CORNERS[part],"adj",temp,bus,6.2,step=.5e-6)
        for index in range(2):
            result=run(root,Path(sys.argv[1]),index,x,phase)
            rows.append(result)
            print(result,flush=True)
            as_table(root/"reply_arm.csv",rows)
    if any(r["strict_us"] < 0 or not 5500 <= r["virtual_gap_us"] <= 10500 for r in rows):
        raise SystemExit("HOLD: physical response timing")
