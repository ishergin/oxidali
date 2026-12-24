import argparse
from dataclasses import dataclass
from itertools import product
from pathlib import Path
import csv

import power_sweep as power
from transient import sweep


WINDOWS = {1: (13500, 14700), 2: (14900, 16100), 3: (16300, 17700), 4: (17900, 19300), 5: (19500, 21100)}
HALF_US = 1e6 / 2400
QUERIES = {"query16": (16, 0x0190, 0), "query24": (24, 0x0ffe35, 4), "query32": (32, 0x0ffb0500, 1)}


@dataclass(frozen=True)
class Frame:
    bits: int
    word: int
    gap_us: float
    priority: int | None = None
    transaction: str | None = None


def edges(bits, word):
    if bits not in (8, 16, 24, 32) or not 0 <= word < 1 << bits:
        raise ValueError((bits, word))
    levels = [k for b in "1" + format(word, f"0{bits}b") for k in (int(b), 1 - int(b))] + [0]
    return [(i, v) for i, v in enumerate(levels) if levels[i-1] != v]


def check_slot(previous, frame):
    if frame.bits == 8:
        if not previous or previous.bits == 8 or frame.priority or not 5500 <= frame.gap_us <= 10500:
            raise ValueError("An answer requires a forward frame and its response window")
        return
    if frame.priority == 1 and (not previous or not frame.transaction or previous.transaction != frame.transaction):
        raise ValueError("Priority one requires the same transaction")
    if frame.gap_us < 13500:
        raise ValueError("Invalid forward slot")
    if frame.priority is not None:
        low, high = WINDOWS[frame.priority]
        if not low <= frame.gap_us <= high:
            raise ValueError("Priority slot outside the selected contention window")


def schedule(frames, half=HALF_US, stress=False):
    previous, last = None, 0.
    for frame in frames:
        if not stress:
            check_slot(previous, frame)
        start = last + frame.gap_us if previous else 0.
        changes = [(start + i * half, low) for i, low in edges(frame.bits, frame.word)]
        last, previous = changes[-1][0], frame
        yield start, last, changes


def packets(name, count):
    base = Frame(24, 0xA55A80, 13500)
    if name == "transaction":
        return [Frame(24, base.word, 13500, 1, str(i//10)) if i % 10 else Frame(24, base.word, 16300, 3, str(i//10))
                for i in range(count)]
    if name in QUERIES:
        bits, query, response = QUERIES[name]
        return [Frame(bits, query, 14900, 2), Frame(8, response, 5500)] * count
    if name.startswith("stress"):
        return [Frame(24, base.word, float(name[6:]))] * count
    if name in ("p2", "p3", "p4", "p5"):
        p = int(name[1:])
        return [Frame(24, base.word, WINDOWS[p][0], p)] * count
    if name == "minimum":
        return [base] * count
    raise ValueError(f"Unknown traffic profile {name!r}")


def signal(name, count, half, start=power.START, voltage=9.5):
    frames = packets(name, count)
    series = list(schedule(frames, half, name.startswith("stress")))
    t0 = start
    fraction = (voltage-8)/(voltage-.4)
    lead = {1: fraction*8, 0: (1-fraction)*8}
    changes = [(t0+(t-lead[v])/1e6, v) for _, _, group in series for t, v in group]
    final = t0 + series[-1][1]/1e6
    return power.pwl("signal", "signal", changes), final, len(frames)


def stimulus(name, load, half, count, step):
    bus, stop, frames = signal(name, count, half)
    body = power.storage_model().replace("r_pull=2.2k", "r_pull={pull}") + bus
    body += f"Vservice service 0 PWL(0 0 1m 9.5)\nVload load 0 PWL(0 .2m 1.199 .2m 1.2 {load}m)\n"
    body += f"Voutage outage 0 0\nVcommand cmd 0 0\n.tran {step}u {stop+.025:.9f} 0 {step}u uic\n"
    for node in ("store", "rail", "run"):
        body += f".meas tran rx_{node} min v({node}) from={power.START} to={stop:.9f}\n"
    body += f".meas tran firstdip when v(rail)=3 td={power.START} fall=1\n"
    body += f".meas tran tail min v(store) from={stop-.15:.9f} to={stop:.9f}\n"
    return body, stop-power.START, frames


def measure(name, load, half, step, count, efficiency=.5, *, r47=100):
    body, duration, frames = stimulus(name, load, half, count, step)
    params = power.power_params("adj_120r")
    iset = power.lt_current(120, "minimum")
    params.update(iset=iset, loss=3 + r47 * iset, eff=efficiency, leak="45u", pull=2200, cstore="88u")
    return {k:float(v) for _, k, v in power.execute((name, params, body))}, duration, frames


def evaluate(case):
    name, load, half, step, count = case
    values, duration, frames = measure(*case)
    brownout = values["rx_rail"] < 3
    return dict(profile=name, stress=int(name.startswith("stress")), frames=frames, load_ma=load,
                half_us=round(half, 5), step_us=step, seconds=round(duration,6), store_v=values["rx_store"],
                tail_v=values["tail"], rail_v=values["rx_rail"], run_v=values["rx_run"],
                brownout_s=round(values["firstdip"]-power.START,6) if brownout else "")


def cases():
    rows = ("minimum", "transaction", "p2", "p3", "p4", "p5", "query16", "query24", "stress2000", "stress5500")
    yield from product(rows, (.6,.8,1.,1.2), (HALF_US,), (100,), (256,))
    yield from product(("minimum", "query24", "stress5500"), (.8,1.), (HALF_US,), (20,), (256,))
    yield from product(("minimum", "query24"), (.8,1.), (433.3,), (50,), (256,))


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("output", type=Path)
    cli.add_argument("--jobs", type=int, default=2)
    profiles = cli.add_mutually_exclusive_group()
    profiles.add_argument("--minute", action="store_true")
    profiles.add_argument("--query32", action="store_true")
    args = cli.parse_args()
    minute = product(("p2","query24"), (.8,1.), (HALF_US,), (100,), (1700,))
    queries = product(("query32",), (.6,.8,1.,1.2), (HALF_US,433.3), (50,), (256,))
    selected = queries if args.query32 else minute if args.minute else cases()
    rows = sweep(evaluate, selected, args.jobs)
    with args.output.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
