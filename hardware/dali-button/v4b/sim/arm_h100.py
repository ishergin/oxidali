import argparse
import csv
import hashlib
import json
from pathlib import Path
import sys

import numpy as np

import loopback as loop
import pulse_review as pulse
from netlist import swap
from transient import cross, simulate

sys.path.insert(0, str(loop.FW))
import emulate
import emulate_tx as tx
import load_emulate as arm

TX_HEX = f"{tx.SHORT_PRESS[0]:06X}"
END_US = 160000
PEER_US = 20000
FILTER_US = 88e6 / emulate.MSI_HZ


def network(x):
    params, body = loop.inputs(x, True)
    params.update(vst0=6.55 if x.weak else 8., vcb0=min(9.5, x.volts-1.5), vbuf0=4.9)
    body = pulse.modify(body, "H100")
    body = swap(body, "C17 ref 0 100n", "C17 ref 0 100n ic=.74")
    body = swap(body, "C18 adc 0 1n", "C18 adc 0 1n ic={vst0/11}")
    body = swap(body, "C26 key1 0 100n", "C26 key1 0 100n ic=3.3")
    return params, body.replace("430.", "45.").replace("430m ", "45m ").replace("466m ", "81m ").replace("466.001m", "81.001m")


def solve(x, drive, circuit=network):
    params, body = circuit(x)
    active = [(drive[0][0], 1), (drive[-1][0]+2500, 0)] if drive else []
    peer = [(t-391000+PEER_US,q) for t,q in loop.peer_edges(x, None)]
    bits = [(t,int(level)) for t,level in drive]
    port = loop.port(x, None, bits, active)
    port = swap(port, loop.source("peer",loop.peer_edges(x, None)), loop.source("peer",peer))
    net = body + port + loop.refinement(bits + peer, .5)
    return simulate(params, net, loop.VECTORS, END_US * 1e-6, 4e-6)


def delays(drive, captures):
    out = []
    for (a,q),(b,p) in zip(drive,captures,strict=True):
        if p == q or not 0 < b-a <= 64:
            raise ValueError(f"incorrect polarity or capture latency at {a}, {b}")
        out.append(round(b-a, 2))
    return out


def converged(previous, current):
    return bool(previous and len(previous)==len(current) and
                all(x==y and abs(a-b)<.01 for (a,x),(b,y) in zip(previous,current)))


def captures(w, drive):
    times, rising = cross(w["time"]*1e6, w["v(rxo)"]-w["v(rail)"]/2, 0)
    filtered = [(t+FILTER_US,bool(up)) for t,up in zip(times,rising) if t > 5000]
    own = [(t,high) for t,high in filtered if t >= 55000]
    external = [(t,high) for t,high in filtered if t < 55000]
    if len(external) != len(loop.manchester(0x01a0,16)):
        raise ValueError(f"unexpected peer captures {external}")
    return external, delays(drive, own)


def power_check(w):
    rail = np.asarray(w["v(rail)"])
    if not np.isfinite(rail).all() or rail.min() < 3 or rail.max() > 3.55:
        raise ValueError("powered ARM replay outside the qualified supply interval")
    return float(rail.min())


def adc_inputs(x,w):
    power_check(w)
    times = np.arange(5, END_US, 200)
    rail = np.interp(times, w["time"]*1e6, w["v(rail)"])
    adc = np.interp(times, w["time"]*1e6, w["v(adc)"])
    sense = np.rint((adc*x.gain - (.03/11 if x.gain < 1 else 0))*4095/rail)
    reference = np.rint(1650*3/rail)
    last = None
    for t, a, b in zip(times,sense.clip(0,4095),reference.clip(0,4095)):
        if last != (a,b):
            yield f"sysbus.adc1 ScheduleInput {t} {int(a)} {int(b)}"
            last = a,b


def commands(x,w,drive,speed,image,measurement=adc_inputs,checkpoints=()):
    peer, feedback = captures(w,drive)
    yield from arm.initialize(image,speed,None)
    yield speed.run_for(arm.start_s(speed))
    yield "sysbus.db4bEcho ScheduleRx 2000 false"
    yield "sysbus.db4bEcho ScheduleRx 3000 true"
    for t,high in peer:
        yield f"sysbus.db4bEcho ScheduleRx {t:.4f} {str(high).lower()}"
    for delay in feedback:
        yield f"sysbus.db4bEcho QueueDelay {delay:.2f}"
    yield from measurement(x,w)
    edge, high = cross(w["time"],w["v(k1)"]-.5*w["v(rail)"],0)
    previous = 0
    for stamp,level in zip(edge, high):
        yield speed.run_for(stamp-previous)
        yield f"sysbus.gpioPortB OnGPIO 12 {str(bool(level)).lower()}"
        previous = stamp
    addresses = arm.read_registers(image,1)
    for stamp in checkpoints:
        yield speed.run_for(stamp*1e-6-previous)
        yield from arm.read_words(addresses[14:16])
        previous = stamp*1e-6
    yield speed.run_for(END_US*1e-6-previous)
    yield from arm.read_words(addresses)
    yield "sysbus.db4bEcho EchoesUsed"


def execute(x,w,drive,speed,work,image,iteration,measurement=adc_inputs,checkpoints=()):
    result = emulate.renode(work,list(commands(x,w,drive,speed,image,measurement,checkpoints)))
    (work/f"pass{iteration}.log").write_text(result.stdout)
    words = emulate.words(result.stdout)
    n = 2*len(checkpoints)
    samples = list(zip(checkpoints, words[:n:2], words[1:n:2], strict=True))
    values = words[n:]
    if result.returncode or len(values)!=20 or values[-1]!=len(drive):
        raise RuntimeError(result.stdout[-1100:])
    target = tx.Scenario("coupled", recovery_frame=(0x01a0,16))
    tx.verify_registers(target,values[:4]+(values[12],)+values[4:12])
    if values[12] or not values[15] or values[13]!=8192:
        raise ValueError(f"invalid TIM2/reference/STORE: {values}")
    started = arm.start_s(speed) * 1e6
    actual = [(at-started,level) for at,level in tx.device_edges(result.stdout, speed)]
    tx.verify_press(actual)
    return actual,values,samples


def rearm(points,stop):
    blocked = False
    for stamp,_,ready in points:
        if stamp < stop:
            continue
        if ready and blocked:
            return stamp - stop
        blocked = not ready
    return None if blocked else 0


def report(x,w,actual,values,work,iteration,samples):
    first = actual[0][0]
    t = w["time"]*1e6
    feedback = captures(w,actual)[1]
    sel = (t>first) & (t<actual[-1][0]+500)
    image = hashlib.sha256((work/"application.bin").read_bytes()).hexdigest()
    record = dict(case=x.name,image_sha256=image,bus_v=x.volts,temp_c=x.temp,passes=iteration,edges=len(actual),
                  rx_hex=f"{values[10]:04X}",tx_hex=TX_HEX,span=values[13],adc_end_mv=values[14],
                  echo_min_us=min(feedback),echo_max_us=max(feedback),rail_min_v=min(w["v(rail)"][sel]),
                  rail_full_min_v=power_check(w), store_min_v=min(w["v(store)"][sel]),**loop.check_word(w,first,tx.SHORT_PRESS[0]))
    with (work/"edges.csv").open("w") as stream:
        writer=csv.writer(stream)
        writer.writerow(["time_us","pa1","analog_filtered_echo_delay_us"])
        writer.writerows((a,int(b),c) for (a,b),c in zip(actual,feedback))
    if samples:
        with (work/"rearm.csv").open("w") as stream:
            writer=csv.writer(stream)
            writer.writerow(["time_us","store_mv","permitted"])
            writer.writerows(samples)
        record["rearm_us_from_last_edge"]=rearm(samples,actual[-1][0])
    (work/"result.json").write_text(json.dumps(record,indent=2)+"\n")
    np.savez_compressed(work/"analog.npz",**w)
    print(record,flush=True)


def experiment(x,work,platform,circuit=network,measurement=adc_inputs,checkpoints=()):
    speed = emulate.speeds(emulate.MSI_HZ)[0]
    work.mkdir(exist_ok=True, parents=True)
    image = arm.build(work,provision=False)
    emulate.verify_speed(work,platform,speed)
    (work/"platform.repl").write_text(arm.fixture_platform(platform,speed))
    drive=[]
    for iteration in range(1,10):
        w = solve(x,drive,circuit)
        actual,values,samples = execute(x,w,drive,speed,work,image,iteration,measurement,checkpoints)
        print(iteration,actual[0],actual[-1],values,flush=True)
        if converged(drive,actual):
            return report(x,w,actual,values,work,iteration,samples)
        drive=actual
    raise RuntimeError("PA1 waveform did not converge")


if __name__ == "__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("platform",type=Path)
    parser.add_argument("out",type=Path)
    parser.add_argument("--case",choices=["normal","low"],default="normal")
    args=parser.parse_args()
    trial=next(c for c in loop.EXAMPLES if c.name==args.case)
    experiment(trial,args.out.resolve()/trial.name,args.platform.resolve())
