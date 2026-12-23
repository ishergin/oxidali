import argparse
import csv
import io
import subprocess
from collections import defaultdict
from dataclasses import dataclass, replace
from pathlib import Path
from tempfile import TemporaryDirectory
import traceback

import numpy as np

from netlist import resub, swap
import run
from current_budget import stressed_current
from inrush_screen import parameters, protection_model, PROFILES
from linked_tx import Trial, CORNERS, device_values, analog, power_params
from plug import manchester, START, compile_decoder, firmware
from transient import cross, simulate, sweep

END = 620000
FAST_REFERENCE_US = 25000
FW = run.HERE.parent / "firmware"
VECTORS = "v(line) v(store) v(rail) v(run) v(vdrive) v(pa1) v(s1) v(g) v(adc) v(ref) v(ninp) v(rxo) v(k1) v(draw) v(peer) v(active)".split()
OUTPUT = run.HERE / "loopback"
SENSE = """
R12 rail ref 330k
R13 ref 0 95.3k
C17 ref 0 100n
R14 store adc 470k
R15 adc 0 47k
C18 adc 0 1n
R17 k1 key1 1k
Rpullup rail k1 40k
C26 key1 0 100n
Skey key1 0 button 0 contact
.model contact sw vt=.5 vh=.1 ron=2 roff=1g
Bpa1 pa1 0 V=v(cmd)*v(rail)
R7 pa1 0 100k
Bpa1load rail 0 I=v(pa1)/100k
Bcmpin cmpin 0 V=v(ninp)-v(ref)-{vos}+(v(rxo)/max(v(rail),1)-0.5)*tlvhys(temper)
Rcmpin cmpin cmpd 1k
Ccmpin cmpd 0 35p
Brxd rxd 0 V=v(rail)*.5*(1+tanh(v(cmpd)/0.2m))
Rrx1 rxd rx1 1k
Crx1 rx1 0 100p
Rrx2 rx1 rx2 1k
Crx2 rx2 0 100p
Rrx3 rx2 rx3 1k
Crx3 rx3 0 100p
Brx rxo 0 V=v(rx3)
Vbutton button 0 PWL(0 0 430m 0 430.001m 1 430.120m 1 430.121m 0 430.300m 0 430.301m 1 466m 1 466.001m 0)
"""
COUNTS = "received errors sent collisions recovered faults yielded dropped resets predicted".split()


@dataclass(frozen=True)
class Example:
    name: str
    volts: float = 16
    temp: int = 25
    sign: int = 1
    peer: str = "none"
    weak: bool = False
    noise: int = 0
    gain: float = 1
    background: float = 0.60
    load: float = 1.5
    fine: float = 0.5


def peer_edges(x, first):
    word = [(t - START + 391000, q) for t, q in manchester(0x01A0, 16)]
    if x.noise:
        word.extend([(391120, 0), (391120 + x.noise, 1)])
    if first and x.peer == "master":
        word.extend((t - START + first, q) for t, q in manchester(0xA1A0, 16))
    if first and x.peer == "clash":
        word.extend([(first + 624, 1), (first + 1040, 0)])
    return sorted(word)


def source(name, edges):
    points = "".join(f"\n+ {t:.3f}u {1 - q} {t + 0.020:.3f}u {q}" for t, q in edges)
    return f"V{name} {name} 0 PWL(0 0{points})\n"


def port(x, first, drive, active):
    a, b = ("jack", "pb") if x.sign == 1 else ("pb", "jack")
    volts = x.volts + (2e-3 * run.BUDGET_MA if x.volts == 9.5 else 0)
    return (
        f"""Vpsu psu 0 PWL(0 0 50u {volts})
Bfeed {b} {a} I=min(.25,max(0,(v(psu)-v({a},{b}))/2))
Cline {a} {b} 100n ic=0
Eline line 0 {a} {b} 1
Sother {a} {b} peer 0 other
.model other sw vt=.5 vh=.1 ron=10 roff=1g
Bcpu load 0 V={x.background}m+{x.load - x.background}m*v(active)
"""
        + source("cmd", drive)
        + source("active", active)
        + source("peer", peer_edges(x, first))
    )


def inputs(x, powered=False):
    profile = PROFILES["upper" if x.weak else "current"]
    part = replace(CORNERS[1 if x.weak else 0], store=88)
    trial = Trial(part, "adj", x.temp, x.volts, 0)
    params = parameters(profile, x.sign) | power_params(f"adj_{run.R2}r") | device_values(trial)
    params.update(vcb0=0, vbuf0=0, vst0=0)
    if x.weak:
        params["iset"] = stressed_current(run.R2, x.temp, -1)
    net = protection_model(analog(powered), profile)
    net = resub(r"^(Radc |Brx |Bcmpin |Rcmpin |Ccmpin |Brxd |Rrx[123] |Crx[123] ).*$", "", net, 12)
    net = swap(net, "18u+{ifb}", "10u+{ifb}")
    net = swap(net, "Bcmd sel 0 V=v(cmd)", "Bcmd sel 0 V=ramp((v(pa1)-.8)/.8)")
    return params, net + SENSE + f".temp {x.temp}\n" + run.OPTS


def refinement(edges, step):
    ticks = {int(round((t + i * step) * 1000)) for t, _ in edges for i in range(-4, int(65 / step))}
    points = "".join(f"\n+ {tick}n 0" for tick in sorted(ticks))
    return f"Vmarkers marker 0 PWL(0 0{points})\n"


def solve(x, first, drive, active):
    params, net = inputs(x)
    net += port(x, first, drive, active) + refinement(drive + peer_edges(x, first), x.fine)
    w = simulate(params, net, VECTORS, END * 1e-6, 12e-6)
    return w, params, net


def sample_bits(size, edges):
    levels = np.zeros(size, dtype=np.uint16)
    for t, q in edges:
        levels[t] = 1
    return np.bitwise_xor.accumulate(levels, dtype=np.uint16)


def samples(x, w, drive, active):
    t = np.arange(END + 1)
    tt = w["time"] * 1e6

    def interp(node):
        return np.interp(t, tt, w["v(" + node + ")"])

    rail = interp("rail")
    flags = (interp("rxo") > rail * 0.5).astype(np.uint16)
    flags |= np.where(interp("k1") < 0.5 * rail, 2, 0).astype(np.uint16)
    flags |= (rail >= 3).astype(np.uint16) * 4
    flags |= sample_bits(len(t), drive) * 8 | sample_bits(len(t), active) * 16
    scale = 4095 / np.maximum(rail, 1)
    sense = scale * (interp("adc") * x.gain - (0.03 / 11 if x.gain < 1 else 0))
    reference = scale * 1650 * 3 / 4095
    return np.column_stack([flags, np.rint(sense), np.rint(reference)]).clip(0, 4095).astype(np.uint16).tobytes()


def controller(binary, raw, reference_us=FAST_REFERENCE_US):
    out = subprocess.run([binary, str(reference_us)], input=raw, stdout=subprocess.PIPE, check=True).stdout
    groups = defaultdict(list)
    for key, *items in csv.reader(io.StringIO(out.decode())):
        groups[key].append(tuple(int(q, 16 if key == "frame" and i == 2 else 10) for i, q in enumerate(items)))
    return groups


def converge(x, binary):
    first = None
    drive, active = [], []
    for iteration in range(1, 12):
        w, params, net = solve(x, first, drive, active)
        state = controller(binary, samples(x, w, drive, active))
        counts = dict(zip(COUNTS, state["result"][0], strict=True))
        if not first and state["drive"]:
            first = state["drive"][0][0]
        if drive == state["drive"] and active == state["active"] and not counts["predicted"]:
            return iteration, w, params, net, state, counts
        drive, active = state["drive"], state["active"]
    raise RuntimeError(f"Unstable feedback {x.name} {drive[:3]} {active}")


EXAMPLES = [
    Example("normal"),
    Example("master", peer="master"),
    Example("clash", peer="clash"),
    Example("short", noise=12),
    Example("long", noise=64),
    Example("low", volts=9.5, temp=-20, sign=-1, weak=True, gain=0.96),
    Example("hot", volts=22.5, temp=85, sign=-1, peer="master"),
    Example("retry", volts=9.5, temp=85, peer="clash", weak=True, gain=0.96),
    Example("droop", volts=9.5, temp=-20, peer="clash", weak=True, gain=0.96),
]


def compile_controller(path):
    import os

    sources = [FW / f"{name}.c" for name in ("loopback", "wire", "store", "app_clock", "adc_replay")]
    subprocess.run(
        [os.getenv("CC", "cc"), "-std=c11", "-DDB4B_EMULATION=1", "-O2", "-Wall", "-Wextra", "-Werror", *sources, "-o", path], check=True
    )


def observer(w, binary):
    volts = np.interp(np.arange(END + 1), w["time"] * 1e6, w["v(line)"])
    return firmware(binary, ((volts >= 8).astype(np.uint8) + 48).tobytes())


def display(frames):
    return " ".join(f"{word:0{bits // 4}X}" for _, bits, word in frames)


def metrics(x, it, w, state, counts, rx):
    t = w["time"] * 1e6
    tx = w["v(active)"] > 0.5
    ready = t > state["boot"][0][0] + FAST_REFERENCE_US
    first = state["drive"][0][0] if tx.any() and state["drive"] else 0
    start = w["v(store)"][np.searchsorted(t, first)] if first else 0
    floor = min(w["v(store)"][tx], default=0)
    return dict(
        case=x.name,
        bus_v=x.volts,
        temp_c=x.temp,
        polarity=x.sign,
        iterations=it,
        boot_us=state["boot"][0][0],
        first_us=first,
        fast_edges=state["planned"][0][1],
        background_ma=x.background,
        store_v=round(start, 5),
        floor_v=round(floor, 5),
        rail_v=round(w["v(rail)"][ready].min(), 5),
        startup_ma=round(w["v(draw)"][t < 370000].max() * 1000, 5),
        local=display(state["frame"]),
        line=display(rx.frames),
        line_errors=rx.result[1],
        **counts,
    )


def standalone(params, net):
    settings = " ".join(f"{k}={v}" for k, v in params.items())
    save = " ".join(VECTORS)
    return f"V4B master replay\n.param {settings}\n{net}\n.save {save}\n.tran 12u 620m 0 12u uic\n.end\n"


def events(x, state, rx):
    rows = [(t, key, *(values or [1])) for key, items in state.items() if key != "result" for t, *values in items]
    rows.extend((t, "observer", bits, word) for t, bits, word in rx.frames)
    rows.extend((t, "peer", v) for t, v in peer_edges(x, state["drive"][0][0] if state["drive"] else None))
    return sorted(rows)


def execute(args):
    x, binary, decoder, folder = args
    it, w, params, net, state, counts = converge(x, binary)
    rx = observer(w, decoder)
    try:
        row = metrics(x, it, w, state, counts, rx)
        row.update(check_word(w, max(t for t, q in state["state"] if q == 1)))
    except (IndexError, ValueError, AssertionError) as error:
        row = dict(case=x.name, bus_v=x.volts, temp_c=x.temp, polarity=x.sign, iterations=it,
                   failure=f"{type(error).__name__} {error}".strip())
    print(x.name, it, row.get("line", row.get("failure")), flush=True)
    if x.name == "master":
        (folder / "master.cir").write_text(standalone(params, net))
    np.savez(folder / f"{x.name}.npz", **w)
    with (folder / f"{x.name}.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["time_us", "event", "value", "hex"])
        for t, key, q, *word in events(x, state, rx):
            writer.writerow([round(t, 4), key, q, f"{word[0]:0{q // 4}X}" if word else ""])
    return row


def batch(folder, jobs):
    folder.mkdir(exist_ok=True, parents=True)
    binary, decoder = folder / "controller", folder / "observer"
    compile_controller(binary)
    compile_decoder(decoder)
    rows = sweep(execute, [(x, binary, decoder, folder) for x in EXAMPLES], jobs)
    with (folder / "loopback.csv").open("w", newline="") as stream:
        fields = list(dict.fromkeys(k for row in rows for k in row))
        writer = csv.DictWriter(stream, fieldnames=fields, restval="", lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    return rows


def check_timing(w, start):
    times, rising = cross(w["time"] * 1e6, w["v(line)"], 8)
    select = (times >= start - 1) & (times <= start + 21000)
    assert sum(select) == 46 and np.array_equal(rising[select], np.arange(46) % 2 != 0)
    widths = np.diff(times[select])
    singles = widths < 600
    lower = np.where(singles, 400, 800)
    upper = np.where(singles, 433.3, 866.7)
    margin = min((widths - lower).min(), (upper - widths).min())
    assert margin > 0, f"TX timing margin {margin:.3f} us"
    return dict(single_min_us=round(widths[singles].min(), 4), single_max_us=round(widths[singles].max(), 4),
                double_min_us=round(widths[~singles].min(), 4), double_max_us=round(widths[~singles].max(), 4),
                margin_us=round(margin, 4))


def check_word(w, start):
    levels = np.interp(start + (np.arange(50) + 0.5) * 417, w["time"] * 1e6, w["v(line)"])
    low = levels < 8
    assert np.all(low[::2] != low[1::2]) and low[0]
    assert np.all(levels[low] <= 4.5) and np.all(levels[~low] >= 9.5)
    bits = "".join("1" if level else "0" for level in low[2::2])
    assert int(bits, 2) == 0x008002
    return dict(last_us=start, low_v=round(levels[low].max(), 6), high_v=round(levels[~low].min(), 6)) | check_timing(w, start)


def validate(row, history, deferred_cases=("droop",)):
    name = row["case"]
    assert not row.get("failure"), f"{name}: {row['failure']}"
    assert all(int(row[k]) == 0 for k in ("faults", "dropped", "resets", "predicted"))
    assert int(row["sent"]) == 1 and float(row["rail_v"]) >= 3
    assert 0 < float(row["startup_ma"]) <= run.BUDGET_MA
    master = name in ("master", "hot")
    broken = name in ("clash", "retry", "droop")
    assert int(row["fast_edges"]) >= 45 and float(row["margin_us"]) > 0
    assert int(row["collisions"]) == int(master or broken)
    assert int(row["yielded"]) == int(master)
    assert int(row["recovered"]) == int(broken and name not in deferred_cases)
    expected = "01A0 A1A0" if master else "" if name == "long" else "01A0"
    assert row["local"] == expected and row["line"] == (expected + " 008002").strip()
    assert int(row["line_errors"]) == int(row["errors"]) == int(broken or name == "long")
    assert history.count(8) == int(name in deferred_cases) and (3 in history) == broken


def retry_gate(when, sent, adc, deferred):
    before, mv = max(pair for pair in adc if pair[0] <= when)
    assert when - before < 20000
    assert 6000 <= mv < 21000
    assert deferred == (mv < 7200)
    last, fresh = max(pair for pair in adc if pair[0] < sent)
    assert sent - last < 20000 and 6000 <= fresh < 21000
    if deferred:
        assert when < last < sent < when + 250000
    return mv, fresh


def recovery_samples(when, sent, adc, states, deferred):
    pauses = [t for t, q in states if when <= t < sent and q == 8]
    assert len(pauses) == int(deferred)
    decision = pauses[0] if deferred else sent
    assert when < decision <= sent
    first = when + 1
    readings = [max(pair for pair in adc if pair[0] <= first)]
    readings.extend(pair for pair in adc if first < pair[0] <= decision)
    assert all(7200 <= mv < 21000 for _, mv in readings[:-1])
    if deferred:
        assert decision == max(first, readings[-1][0])
    assert all(t2 - t1 < 20000 for (t1, _), (t2, _) in zip(readings, readings[1:]))
    return retry_gate(decision, sent, adc, deferred)


def validate_retry(row, events, deferred_cases):
    states = [(int(float(x["time_us"])), int(x["value"])) for x in events if x["event"] == "state"]
    adc = [(int(float(x["time_us"])), int(x["value"])) for x in events if x["event"] == "adc"]
    when = next(t for t, q in states if q == 5)
    recovery_samples(when, int(row["last_us"]), adc, states, row["case"] in deferred_cases)


def check(folder, *, deferred_cases=("droop",)):
    with (folder / "loopback.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    assert [r["case"] for r in rows] == [e.name for e in EXAMPLES]
    failed = []
    for row in rows:
        source = OUTPUT if folder == run.HERE else folder
        with (source / (row["case"] + ".csv")).open() as stream:
            samples = list(csv.DictReader(stream))
            history = [int(r["value"]) for r in samples if r["event"] == "state"]
        try:
            validate(row, history, deferred_cases)
            if row["case"] in ("retry", "droop"):
                validate_retry(row, samples, deferred_cases)
            assert float(row["low_v"]) <= 4.5 and float(row["high_v"]) >= 9.5
        except (AssertionError, ValueError) as error:
            failed.append(f"{row['case']}: {str(error) or traceback.extract_tb(error.__traceback__)[-1].line}")
    assert not failed, "; ".join(failed)
    print("PASS coupled bus, controller, observer, power and error injection")


def publish(folder):
    import shutil
    from scope import export

    check(folder)
    export(folder)
    OUTPUT.mkdir(exist_ok=True)
    for path in folder.glob("*.csv"):
        shutil.copyfile(path, (run.HERE if path.name == "loopback.csv" else OUTPUT) / path.name)
    shutil.copyfile(folder / "master.cir", OUTPUT / "master.cir")
    shutil.copyfile(folder / "scope.html", run.HERE / "scope.html")


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("--jobs", type=int, default=3)
    cli.add_argument("--check", action="store_true")
    args = cli.parse_args()
    if args.check:
        check(run.HERE)
    else:
        with TemporaryDirectory(prefix="db4b-loop-") as temp:
            batch(Path(temp), args.jobs)
            publish(Path(temp))
